//! Two independent App processes, using the ordinary LAN service and frame
//! boundary. Only user actions are automated. No peer result, loading report,
//! synchronized record, checksum or simulation step is injected here.

use super::*;
use crate::sim::replay::ReplayLog;

/// Navigate with the normal buttons before resolving a resource control. Its
/// visible slot is never the participant's absolute row on an extended roster.
/// `row`'s control on the roster pages, paged to through normal input. A
/// VERA room lists only who is in it, so a row's place there is not its
/// index; the search starts from the first page.
fn setup_control_at_row(
    host: &mut dyn ShellCaptureHost,
    column: SetupColumn,
    row: usize,
) -> Result<Option<u16>> {
    use crate::ui::multiplayer_setup::{NEXT_ROWS, PREVIOUS_ROWS, VISIBLE_SETUP_ROWS};
    let pages = crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT / VISIBLE_SETUP_ROWS + 1;
    for _ in 0..pages {
        let at_first = {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                ),
                owners.shell_rules,
                owners.match_state.sim_runtime.rules(),
            );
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
            .context("setup view")?
            .first_row
                == 0
        };
        if at_first {
            break;
        }
        setup_button(host, PREVIOUS_ROWS)?;
    }
    for _ in 0..pages {
        let outcome = {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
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
            .context("setup view")?;
            if let Some(combo) = view.combos.iter().find(|combo| {
                combo.row as usize == row
                    && combo.visible
                    && SetupColumn::decode(combo.id)
                        .is_some_and(|(candidate, _)| candidate == column)
            }) {
                Some(Some(combo.id))
            } else if view.first_row + view.page_len >= view.row_count {
                Some(None)
            } else {
                None
            }
        };
        if let Some(found) = outcome {
            return Ok(found);
        }
        setup_button(host, NEXT_ROWS)?;
    }
    anyhow::bail!("setup page navigation did not reach the participant")
}
use crate::app::diagnostics::shell_capture::{LiveLanConfig, LiveLanTransport};
use crate::net::udp::UdpBindConfig;
use crate::ui::multiplayer_setup::{SetupAction, SetupColumn};
use std::collections::{BTreeMap, BTreeSet};

mod battle;
mod campaign;
mod cooperative;
mod failure;
mod latency;
mod mass;
mod online;
mod profile;

const HOST_NAME: &str = "LiveHost";
const GUEST_NAME: &str = "LiveGuest";
const REQUIRED_FRAMES: u32 = 300;
const SOLO_AI_INPUT_BOUND_FRAMES: u32 = 1;

/// Diagnostic evidence only: a fixed local frame cannot prove that Stop has
/// arrived from the relay. Retain the full Position after actual execution,
/// cleared navigation and the same ten-frame quiet window as the mass capture.
#[derive(Default)]
struct StopObservation {
    quiet: Option<(u32, Value)>,
    settled: Option<(u32, Value)>,
}

impl StopObservation {
    fn observe(&mut self, frame: u32, applied: bool, position: Value, navigation_clear: bool) {
        if self.settled.is_some() {
            return;
        }
        if !applied || !navigation_clear {
            self.quiet = None;
            return;
        }
        match self.quiet.as_ref() {
            Some((since, previous)) if previous == &position => {
                if frame.saturating_sub(*since) >= 10 {
                    self.settled = Some((frame, position));
                }
            }
            _ => self.quiet = Some((frame, position)),
        }
    }

    fn position(&self) -> Option<&Value> {
        self.settled.as_ref().map(|(_, position)| position)
    }
}

#[cfg(all(test, tests_app_shell_capture))]
mod stop_observation_tests {
    use super::{AiActivity, LanTarget, LiveLanCapture, StopObservation};
    use crate::app::match_diagnostics::CommandExecutionObservation;
    use crate::sim::command::{CommandRecord, IDLE_OPCODE, StopRecord};
    use serde_json::json;

    #[test]
    fn waits_for_applied_stop_and_quiet_position_beyond_old_frame_160() {
        let before = json!({"rx":10,"ry":10,"sub_x":128,"sub_y":128});
        let stopped = json!({"rx":12,"ry":10,"sub_x":128,"sub_y":128});
        let mut observation = StopObservation::default();
        observation.observe(160, false, before.clone(), true);
        assert_eq!(observation.position(), None);
        observation.observe(220, true, before.clone(), false);
        assert_eq!(observation.position(), None);
        observation.observe(221, true, before.clone(), true);
        observation.observe(225, true, stopped.clone(), true);
        observation.observe(234, true, stopped.clone(), true);
        assert_eq!(observation.position(), None);
        observation.observe(235, true, stopped.clone(), true);
        assert_eq!(observation.position(), Some(&stopped));
        observation.observe(600, true, before.clone(), true);
        assert_eq!(
            observation.position(),
            Some(&stopped),
            "retain the settled baseline so later movement is detected"
        );
    }

    #[test]
    fn delayed_online_execution_is_recorded_without_relaxing_solo_ai_deadline() {
        fn capture() -> LiveLanCapture {
            let mut capture = LiveLanCapture::new_config(LanTarget::OnlineHost, None, None);
            capture.actor = Some(7);
            capture
                .actions
                .push(json!({"input":"Stop","native_frame":80,"actor":7}));
            capture
        }
        fn execution(frame: u32) -> CommandExecutionObservation {
            let mut record = CommandRecord::encode(IDLE_OPCODE, 0, frame as i32, &[]).unwrap();
            StopRecord {
                house_id: 0,
                frame: frame as i32,
                entity_id: 7,
            }
            .write_into(&mut record);
            CommandExecutionObservation {
                observed_at: crate::app::match_diagnostics::ObservationTime::now(),
                frame,
                record,
                applied: true,
                actor: Some(7),
                motion: None,
                timing: None,
                destination: None,
                cell: Some((12, 10)),
                mission: Some((0, 0)),
            }
        }
        let mut online = capture();
        online
            .observe_simple_input_application(221, execution(220))
            .unwrap();
        assert_eq!(online.actions[0]["application_frame"], 220);
        assert_eq!(online.actions[0]["delay_frames"], 140);

        let mut solo = capture();
        solo.ai = Some(AiActivity::default());
        assert!(
            solo.observe_simple_input_application(221, execution(220))
                .is_err()
        );
        solo.observe_simple_input_application(82, execution(81))
            .unwrap();
        assert_eq!(solo.actions[0]["application_frame"], 81);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Main,
    Lobby,
    Discover,
    HostSetup,
    HostReady,
    GuestSetup,
    Loading,
    Running,
    Finished,
}

/// Read-only per-round evidence from the real AI House and production owners.
/// Reset with the capture round; it never drives AI or advances simulation.
#[derive(Default)]
struct AiActivity {
    owner: Option<String>,
    first_frame: u32,
    initial_entities: BTreeSet<u64>,
    factory_progress: BTreeMap<u64, u16>,
    activity: Option<Value>,
}

impl AiActivity {
    fn snapshot(&self, match_state: &ShellMatchView<'_>) -> Result<Value> {
        let runtime = match_state
            .sim_runtime
            .runtime()
            .context("AI diagnostic simulation")?;
        let sim = &runtime.simulation;
        let owner = self
            .owner
            .as_deref()
            .and_then(|name| sim.interner().get(name))
            .context("AI diagnostic owner")?;
        let house = sim.houses().get(&owner).context("AI diagnostic House")?;
        let saved_house = serde_json::to_value(house)?;
        let entities = sim.entities().iter_with_hot().filter(|&(_, entity, _)| entity.owner() == owner)
            .map(|(id, entity, hot)| {
                let saved_entity = serde_json::to_value(entity)?;
                let mission = hot.mission();
                Ok(json!({"id":id,"type":sim.interner().resolve(entity.type_ref()),
                    "alive":hot.is_alive(),"limbo":hot.status().in_limbo(),"health":hot.health().current(),
                    "position":entity.position,"mission":mission.current().raw(),
                    "queued_mission":mission.queued().raw(),"handler_state":mission.handler_state(),
                    "dispatch_timer":mission.dispatch_timer(),
                    "destination":entity.navigation.nav_com(),"pending_deploy":saved_entity.get("mcv_deploy_pending"),
                    "logic_registered":sim.in_logic_vector(id)}))
            }).collect::<Result<Vec<Value>>>()?;
        Ok(
            json!({"native_frame":sim.session().binary_frame(),"first_native_frame":self.first_frame,
            "initial_entities":self.initial_entities,"activity":self.activity,
            "house_index":sim.houses().index_of(owner),"current_iq":house.current_iq(),
            "iq_production":runtime.resources.rules.general.iq_production,
            "game_mode_nonzero":sim.session().game_mode_nonzero(),"credits":house.economy().credits(),
            "is_defeated":house.is_defeated(),
            "bases":match_state.session.network_setup().map(|launch|launch.options.bases),
            "strategy_timer":house.strategy_timer(),
            "activation":saved_house.get("ai_activation"),"base_center":house.base_center(),
            "alternate_base_center":house.alternate_base_center(),
            "base_nodes":house.base_plan().nodes(),"construction_yards":house.build_const_order(),
            "production":house.ai_production(),"entities":entities}),
        )
    }

    fn observe(&mut self, match_state: &ShellMatchView<'_>) -> Result<()> {
        let launch = match_state
            .session
            .network_setup()
            .context("AI launch roster")?;
        ensure!(
            launch.humans.len() == 1 && launch.opponents.len() == 1,
            "AI smoke requires exactly one human and one explicit AI row"
        );
        let slots = crate::sim::scenario_bootstrap::normalized_launch_slots(launch);
        let ai = slots
            .iter()
            .filter(|slot| !slot.is_human && !slot.observer)
            .collect::<Vec<_>>();
        ensure!(
            ai.len() == 1 && ai[0].source_human_index().is_none(),
            "AI acquired a human source"
        );
        let sim = &match_state
            .sim_runtime
            .runtime()
            .context("AI live simulation")?
            .simulation;
        let owner = sim
            .interner()
            .get(&ai[0].owner_name)
            .context("normalized AI owner")?;
        let house = sim.houses().get(&owner).context("AI House")?;
        ensure!(
            !house.is_human() && !house.player_control() && !house.multiplay_passive(),
            "selected CPU is not an active computer House"
        );
        ensure!(
            sim.entities()
                .iter_with_core()
                .filter(|&(_, entity, core)| core.is_alive()
                    && !core.status().in_limbo()
                    && matches!(
                        entity.category(),
                        crate::map::entities::EntityCategory::Infantry
                            | crate::map::entities::EntityCategory::Unit
                            | crate::map::entities::EntityCategory::Aircraft
                    ))
                .count()
                <= 1000,
            "AI smoke exceeded its 1000-unit observation limit"
        );
        let frame = sim.session().binary_frame();
        let initialized = self.owner.is_some();
        if let Some(expected) = &self.owner {
            ensure!(
                expected == &ai[0].owner_name,
                "AI owner changed during the live round"
            );
        } else {
            self.owner = Some(ai[0].owner_name.clone());
            self.first_frame = frame;
            self.initial_entities = sim
                .entities()
                .iter_with_core()
                .filter(|&(_, entity, core)| {
                    entity.owner() == owner && core.is_alive() && !core.status().in_limbo()
                })
                .map(|(id, _, _)| id)
                .collect();
        }
        for factory in sim.production().factories().iter_insertion_ordered() {
            if factory.owner() != owner {
                continue;
            }
            let progress = factory.progress();
            let previous = self
                .factory_progress
                .insert(factory.insertion_seq(), progress);
            if self.activity.is_none()
                && let Some(previous) = previous.filter(|previous| progress > *previous)
            {
                self.activity = Some(json!({"kind":"factory_progress","native_frame":frame,
                    "factory":factory.insertion_seq(),"from":previous,"to":progress,
                    "type":factory.object().map(|object|sim.interner().resolve(object.type_id))}));
            }
        }
        if initialized
            && self.activity.is_none()
            && let Some((_, entity, _)) = sim.entities().iter_with_core().find(|&(id, entity, core)| {
                entity.owner() == owner
                    && core.is_alive()
                    && !core.status().in_limbo()
                    && !self.initial_entities.contains(&id)
            })
        {
            self.activity = Some(json!({"kind":"new_ai_entity","native_frame":frame,
                "entity":entity.stable_id(),"type":sim.interner().resolve(entity.type_ref()),
                "category":format!("{:?}",entity.category())}));
        }
        Ok(())
    }

    fn receipt(&self) -> Result<Value> {
        ensure!(
            self.owner.is_some() && self.activity.is_some(),
            "AI activity was not observed"
        );
        Ok(
            json!({"owner":self.owner,"is_human":false,"player_control":false,"multiplay_passive":false,
            "first_native_frame":self.first_frame,"initial_live_entities":self.initial_entities.len(),
            "activity":self.activity}),
        )
    }
}

pub(super) struct LiveLanCapture {
    target: LanTarget,
    config: Option<LiveLanConfig>,
    rounds: Option<online::LiveRoundFlow>,
    frame_budget: Option<u32>,
    expected_players: usize,
    phase: Phase,
    route: Vec<Value>,
    /// Observations of the existing checksum ring, indexed by native frame.
    checksums: Vec<u32>,
    /// The existing replay owner's shared-world hashes for the observed prefix.
    /// Retained across teardown because a connection Quit flushes that log.
    simulation_hashes: Vec<(u64, u64)>,
    startup: Option<Value>,
    /// Read-only proof retained before the setup protocol is dropped for loading.
    map_admission: Option<Value>,
    /// The visible choices before this round reads its map's Rules.
    setup_catalog: Option<Value>,
    actions: Vec<Value>,
    actor: Option<u64>,
    actor_last_seen: Option<Value>,
    origin: Option<(u16, u16)>,
    observed_movement: bool,
    stop_observation: StopObservation,
    stopped: bool,
    last_wait: Option<String>,
    /// The guest watched from a spectator row (`switch_sides`).
    guest_watched: bool,
    /// The guest's Side list steps: Observer asked, a side asked, playing.
    sides: u8,
    cooperative: Option<cooperative::CooperativeRun>,
    country_selected: bool,
    battle: Option<battle::BattleOpening>,
    mass: Option<mass::MassInput>,
    latency: Option<latency::LatencyCapture>,
    ai: Option<AiActivity>,
    failure: Option<failure::FailureCapture>,
}

impl LiveLanCapture {
    pub(super) fn new(target: LanTarget, config: LiveLanConfig) -> Self {
        let flow = matches!(
            target,
            LanTarget::LiveHost
                | LanTarget::LiveGuest
                | LanTarget::LiveDesyncHost
                | LanTarget::LiveDesyncGuest
        )
        .then(online::LiveRoundFlow::new_lan);
        Self::new_config(target, Some(config), flow)
    }

    pub(super) fn new_online(
        target: LanTarget,
        config: crate::app::diagnostics::shell_capture::LiveOnlineConfig,
    ) -> Self {
        let frames = config.frames;
        let players = config.players;
        let simple = config.simple_input;
        let mass = config.mass_input;
        let latency = config.latency;
        let ai = config.ai.is_some();
        let mut capture = Self::new_config(target, None, Some(online::LiveRoundFlow::new(config)));
        capture.frame_budget = Some(frames);
        capture.expected_players = players;
        capture.ai = ai.then(AiActivity::default);
        if simple {
            capture.battle = None;
        }
        if latency {
            capture.latency = Some(latency::LatencyCapture::default());
        }
        if mass {
            capture.mass = Some(mass::MassInput::default());
        }
        capture
    }

    fn new_config(
        target: LanTarget,
        config: Option<LiveLanConfig>,
        rounds: Option<online::LiveRoundFlow>,
    ) -> Self {
        Self {
            target,
            config,
            rounds,
            frame_budget: None,
            expected_players: 2,
            phase: Phase::Main,
            route: Vec::new(),
            checksums: Vec::new(),
            simulation_hashes: Vec::new(),
            startup: None,
            map_admission: None,
            setup_catalog: None,
            actions: Vec::new(),
            actor: None,
            actor_last_seen: None,
            origin: None,
            observed_movement: false,
            stop_observation: StopObservation::default(),
            stopped: false,
            last_wait: None,
            guest_watched: false,
            sides: 0,
            cooperative: target.live_cooperative().then(|| {
                cooperative::CooperativeRun::new(
                    matches!(
                        target,
                        LanTarget::LiveCoopSavedHost | LanTarget::LiveCoopFinalHost
                    ),
                    match target {
                        LanTarget::LiveCoopFinalHost => cooperative::CoopEnding::CampaignEnd {
                            continue_to_shell: false,
                        },
                        LanTarget::LiveCoopFinalGuest => cooperative::CoopEnding::CampaignEnd {
                            continue_to_shell: true,
                        },
                        LanTarget::OnlineCoopHost | LanTarget::OnlineCoopGuest => {
                            cooperative::CoopEnding::Advance
                        }
                        _ => cooperative::CoopEnding::Retry,
                    },
                    target.online(),
                )
            }),
            country_selected: false,
            battle: matches!(
                target,
                LanTarget::BattleHost
                    | LanTarget::BattleGuest
                    | LanTarget::OnlineHost
                    | LanTarget::OnlineGuest
            )
            .then(|| battle::BattleOpening::new(!target.online())),
            mass: None,
            latency: None,
            ai: None,
            failure: match target {
                LanTarget::LiveTimeoutHost | LanTarget::OnlineTimeoutHost => {
                    Some(failure::FailureCapture::new(failure::Mode::Timeout))
                }
                LanTarget::LiveQuitHost | LanTarget::OnlineQuitHost => {
                    Some(failure::FailureCapture::new(failure::Mode::Quit))
                }
                LanTarget::LiveDesyncHost | LanTarget::LiveDesyncGuest => {
                    Some(failure::FailureCapture::new(failure::Mode::Desync))
                }
                _ => None,
            },
        }
    }

    fn host(&self) -> bool {
        matches!(
            self.target,
            LanTarget::OnlineHost
                | LanTarget::OnlineTimeoutHost
                | LanTarget::OnlineQuitHost
                | LanTarget::OnlineCoopHost
                | LanTarget::LiveHost
                | LanTarget::LiveCampaignHost
                | LanTarget::LiveTimeoutHost
                | LanTarget::LiveQuitHost
                | LanTarget::LiveDesyncHost
                | LanTarget::LiveCoopHost
                | LanTarget::LiveCoopSavedHost
                | LanTarget::LiveCoopFinalHost
                | LanTarget::BattleHost
        )
    }

    fn required_frames(&self) -> u32 {
        if let Some(frames) = self.frame_budget {
            return frames;
        }
        if self.shared_campaign() {
            // The first Allied mission locks input while the camera tour
            // runs. Observe the scripted opening and the orders after it.
            2100
        } else if self.battle.is_some() {
            // Includes paid GI rally/combat, building repair and sale with an
            // unfinished Factory queue, natural crew and cleanup. Every frame
            // still belongs to normal production pacing/pathing/combat.
            7200
        } else {
            REQUIRED_FRAMES
        }
    }

    fn select_country(&mut self, host: &mut dyn ShellCaptureHost) -> Result<()> {
        if (self.battle.is_none()
            && self
                .config
                .as_ref()
                .is_none_or(|config| config.isolation_seed.is_none()))
            || self.country_selected
        {
            return Ok(());
        }
        let (country, row) = {
            let owners = host.owners();
            let country = owners
                .process_assets
                .multiplayer_countries()
                .position(|(id, _)| id.eq_ignore_ascii_case("Americans"))
                .context("retail Americans country")?;
            let row = owners
                .match_state
                .session
                .network_setup()
                .map(|launch| launch.local_player())
                .and_then(|human| human.raw_slot_index)
                .context("local setup row")?;
            (country, row)
        };
        let control = setup_control_at_row(host, SetupColumn::Country, usize::from(row))?
            .context("visible local country row")?;
        if self.isolation_start().is_some() {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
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
            .context("isolation setup choices")?;
            let choices = &view.combo(control).context("local Country combo")?.choices;
            self.setup_catalog = Some(json!({
                "countries":choices.iter().filter(|choice| choice.value >= 0)
                    .map(|choice| json!({"value":choice.value,"text":choice.text}))
                    .collect::<Vec<_>>(),
                "colors":crate::app::shell_rules::lobby_colors(rules),
            }));
        }
        entry::setup_apply_action(
            host,
            SetupAction::Select {
                control,
                value: i32::try_from(country)?,
            },
        );
        if let Some(color) = self.isolation_start() {
            let control = setup_control_at_row(host, SetupColumn::Color, usize::from(row))?
                .context("visible local Color combo")?;
            entry::setup_apply_action(
                host,
                SetupAction::Select {
                    control,
                    value: i32::from(color),
                },
            );
        }
        self.country_selected = true;
        Ok(())
    }

    fn isolation_start(&self) -> Option<u8> {
        self.config
            .as_ref()
            .and_then(|config| config.isolation_seed)
            .map(|_| u8::from(!self.host()))
    }

    /// Initial joined setup has neither host metadata nor a canonical roster.
    /// Wait for that admission, including the intended player capacity, before
    /// treating the local combo's available waypoints as authoritative.
    fn start_selection_admitted(&self, session: &MatchSession) -> bool {
        (session.host() || session.network_start_seed().is_some())
            && session
                .network_map_metadata()
                .is_some_and(|metadata| metadata.player_capacity >= self.expected_players as i32)
            && session.network_setup().is_some_and(|launch| {
                launch.selected_map_file.is_some()
                    && launch.humans.len() == self.expected_players
                    && launch
                        .humans
                        .iter()
                        .all(|human| human.raw_slot_index.is_some())
            })
    }

    fn start_matches(&self, session: &MatchSession, start: Option<u8>) -> bool {
        start.is_none_or(|start| {
            session.network_setup().is_some_and(|launch| {
                launch.local_player().slot.start_position
                    == crate::skirmish_launch::LaunchStartPosition::Position(start)
            })
        })
    }

    /// The host paired with `lan-live-guest` starts only once it watched
    /// and plays again.
    fn waits_for_spectator(&self) -> bool {
        self.target == LanTarget::LiveHost
            && self
                .config
                .as_ref()
                .is_none_or(|config| config.isolation_seed.is_none())
    }

    /// In setup the guest picks Observer in its Side list: VERA's room
    /// moves it to the open spectator row. Then it picks a side, or in a room
    /// with teams presses a team's Join, and the room seats it again.
    fn switch_sides(&mut self, host: &mut dyn ShellCaptureHost, frame: u32) -> Result<()> {
        if self.target != LanTarget::LiveGuest
            || self
                .config
                .as_ref()
                .is_some_and(|config| config.isolation_seed.is_some())
        {
            return Ok(());
        }
        let Some(local) = host
            .owners()
            .match_state
            .session
            .network_setup()
            .map(|launch| launch.local_player().clone())
        else {
            return Ok(());
        };
        let Some(row) = local.raw_slot_index else {
            return Ok(());
        };
        match (self.sides, local.is_observer()) {
            (0, false) | (1, true) => {}
            (2, false) => {
                self.sides = 3;
                self.event(frame, &format!("guest plays again from row {row}"));
                return Ok(());
            }
            _ => return Ok(()),
        }
        let control = setup_control_at_row(host, SetupColumn::Country, usize::from(row))?
            .context("visible local Side list")?;
        let (value, join) = {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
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
            .context("Side list view")?;
            let value = view
                .combo(control)
                .context("local Side list")?
                .choices
                .iter()
                .map(|item| item.value)
                .find(|value| (*value == -3) != local.is_observer())
                .filter(|_| view.enabled(control));
            let join = view.headers.iter().position(|header| {
                header.as_ref().is_some_and(|header| {
                    matches!(
                        header.group,
                        crate::ui::multiplayer_setup::SetupGroup::Team(_)
                            | crate::ui::multiplayer_setup::SetupGroup::Players
                    ) && header.join.is_some()
                        && header.join_enabled
                })
            });
            (value, join)
        };
        let Some(value) = value else {
            // A spectator's Side list in a room with teams offers only
            // Observer; it plays again through a team header's Join.
            if local.is_observer()
                && let Some(page_row) = join
            {
                let control = crate::ui::multiplayer_setup::team_join(page_row);
                entry::setup_apply_action(host, SetupAction::Join { control });
                self.sides += 1;
                self.event(
                    frame,
                    &format!("guest watches from row {row}; presses Join"),
                );
            }
            return Ok(());
        };
        entry::setup_apply_action(host, SetupAction::Select { control, value });
        self.sides += 1;
        self.event(
            frame,
            &if local.is_observer() {
                format!("guest watches from row {row}; picks side {value}")
            } else {
                format!("guest picks Observer from row {row}")
            },
        );
        Ok(())
    }

    /// A guest's game accepts by itself, so readiness no longer says the guest
    /// has made its choices. The host's Start also waits for the choices this
    /// run makes: battle runs pick Americans for every player, and a run that
    /// fixes starts gives every process its own `--online-start`.
    fn choices_made(&self, session: &MatchSession, fixed_starts: bool) -> bool {
        session.network_setup().is_some_and(|launch| {
            launch.humans.iter().all(|human| {
                (self.battle.is_none() || !human.slot.country_random)
                    && (self.isolation_start().is_none()
                        || (!human.slot.country_random
                            && human.slot.country
                                == crate::skirmish_launch::LaunchCountry::America
                            && !human.slot.color_random
                            && Some(human.slot.color_index) == human.raw_slot_index))
                    && (!fixed_starts
                        || matches!(
                            human.slot.start_position,
                            crate::skirmish_launch::LaunchStartPosition::Position(_)
                        ))
            })
        })
    }

    /// Select an authored waypoint through the local human's visible Start
    /// combo. The configured waypoint is never used as a source/raw-row index.
    /// Read the real choice each time: later map selection can reset it to Auto.
    fn select_start(&mut self, host: &mut dyn ShellCaptureHost, start: Option<u8>) -> Result<bool> {
        let Some(start) = start else {
            return Ok(false);
        };
        let row = {
            let owners = host.owners();
            let session = owners.match_state.session;
            if self.start_matches(session, Some(start)) || !self.start_selection_admitted(session) {
                return Ok(false);
            }
            session
                .network_setup()
                .and_then(|launch| launch.local_player().raw_slot_index)
                .context("local start-choice row")?
        };
        let control = setup_control_at_row(host, SetupColumn::Start, usize::from(row))?
            .context("visible local Start combo")?;
        {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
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
            .context("start-choice view")?;
            let combo = view.combo(control).context("local Start combo")?;
            ensure!(
                view.enabled(control)
                    && combo
                        .choices
                        .iter()
                        .any(|choice| choice.value == i32::from(start)),
                "configured start is not available through the normal local combo"
            );
        }
        entry::setup_apply_action(
            host,
            SetupAction::Select {
                control,
                value: i32::from(start),
            },
        );
        ensure!(
            host.owners()
                .match_state
                .session
                .network_setup()
                .is_some_and(|launch| launch.local_player().slot.start_position
                    == crate::skirmish_launch::LaunchStartPosition::Position(start)),
            "normal Start control did not select the configured waypoint"
        );
        Ok(true)
    }

    fn event(&mut self, frame: u32, action: &str) {
        if self.shared_campaign() {
            eprintln!("LAN campaign {:?} render {frame}: {action}", self.target);
        }
        log::debug!("live LAN {:?} render {frame}: {action}", self.target);
        self.route
            .push(json!({"render_frame":frame,"action":action}));
    }

    pub(super) fn ready(&self) -> bool {
        self.rounds
            .as_ref()
            .map_or(self.phase == Phase::Finished, online::LiveRoundFlow::ready)
    }

    /// The battle observer checks each command at its execution boundary and
    /// repair on consecutive frames. Ordinary pacing runs every due frame in
    /// one pass, for example the next frame right after a network wait ends,
    /// so the battle asks for one frame per render. A co-op win holds both
    /// processes at one frame, which a pass of several frames would overshoot.
    pub(super) fn observes_every_frame(&self) -> bool {
        self.shared_campaign()
            || self.battle.is_some()
            || self
                .cooperative
                .as_ref()
                .is_some_and(cooperative::CooperativeRun::flags_win)
    }

    pub(super) fn owns_simulation_steps(&self, sim_runtime: &SimHost) -> bool {
        // Keep the final observed frame stable during GPU readback. Ordinary
        // App frame pacing and NetworkCommandBoundary own every earlier step,
        // except the co-op win frame's hold.
        self.ready()
            || self
                .cooperative
                .as_ref()
                .is_some_and(|run| run.holds_simulation(sim_runtime))
    }

    pub(super) fn after_present(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        {
            let owners = host.owners();
            if let Some(latency) = self.latency.as_mut() {
                latency.observe_setup(&owners.match_state);
            }
            ensure!(
                owners.frontend.main_menu.shell_error().is_none(),
                "live LAN capture reached shell fallback"
            );
            // Only the explicitly armed external desync run accepts checksum CE.
            // The disappearance runs still require the ordinary connection EA.
            let expected_checksum = self
                .failure
                .as_ref()
                .is_some_and(|failure| failure.expects_checksum());
            ensure!(
                owners.match_state.network_failure.is_none() || expected_checksum,
                "unexpected network failure modal during live capture"
            );
            if let Some(runtime) = owners.match_state.sim_runtime.runtime() {
                ensure!(
                    runtime.simulation.pending_network_failure().is_none() || expected_checksum,
                    "live LAN checksum failure: {:?}",
                    runtime.simulation.pending_network_failure()
                );
                ensure!(
                    runtime.simulation.pending_network_interruption().is_none(),
                    "live LAN interrupted: {:?}",
                    runtime.simulation.pending_network_interruption()
                );
            }
            if rendered == PresentedShell::NetworkSetup && !self.shared_campaign() {
                self.observe_map_admission(&owners.frontend, owners.match_state.session)?;
            }
        }
        if self.shared_campaign() && rendered == PresentedShell::FullscreenMovie {
            entry::fullscreen_movie_key(host, winit::keyboard::KeyCode::Escape, true);
            entry::fullscreen_movie_key(host, winit::keyboard::KeyCode::Escape, false);
            self.event(frame, "skipped the mission movie with Escape");
            return Ok(());
        }
        if let Some(mut rounds) = self.rounds.take() {
            let controls = rounds.controls(self);
            let result = if controls {
                rounds.after_present(self, host, rendered, frame)
            } else {
                Ok(())
            };
            self.rounds = Some(rounds);
            if controls {
                return result;
            }
        }
        {
            let owners = host.owners();
            if !self.guest_watched
                && owners
                    .match_state
                    .session
                    .network_setup()
                    .is_some_and(|launch| {
                        launch
                            .humans
                            .iter()
                            .any(|human| human.name == GUEST_NAME && human.is_observer())
                    })
            {
                self.guest_watched = true;
                self.event(frame, "the guest watches from a spectator row");
            }
            if frame.is_multiple_of(120) {
                log::debug!(
                    "live LAN {:?} render {frame}: phase={:?}, screen={:?}, setup={}",
                    self.target,
                    self.phase,
                    owners.frontend.chrome.screen(),
                    owners
                        .match_state
                        .session
                        .network_setup()
                        .map_or(0, |launch| launch.humans.len())
                );
            }
            let last_action_frame = self
                .route
                .last()
                .and_then(|event| event["render_frame"].as_u64())
                .unwrap_or(0) as u32;
            if frame.saturating_sub(last_action_frame) >= 1000
                && matches!(self.phase, Phase::GuestSetup | Phase::HostReady)
                && owners
                    .match_state
                    .session
                    .network_setup()
                    .is_none_or(|launch| launch.humans.len() < 2)
            {
                let lobby = owners.frontend.lan;
                anyhow::bail!(
                    "live LAN admission stalled: phase={:?}, pending={:?}, modal={:?}, lobby={:?}",
                    self.phase,
                    lobby.and_then(|lobby| lobby.pending_game()),
                    lobby.and_then(|lobby| lobby.modal()),
                    lobby.map(|lobby| lobby.lobby())
                );
            }
        }
        match self.phase {
            Phase::Main
                if rendered == PresentedShell::MainMenu && {
                    let owners = host.owners();
                    steady_main_menu_capture_ready_for(
                        MainMenuCaptureSnapshot::from_state(
                            owners.platform,
                            owners.renderer,
                            owners.shell_art,
                            &owners.frontend,
                            &owners.match_state,
                            crate::app::shell_rules::active_rules(
                                crate::app::shell_rules::RulesSource::of(
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.chrome.screen(),
                                ),
                                owners.shell_rules,
                                owners.match_state.sim_runtime.rules(),
                            ),
                            owners.settings,
                        ),
                        self.latency.is_some(),
                    )?
                } =>
            {
                // Hidden-window transcript captures suppress physical LAN.
                // Live captures install the real owner before normal Network
                // input opens the shell; it retains sockets through gameplay.
                {
                    let owners = host.owners_mut();
                    LanCapture::isolated_root(owners.process_assets)?;
                    ensure!(
                        owners.match_state.lan_service.is_none(),
                        "LAN transport was already installed"
                    );
                    let config = self.config.as_ref().expect("LAN transport configuration");
                    let build_version = owners.platform.network_build_version().to_owned();
                    let mut service = match config.transport {
                        LiveLanTransport::ProductionBroadcast => {
                            crate::app::lan_service::LanService::open(build_version)?
                        }
                        LiveLanTransport::Explicit { bind, peer } => {
                            let alternate = std::net::SocketAddrV4::new(*bind.ip(), bind.port() + 2);
                            crate::app::lan_service::LanService::open_on(
                                UdpBindConfig {
                                    primary: bind,
                                    alternate,
                                },
                                &[peer],
                                build_version,
                            )?
                        }
                    };
                    service.start_io_pump()?;
                    *owners.match_state.lan_service = Some(service);
                }
                click_main_menu(
                    host,
                    crate::ui::main_menu_shell::MainMenuControlId::Network0x578,
                )?;
                self.event(
                    frame,
                    "real UDP service installed; MainMenu Network clicked",
                );
                self.phase = Phase::Lobby;
            }
            Phase::Lobby
                if rendered == PresentedShell::LanLobby && lobby_settled(&host.owners().frontend) =>
            {
                let name = if self.host() { HOST_NAME } else { GUEST_NAME };
                let name_rect = {
                    let owners = host.owners();
                    lobby::layout(&owners.renderer.gpu, owners.shell_layout.wide())
                        .rect(crate::ui::lan_shell::NAME)
                        .unwrap_or_default()
                };
                lobby_click(host, name_rect);
                entry::lan_key_press(host, Some(KeyCode::Home), None);
                for _ in 0..32 {
                    entry::lan_key_press(host, Some(KeyCode::Delete), None);
                }
                entry::lan_key_press(host, None, Some(name));
                let obs_rect = {
                    let owners = host.owners();
                    owners
                        .frontend
                        .multiplayer_shell_runtime
                        .lan_observer()
                        .then(|| {
                            lobby::layout(&owners.renderer.gpu, owners.shell_layout.wide())
                                .rect(crate::ui::lan_shell::OBSERVER_TOGGLE)
                                .unwrap_or_default()
                        })
                };
                if let Some(rect) = obs_rect {
                    lobby_click(host, rect);
                }
                self.event(frame, "BB name entered through normal input");
                if self.host() {
                    create_lan_game(host)?;
                    self.phase = Phase::HostSetup;
                } else {
                    self.phase = Phase::Discover;
                }
            }
            Phase::Discover
                if rendered == PresentedShell::LanLobby && lobby_settled(&host.owners().frontend) =>
            {
                let join_rect = {
                    let owners = host.owners();
                    let found = owners
                        .frontend
                        .lan
                        .context("BB")?
                        .lobby()
                        .games
                        .iter()
                        .position(|game| game.name == HOST_NAME && game.open);
                    if let Some(index) = found {
                        // Index0 is BB's synthetic no-game row. Drive its normal
                        // selection handler, which emits the real query packet.
                        let layout =
                            lobby::layout(&owners.renderer.gpu, owners.shell_layout.wide());
                        let lobby_state = owners.frontend.lan.context("BB")?.lobby();
                        let top = lobby::list_top(owners.dialogs, crate::ui::lan_shell::GAMES);
                        let geometry = vera20k_gui::shell::list::ShellListGeometry::new(
                            layout.rect(crate::ui::lan_shell::GAMES).unwrap_or_default(),
                            lobby_state.game_count(),
                            top,
                            vera20k_gui::shell::list::ListMetrics::scaled(layout.page.scale),
                        );
                        let (x, y) = list_row_point(geometry, index + 1, top);
                        Some(RectPx::new(x, y, 2, 2))
                    } else {
                        None
                    }
                };
                if let Some(rect) = join_rect {
                    lobby_click(host, rect);
                    lobby_button(host, crate::ui::lan_shell::JOIN)?;
                    self.event(frame, "discovered host selected; real Join request");
                    self.phase = Phase::GuestSetup;
                }
            }
            Phase::HostSetup => {
                let selected = self.config.as_ref().and_then(|config| config.map.clone());
                let prepared = if let Some(mut run) = self.cooperative.take() {
                    let result = run.prepare_host(host, rendered, &mut self.route, frame);
                    self.cooperative = Some(run);
                    let used = result?;
                    if used {
                        self.open_human_rows(host, None)?;
                    }
                    used
                } else if let Some(mut rounds) = self.rounds.take() {
                    let result =
                        rounds.prepare_host_map(self, host, rendered, frame, selected.as_deref());
                    self.rounds = Some(rounds);
                    result?
                } else if rendered == PresentedShell::NetworkSetup && {
                    let owners = host.owners();
                    setup_settled(&owners.frontend, owners.shell_layout, true)
                } {
                    if self.shared_campaign() {
                        self.select_campaign(host)?;
                    } else {
                        self.prepare_host_setup(
                            host,
                            selected.as_deref(),
                            self.expected_players,
                            None,
                            None,
                        )?;
                    }
                    true
                } else {
                    false
                };
                if prepared {
                    self.event(
                        frame,
                        "host selected the map and open human rows through normal setup",
                    );
                    self.phase = Phase::HostReady;
                }
            }
            Phase::HostReady
                if rendered == PresentedShell::NetworkSetup && {
                    let owners = host.owners();
                    setup_settled(&owners.frontend, owners.shell_layout, true)
                } =>
            {
                if !self.shared_campaign() && self.select_start(host, self.isolation_start())? {
                    return Ok(());
                }
                let ready = {
                    let owners = host.owners();
                    let session = owners.match_state.session;
                    session.network_setup().is_some_and(|launch| {
                        launch.humans.len() == 2
                            && launch
                                .humans
                                .iter()
                                .all(|human| human.raw_slot_index.is_some())
                            && launch.humans.iter().enumerate().all(|(index, _)| {
                                session.network_player_ready(index)
                                    && session.network_map_status(index) == Some(1)
                            })
                            && if self.shared_campaign() {
                                session.campaign_room().is_some()
                                    && launch.humans.iter().all(|human| !human.is_observer())
                            } else {
                                self.choices_made(session, self.isolation_start().is_some())
                            }
                            && (!self.waits_for_spectator()
                                || self.guest_watched
                                    && launch.humans.iter().all(|human| !human.is_observer()))
                    })
                };
                if ready {
                    setup_button(host, crate::ui::multiplayer_setup::START)?;
                    self.event(frame, "all real acknowledgements present; Start clicked");
                    self.phase = Phase::Loading;
                }
            }
            Phase::GuestSetup
                if rendered == PresentedShell::NetworkSetup && {
                    let owners = host.owners();
                    setup_settled(&owners.frontend, owners.shell_layout, false)
                } =>
            {
                // The guest's game accepts the received options and map by
                // itself, and again after each host change, so the run stays
                // in editable setup until the host starts.
                if !self.shared_campaign() {
                    self.select_country(host)?;
                    self.select_start(host, self.isolation_start())?;
                    self.switch_sides(host, frame)?;
                }
            }
            Phase::Loading | Phase::GuestSetup
                if *host.owners().frontend.chrome.screen() == GameScreen::InGame =>
            {
                {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.live_network.is_some(),
                        "loaded LAN match has no real command transport"
                    );
                    self.startup = Some(startup_receipt(owners.frontend.wol, &owners.match_state)?);
                    if self.shared_campaign() {
                        self.campaign_start(&owners.match_state)?;
                    }
                    if let Some(run) = self.cooperative.as_mut() {
                        run.match_loaded(owners.match_state.session);
                    }
                }
                if self.shared_campaign() {
                    host.owners_mut()
                        .match_state
                        .match_diagnostics
                        .begin_command_observation();
                }
                self.event(
                    frame,
                    "real GO/loading finished; ordinary simulation running",
                );
                self.phase = Phase::Running;
            }
            _ => {}
        }
        if self.phase == Phase::Running {
            if let Some(run) = self.cooperative.as_mut() {
                run.step(host, &mut self.route, frame)?;
                if run.done() {
                    self.phase = Phase::Finished;
                }
            } else {
                self.observe_run(host, frame, self.expected_players)?;
            }
        }
        Ok(())
    }

    fn observe_map_admission(
        &mut self,
        frontend: &ShellFrontendView<'_>,
        session: &MatchSession,
    ) -> Result<()> {
        let Some(launch) = session.network_setup() else {
            return Ok(());
        };
        let (Some(file), Some(metadata), Some(source), Some(effective)) = (
            launch.selected_map_file.as_deref(),
            session.network_map_metadata(),
            session.network_local_map_source(),
            session.network_local_map_effective_digest(),
        ) else {
            return Ok(());
        };
        if session.network_map_status(launch.local_player_index) != Some(1)
            || source.physical_identity()
                != Some((
                    usize::try_from(metadata.byte_length)?,
                    metadata.source_sha256.as_str(),
                ))
            || effective != metadata.effective_digest
        {
            return Ok(());
        }
        let protocol = frontend
            .network_setup_protocol
            .context("verified setup protocol")?;
        let generated = crate::map::rmg::is_seed_selection(file);
        let staging = if generated {
            if session.network_random_map_preview().is_none() {
                return Ok(());
            }
            let text = frontend
                .multiplayer_shell_runtime
                .start_staging()
                .to_w_text();
            let checked = crate::app::shell_network_setup::maps::checked_staging(
                &text,
                metadata.player_capacity,
            )?;
            Some(
                json!({"text":text,"digest":crate::app::shell_network_setup::maps::staging_digest(frontend.multiplayer_shell_runtime, session),
                "count":checked.count,"width":checked.width,"height":checked.height}),
            )
        } else {
            None
        };
        self.map_admission = Some(json!({"file":file,"generated":generated,"source":source,
        "source_sha256":metadata.source_sha256,"byte_length":metadata.byte_length,
        "effective_digest":effective,"capacity":metadata.player_capacity,
        "preview_source":session.network_random_map_preview(),"staging":staging,
        "preview_surface":protocol.received_preview().map(|(_,image)|json!({"width":image.width,"height":image.height})),
        "preview_bounds":protocol.received_preview_bounds().map(|bounds|json!({
            "origin":[bounds.origin_x,bounds.origin_y],"width":bounds.width,"height":bounds.height,
            "starts":bounds.start_points.iter().map(|point|[point.x,point.y]).collect::<Vec<_>>()
        }))}));
        Ok(())
    }
    fn prepare_host_setup(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        selected_map: Option<&str>,
        players: usize,
        mode_id: Option<i32>,
        ai: Option<crate::skirmish_launch::AiDifficulty>,
    ) -> Result<()> {
        {
            let owners = host.owners_mut();
            if let Some(seed) = self
                .config
                .as_ref()
                .and_then(|config| config.isolation_seed)
            {
                owners.match_state.session.set_network_start_seed(seed)?;
            }
            let mode = owners
                .maps
                .modes()
                .iter()
                .find(|mode| {
                    mode_id.map_or(
                        mode.class == crate::skirmish_modes::MpModeClass::Battle,
                        |id| mode.id == id,
                    )
                })
                .context("requested retail network mode")?;
            let mode_id = mode.id;
            let map_index = owners
                .maps
                .catalog()
                .records()
                .iter()
                .position(|map| {
                    (map.kind == crate::map::skirmish_scenarios::SkirmishScenarioKind::ConcreteMap
                        || selected_map
                            .is_some_and(|file| file.eq_ignore_ascii_case("RandMap.Sed")))
                        && map.player_capacity >= (players + usize::from(ai.is_some())) as i32
                        && selected_map
                            .is_none_or(|file| map.file_name.eq_ignore_ascii_case(file))
                        && crate::map::skirmish_scenarios::is_valid_map(map, mode, false)
                })
                .context("retail network map with enough starts")?;
            let session_mode = owners.match_state.session_mode();
            setup::commit_map_selection(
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
                map_index,
                None,
            )?;
        }
        self.select_country(host)?;
        self.open_human_rows(host, ai)
    }

    /// Open every free row to a human through the setup's Player combos,
    /// keeping one `ai` row when one is requested.
    fn open_human_rows(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        ai: Option<crate::skirmish_launch::AiDifficulty>,
    ) -> Result<()> {
        // Use the existing action admission, including current control
        // availability. The isolated profile must allow one open peer.
        let mut retained_ai = false;
        for row in 1..crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT {
            {
                let owners = host.owners();
                if owners
                    .match_state
                    .session
                    .network_setup()
                    .is_some_and(|launch| {
                        launch
                            .humans
                            .iter()
                            .any(|human| human.raw_slot_index == Some(row as u8))
                    })
                {
                    continue;
                }
                if !retained_ai
                    && ai.is_some()
                    && owners.match_state.session.network_display_ai(row as u8) == ai
                {
                    retained_ai = true;
                    continue;
                }
            }
            let Some(control) = setup_control_at_row(host, SetupColumn::Player, row)? else {
                continue;
            };
            let should_open = {
                let owners = host.owners();
                setup::view(
                    owners.renderer,
                    &owners.frontend.setup_view_ctx(
                        owners.match_state.session,
                        owners.match_state.session_mode(),
                    ),
                    owners.dialogs,
                    owners.shell_layout,
                    owners.maps,
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    ),
                    owners.process_assets,
                    owners.strings,
                )
                .and_then(|view| view.combo(control).cloned())
                .is_some_and(|combo| {
                    combo.visible
                        && combo.enabled
                        && combo.choices.iter().any(|choice| choice.value == 2)
                })
            };
            if should_open {
                entry::setup_apply_action(host, SetupAction::Select { control, value: 2 });
            }
        }
        // Keep ordinary host input on its local page after visiting the roster.
        let _ = setup_control_at_row(host, SetupColumn::Player, 0)?;
        let owners = host.owners();
        let launch = owners
            .match_state
            .session
            .network_setup()
            .context("host setup")?;
        ensure!(
            launch.opponents.is_empty()
                || ai.is_some_and(|difficulty| launch.opponents.len() == 1
                    && launch.opponents[0].difficulty == difficulty),
            "live diagnostic retained an unrequested AI row"
        );
        Ok(())
    }

    fn observe_run(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
        active_players: usize,
    ) -> Result<()> {
        if let Some(failure) = self.failure.as_mut().filter(|failure| failure.armed()) {
            if failure.step(host, frame, &mut self.route)? {
                let owners = host.owners_mut();
                MoviesCapture::restore_neutral_pointer(
                    &owners.renderer.gpu,
                    owners.match_state.input,
                );
                self.phase = Phase::Finished;
            }
            return Ok(());
        }
        ensure!(
            *host.owners().frontend.chrome.screen() == GameScreen::InGame,
            "live LAN match left gameplay before completion"
        );
        // A dropship map's online loadout phase holds the world behind the
        // loadout screen: the scripted battle waits for it to end (its
        // countdown sends the picks).
        if state
            .match_state
            .match_presentation
            .dropship_screen
            .is_some()
            || state
                .match_state
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| runtime.simulation.dropship_phase_active())
        {
            // The phase's frames still count: keep their checksums before
            // the history ring (256 frames) overwrites them.
            let committed = state
                .match_state
                .sim_runtime
                .runtime()
                .map_or(0, |runtime| runtime.simulation.session().binary_frame());
            let required_frames = self.required_frames();
            while (self.checksums.len() as u32) < committed.min(required_frames) {
                self.checksums.push(
                    state
                        .match_state
                        .sim_runtime
                        .checksum_history()
                        .get(self.checksums.len() as u32),
                );
            }
            return Ok(());
        }
        // Observe the frame this render admitted before another pass can
        // admit the next one. A lent runtime publishes no entities.
        if (self.battle.is_some() || self.shared_campaign())
            && host.owners().match_state.sim_runtime.is_lent()
        {
            if !host.owners_mut().match_state.sim_runtime.pass_may_run(true) {
                return Ok(());
            }
            entry::finish_threaded_frame(host);
        }
        let (committed, required_frames, lan_battle_prefix, pending_network_wait) = {
            let owners = host.owners_mut();
            if self.battle.is_none() && self.mass.is_none() && self.latency.is_none() {
                let observed_frame = {
                    let simulation = &owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("live simulation")?
                        .simulation;
                    // A pending native frame may already have applied commands, but
                    // its post-logic position is not committed for observation yet.
                    if simulation.pending_network_wait() {
                        return Ok(());
                    }
                    simulation.session().binary_frame()
                };
                if self.shared_campaign() {
                    for observation in owners
                        .match_state
                        .match_diagnostics
                        .take_command_observations()?
                    {
                        self.campaign_command(owners.match_state.session, observation)?;
                    }
                } else {
                    self.observe_simple_input_applications(
                        owners.match_state.match_diagnostics,
                        observed_frame,
                    )?;
                }
            }
            let simulation = &owners
                .match_state
                .sim_runtime
                .runtime()
                .context("live simulation")?
                .simulation;
            let committed = simulation.session().binary_frame();
            let pending_network_wait = simulation.pending_network_wait();
            if let Some(ai) = self.ai.as_mut() {
                ai.observe(&owners.match_state.as_view())?;
            }
            // While a tick holds the world on the simulation thread, `runtime()`
            // is the presentation copy, which holds no objects
            // (`Simulation::presentation_copy`): look again once it is home.
            if self.battle.is_none()
                && let Some(actor) = self.actor
                && !owners.match_state.sim_runtime.is_lent()
            {
                let (entity, hot) = simulation.entities().get_with_hot(actor).with_context(|| {
                    format!(
                        "commanded actor {actor} disappeared at native frame {committed}; last_seen={}; ai_activity={}",
                        json!(self.actor_last_seen),
                        json!(self.ai.as_ref().and_then(|ai| ai.activity.as_ref()))
                    )
                })?;
                self.actor_last_seen = Some(json!({"native_frame":committed,
                    "type":simulation.interner().resolve(entity.type_ref()),
                    "owner":simulation.interner().resolve(entity.owner()),
                    "health":hot.health().current(),"alive":hot.health().is_alive(),
                    "position":entity.position,"mission":hot.mission().current().raw(),
                    "destination":entity.navigation.nav_com()}));
                self.observed_movement |= self
                    .origin
                    .is_some_and(|origin| origin != (entity.position.rx(), entity.position.ry()));
                self.stop_observation.observe(
                    committed,
                    self.actions.iter().any(|action| {
                        action["input"] == "Stop" && action.get("application_frame").is_some()
                    }),
                    serde_json::to_value(entity.position)?,
                    entity.navigation.nav_com().is_none()
                        && entity.navigation.nav_queue().is_empty(),
                );
            }
            ensure!(
                committed >= self.checksums.len() as u32,
                "native frame moved backwards"
            );
            ensure!(
                committed.min(self.required_frames()) - self.checksums.len() as u32 <= 256,
                "capture missed overwritten checksum history"
            );
            let required_frames = self.required_frames();
            while (self.checksums.len() as u32) < committed.min(required_frames) {
                self.checksums.push(
                    owners
                        .match_state
                        .sim_runtime
                        .checksum_history()
                        .get(self.checksums.len() as u32),
                );
            }
            if committed >= required_frames && self.simulation_hashes.is_empty() {
                let replay = owners
                    .match_state
                    .match_diagnostics
                    .replay_log()
                    .context("running match diagnostic replay")?;
                self.simulation_hashes =
                    recorded_simulation_hashes(replay, Some(u64::from(required_frames)))?;
            }
            let live = owners
                .match_state
                .live_network
                .as_ref()
                .context("real live transport")?;
            // A LAN battle ends at its own committed observation prefix. The peer
            // can write that same prefix and exit before our next render; waiting
            // for its final advertisement races that ordinary transport teardown.
            // The pair runner still requires and compares both complete prefixes.
            let lan_battle_prefix =
                self.battle.is_some() && !self.target.online() && committed >= required_frames;
            ensure!(
                lan_battle_prefix || live.peers().len() + 1 == active_players,
                "live diagnostic peer disappeared"
            );
            let wait = format!("{:?}", live.wait_info());
            if self.last_wait.as_deref() != Some(&wait) {
                self.route
                    .push(json!({"render_frame":frame,"native_frame":committed,"wait":wait}));
                self.last_wait = Some(wait);
            }
            (
                committed,
                required_frames,
                lan_battle_prefix,
                pending_network_wait,
            )
        };
        if let Some(latency) = self.latency.as_mut() {
            if latency.step(host, required_frames)? {
                let owners = host.owners_mut();
                MoviesCapture::restore_neutral_pointer(
                    &owners.renderer.gpu,
                    owners.match_state.input,
                );
                self.phase = Phase::Finished;
            }
            return Ok(());
        }
        if let Some(mass) = self.mass.as_mut() {
            let complete = mass.step(host, committed)?;
            if committed >= required_frames {
                ensure!(
                    complete,
                    "mass input did not finish within the configured observation frames"
                );
                let owners = host.owners_mut();
                let live = owners
                    .match_state
                    .live_network
                    .as_ref()
                    .context("live transport")?;
                if live.uses_sequenced_lockstep()
                    || live
                        .peers()
                        .iter()
                        .all(|peer| peer.frame() >= required_frames as i32)
                {
                    owners
                        .match_state
                        .match_diagnostics
                        .end_command_observation();
                    MoviesCapture::restore_neutral_pointer(
                        &owners.renderer.gpu,
                        owners.match_state.input,
                    );
                    self.phase = Phase::Finished;
                }
            }
            return Ok(());
        }
        let is_host = self.host();
        if let Some(battle) = self.battle.as_mut() {
            // Wait_For_Players is inside an unfinished native MainTick: Logic
            // may already have repaired a building, but DoList and the frame
            // commit are still pending. Observe only its committed result.
            if pending_network_wait {
                return Ok(());
            }
            battle.step(host, committed, is_host, &mut self.actions)?;
            if committed >= required_frames {
                let owners = host.owners_mut();
                let missing = battle.missing(owners.match_state.sim_runtime)?;
                ensure!(
                    missing.is_empty(),
                    "Battle opening incomplete: {}; missing {}",
                    battle.phase(),
                    missing.join(", ")
                );
                let live = owners
                    .match_state
                    .live_network
                    .as_ref()
                    .context("live transport")?;
                if lan_battle_prefix
                    || live.uses_sequenced_lockstep()
                    || live
                        .peers()
                        .iter()
                        .all(|peer| peer.frame() >= required_frames as i32)
                {
                    MoviesCapture::restore_neutral_pointer(
                        &owners.renderer.gpu,
                        owners.match_state.input,
                    );
                    self.phase = Phase::Finished;
                }
            }
            return Ok(());
        }
        if self.shared_campaign() {
            self.campaign_inputs(host, committed, frame)?;
        } else if committed >= 10 && self.actor.is_none() {
            self.issue_move(host, committed)?;
        }
        if !self.shared_campaign() && committed >= 80 && !self.stopped {
            let actor = self.actor.context("local move actor")?;
            battle::mobile_stop_with_keyboard(host, actor)?;
            self.stopped = true;
            self.actions
                .push(json!({"native_frame":committed,"input":"Stop","actor":actor}));
        }
        let owners = host.owners_mut();
        let live = owners
            .match_state
            .live_network
            .as_ref()
            .context("live transport")?;
        if self.checksums.len() >= self.required_frames() as usize
            && self.stopped
            && self.simple_inputs_applied()
            && self.stop_observation.position().is_some()
            // The survivor must arm from its own committed prefix: the
            // finishing guest may exit at300 before sending frame300's
            // advertisement. The pair receipt compares both300-frame rings.
            && (self.failure.is_some() || self.shared_campaign()
                // Sequenced delivery has independent reader cursors, rather
                // than native peer frame advertisements. The pair runner
                // compares both clients' actual committed prefix receipts.
                || live.uses_sequenced_lockstep()
                || live
                    .peers()
                    .iter()
                    .all(|peer| peer.frame() >= self.required_frames() as i32))
        {
            if let Some(ai) = &self.ai {
                ensure!(
                    ai.activity.is_some(),
                    "AI House had no observed factory progress or new live entity; snapshot={}",
                    ai.snapshot(&owners.match_state.as_view())?
                );
            }
            ensure!(
                self.observed_movement,
                "Move never changed the actor's cell"
            );
            let entity = owners
                .match_state
                .sim_runtime
                .runtime()
                .context("simulation")?
                .simulation
                .entities()
                .get(self.actor.context("actor")?)
                .context("actor")?;
            ensure!(
                self.stop_observation.position() == Some(&serde_json::to_value(entity.position)?)
                    && entity.navigation.nav_com().is_none()
                    && entity.navigation.nav_queue().is_empty(),
                "Stop did not retain a stable position through the final frames"
            );
            // Full actor/path reads above require the authoritative runtime.
            // Ending observation just after Stop would allow threaded ticks
            // and expose the renderer's entity-free copy to the next sample.
            owners
                .match_state
                .match_diagnostics
                .end_command_observation();
            MoviesCapture::restore_neutral_pointer(
                &owners.renderer.gpu,
                owners.match_state.input,
            );
            if let Some(failure) = self.failure.as_mut() {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                );
                failure.arm(&owners.match_state.as_view(), rules, owners.strings)?;
                self.event(
                    frame,
                    if self.target.desync_failure() {
                        "shared 300-frame prefix complete; awaiting external scoped FRAMEINFO corruption"
                    } else {
                        "shared 300-frame prefix complete; host awaits real peer disappearance"
                    },
                );
            } else {
                self.phase = Phase::Finished;
            }
        }
        Ok(())
    }

    fn issue_move(&mut self, host: &mut dyn ShellCaptureHost, frame: u32) -> Result<()> {
        host.owners_mut()
            .match_state
            .match_diagnostics
            .begin_command_observation();
        let (actor, from, to) = battle::mobile_move_with_mouse(host)?;
        self.actor = Some(actor);
        self.origin = Some(from);
        self.actions.push(json!({"native_frame":frame,"input":"tactical Move","actor":actor,"from":from,"target":to}));
        Ok(())
    }

    fn simple_inputs_applied(&self) -> bool {
        self.actions.len() == 2
            && self
                .actions
                .iter()
                .all(|action| action.get("application_frame").is_some())
    }

    fn observe_simple_input_applications(
        &mut self,
        match_diagnostics: &mut MatchDiagnosticsState,
        frame: u32,
    ) -> Result<()> {
        for execution in match_diagnostics.take_command_observations()? {
            self.observe_simple_input_application(frame, execution)?;
        }
        if self.ai.is_some() {
            for action in &self.actions {
                let issued = action["native_frame"]
                    .as_u64()
                    .context("input issue frame")?;
                ensure!(
                    action.get("application_frame").is_some()
                        || u64::from(frame) <= issued + u64::from(SOLO_AI_INPUT_BOUND_FRAMES),
                    "solo AI {} has no receiver application within {SOLO_AI_INPUT_BOUND_FRAMES} native frame of click at {issued}; observed frame {frame}",
                    action["input"]
                );
            }
        }
        Ok(())
    }

    fn observe_simple_input_application(
        &mut self,
        frame: u32,
        execution: crate::app::match_diagnostics::CommandExecutionObservation,
    ) -> Result<()> {
        use crate::sim::command::{MegaMissionOrder, MegaMissionRecord, StopRecord};
        use crate::sim::components::NavTargetRef;
        use crate::sim::mission::{MissionId, MissionType};
        let Some(actor) = self.actor else {
            return Ok(());
        };
        if execution.actor != Some(actor) {
            return Ok(());
        }
        let (input, target) = if let Some(command) = MegaMissionRecord::decode(&execution.record) {
            let MegaMissionOrder::Move { target_x, target_y } = command.order else {
                return Ok(());
            };
            (
                "tactical Move",
                Some((u16::try_from(target_x)?, u16::try_from(target_y)?)),
            )
        } else if StopRecord::decode(&execution.record).is_some() {
            ("Stop", None)
        } else {
            return Ok(());
        };
        let Some(action) = self
            .actions
            .iter_mut()
            .find(|action| action["input"] == input)
        else {
            return Ok(());
        };
        let issued = u32::try_from(
            action["native_frame"]
                .as_u64()
                .context("input issue frame")?,
        )?;
        ensure!(
            execution.applied,
            "simple {input} receiver rejected actor {actor}"
        );
        ensure!(
            action.get("application_frame").is_none(),
            "duplicate simple {input} application"
        );
        // The production callback records the dispatch frame, before commit.
        // Online input is scheduled against the relay clock, so neither the
        // local click frame nor MaxAhead bounds when a catching-up client sees it.
        let delay = execution
            .frame
            .checked_sub(issued)
            .context("input applied before its click")?;
        if self.ai.is_some() {
            ensure!(
                delay <= SOLO_AI_INPUT_BOUND_FRAMES,
                "solo AI {input} applied {delay} native frames after click at {issued}; scheduled={}, applied={}",
                execution.record.frame_stamp(),
                execution.frame
            );
        }
        if let Some((x, y)) = target {
            ensure!(
                action["target"] == json!([x, y]),
                "Move receiver target differs from tactical click"
            );
            let moving = MissionId::from_known(MissionType::Move).raw();
            ensure!(
                (execution.destination == Some(NavTargetRef::cell(x, y))
                    && execution
                        .mission
                        .is_some_and(|(current, queued)| current == moving || queued == moving))
                    || (execution.cell == Some((x, y)) && execution.destination.is_none()),
                "Move receiver did not install or reach the clicked destination"
            );
        } else {
            ensure!(
                execution.mission.is_some() && execution.destination.is_none(),
                "Stop receiver retained a destination"
            );
        }
        action["application_frame"] = json!(execution.frame);
        action["application_observed_at_frame"] = json!(frame);
        action["scheduled_frame"] = json!(execution.record.frame_stamp());
        action["delay_frames"] = json!(delay);
        action["applied"] = json!(execution.applied);
        action["receiver"] = json!({"destination":execution.destination,"cell":execution.cell,"mission":execution.mission});
        action["timing"] = json!(execution.timing.as_ref().map(|timing| json!({
            "fps":timing.fps,"frame_send_rate":timing.frame_send_rate,"max_ahead":timing.max_ahead})));
        log::info!(
            "Simple capture {input}: issued={issued}, scheduled={}, applied={}, observed={frame}",
            execution.record.frame_stamp(),
            execution.frame
        );
        Ok(())
    }

    /// An incomplete opt-in latency round. Its partial receipt is still
    /// written before the capture outcome fails.
    pub(super) fn measurement_failure(&self) -> Option<String> {
        self.rounds
            .as_ref()?
            .latency_failure()
            .map(|failure| format!("online latency measurement incomplete in {failure}"))
    }

    pub(super) fn receipt(
        &self,
        frontend: &ShellFrontendView<'_>,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Result<Value> {
        if let Some(run) = &self.cooperative {
            if let Some(online) = &self.rounds {
                return Ok(json!({"target":format!("{:?}",self.target),
                    "service_boundary":"two independent App processes; normal WOL UI, deployed HTTPS lobby, authenticated UDP relay; ordinary frame boundary",
                    "scope":"online Cooperative: C0 campaign in the room's options, the first stage won on both, BC6 Continue, the kept room on the next stage and its loading over the relay; bounded runtime validation, not native parity",
                    "process_id":std::process::id(),"startup":self.startup,
                    "online":online.cooperative_receipt(),"cooperative":run.receipt(frontend.chrome.screen(), match_state.sim_runtime)?}));
            }
            return Ok(json!({"target":format!("{:?}",self.target),
                "service_boundary":"two independent App processes; real UDP/global/private queues; ordinary frame boundary",
                "scope":"LAN Cooperative: C0 campaign, B6 Observe by both, BC6 records and the retried mission's loading over real UDP; bounded runtime validation, not native parity",
                "process_id":std::process::id(),"startup":self.startup,"route":self.route,
                "cooperative":run.receipt(frontend.chrome.screen(), match_state.sim_runtime)?}));
        }
        if let Some(online) = &self.rounds {
            return online.receipt(match_state.live_network);
        }
        self.round_receipt(match_state, rules)
    }

    fn round_receipt(
        &self,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Result<Value> {
        ensure!(self.ready(), "live LAN capture has not finished");
        self.observed_receipt(match_state, rules)
    }

    fn observed_receipt(
        &self,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Result<Value> {
        ensure!(
            !self.simulation_hashes.is_empty(),
            "live capture has no recorded simulation hashes"
        );
        let sim = &match_state
            .sim_runtime
            .runtime()
            .context("simulation")?
            .simulation;
        let live = match_state.live_network;
        ensure!(
            live.is_some()
                || self
                    .failure
                    .as_ref()
                    .is_some_and(|failure| failure.returned()),
            "finished live capture lost its transport"
        );
        let mut receipt = json!({"target":format!("{:?}",self.target),"service_boundary":if self.ai.is_some() {"one App process; real HTTPS/UDP relay; ordinary frame boundary"} else if self.target.online() {"independent App processes; real HTTPS/UDP relay; ordinary frame boundary"} else {"two independent App processes; real UDP/global/private queues; ordinary frame boundary"},
            "scope":if self.target.desync_failure() { "real300-frame CRC and strong-hash prefix followed by external scoped FRAMEINFO corruption, actual checksum CE Stop and ordinary LAN lobby cleanup" } else if self.failure.is_some() { "shared 300-frame prefix followed by real peer disappearance and ordinary wait recovery or Quit; bounded runtime validation, not whole-match/native parity" } else if self.target.online() {"observed production match before real outcome; tactical commands and simulation checksums"} else if self.battle.is_some() { "Battle opening, paid GI rally/combat, paid GAPILE repair and sale with an unfinished Infantry queue, natural crew, refunds and cleanup, then former-foundation Move; bounded runtime validation, not whole-match/native parity" } else { "300 native frames and local Move/Stop; bounded runtime validation, not whole-match/native parity" },
            "process_id":std::process::id(),
            "participant_count":self.startup.as_ref().and_then(|startup|startup["sources"].as_array()).map_or(self.expected_players,Vec::len),
            "configured_participant_count":self.expected_players,"active_participant_count":live.map(|live|live.peers().len()+1),"cpu_count":usize::from(self.ai.is_some()),
            "active_mobile_count":sim.entities().iter_with_core().filter(|&(_, entity, core)|core.is_alive() && !core.status().in_limbo() && matches!(entity.category(),crate::map::entities::EntityCategory::Infantry | crate::map::entities::EntityCategory::Unit)).count(),
            "required_frames":self.required_frames(),"battle":self.battle.as_ref().map(|battle| battle.receipt(match_state, rules)).transpose()?,
            "failure":self.failure.as_ref().map(|failure| failure.receipt()),"mass_input":self.mass.as_ref().map(mass::MassInput::receipt),
            "ai_activity":self.ai.as_ref().map(AiActivity::receipt).transpose()?,
            "solo_ai_input_bound_native_frames":self.ai.as_ref().map(|_| SOLO_AI_INPUT_BOUND_FRAMES),
            "production_broadcast":self.config.as_ref().map(|config|matches!(config.transport,LiveLanTransport::ProductionBroadcast)),
            "bind":self.config.as_ref().and_then(|config|config.transport.explicit_endpoints()).map(|(bind,_)|bind.to_string()),"peer":self.config.as_ref().and_then(|config|config.transport.explicit_endpoints()).map(|(_,peer)|peer.to_string()),"startup":self.startup,"map_admission":self.map_admission,
            "native_checksums":self.checksums,"simulation_hashes":self.simulation_hashes,
            "simulation_hash_interval":crate::sim::replay::PLAY_HASH_INTERVAL.get(),
            "actions":self.actions,"actor_last_seen":self.actor_last_seen,"observed_movement":self.observed_movement,"stopped_position":self.stop_observation.position(),"stop_settled_at_frame":self.stop_observation.settled.as_ref().map(|(frame,_)|frame),"route":self.route,
            "final_native_frame":sim.session().binary_frame(),"checksum_failure":format!("{:?}",sim.pending_network_failure()),
            "sent_commands":live.map(|live| live.sent_commands()),"peers":live.map(|live| live.peers().iter().map(|peer| json!({"house":peer.house_id(),"frame":peer.frame(),"advertised_commands":peer.advertised_commands(),"received_commands":peer.received_commands()})).collect::<Vec<_>>()),
            "mobile_objects":sim.entities().iter_with_core().filter(|&(_, entity, _)| matches!(entity.category(), crate::map::entities::EntityCategory::Infantry | crate::map::entities::EntityCategory::Unit)).map(|(id, entity, core)| json!({"id":id,"owner":sim.interner().resolve(entity.owner()),"position":entity.position,"alive":core.is_alive()})).collect::<Vec<_>>() });
        receipt["latency"] = json!(self.latency.as_ref().map(latency::LatencyCapture::receipt));
        receipt["setup_catalog"] = json!(self.setup_catalog);
        if self.shared_campaign() {
            receipt["scope"] =
                json!("Installed campaign, host Move and guest Stop on one shared unit over LAN");
            receipt["campaign"] = json!(match_state.session.campaign_room());
        }
        receipt["gameplay_rules"] = json!(match_state.sim_runtime.runtime().map(|runtime| {
            let rules = &runtime.resources.rules;
            json!({"tiberium_types":rules.tiberium_types.len(),
                "countries":rules.cooperative_country_candidates().map(|(id,_)|id).collect::<Vec<_>>(),
                "colors":rules.skirmish_colors()})
        }));
        Ok(receipt)
    }
}

/// Reuse the rendered hitbox and ordinary pointer handlers for both network
/// entry routes; never inject a main-menu result from the capture driver.
fn click_main_menu(
    host: &mut dyn ShellCaptureHost,
    control: crate::ui::main_menu_shell::MainMenuControlId,
) -> Result<()> {
    {
        let owners = host.owners_mut();
        let layout = crate::app::frontend::shell_layout::main_menu_layout(
            &owners.renderer.gpu,
            owners.settings.wide_main_menu(),
        );
        let rect = layout
            .buttons
            .iter()
            .find(|button| button.id == control)
            .context("rendered multiplayer main-menu button")?
            .rect;
        set_window_pointer_to_rect_center(
            owners.renderer,
            owners.frontend.chrome.screen(),
            owners.match_state.input,
            rect,
        );
    }
    entry::handle_main_menu_shell_mouse(host, None);
    entry::handle_main_menu_shell_mouse(host, Some(true));
    entry::handle_main_menu_shell_mouse(host, Some(false));
    {
        let owners = host.owners_mut();
        MoviesCapture::restore_neutral_pointer(&owners.renderer.gpu, owners.match_state.input);
    }
    Ok(())
}

/// Read committed observations from the one diagnostic replay owner. This
/// capture neither computes another hash nor admits command journals as state.
fn recorded_simulation_hashes(
    replay: &ReplayLog,
    through_tick: Option<u64>,
) -> Result<Vec<(u64, u64)>> {
    let hashes: Vec<_> = replay
        .ticks
        .iter()
        .filter(|tick| through_tick.is_none_or(|limit| tick.tick <= limit))
        .filter_map(|tick| tick.state_hash.map(|hash| (tick.tick, hash)))
        .collect();
    ensure!(!hashes.is_empty(), "diagnostic replay has no state hashes");
    Ok(hashes)
}

fn terminal_simulation_receipt(
    match_state: &ShellMatchView<'_>,
    replay_path: Option<&Path>,
) -> Result<Value> {
    let sim = &match_state
        .sim_runtime
        .runtime()
        .context("terminal simulation")?
        .simulation;
    ensure!(
        sim.terminal_score_snapshot().is_some(),
        "multiplayer result has no terminal score snapshot"
    );
    let saved_replay;
    let replay = if let Some(replay) = match_state.match_diagnostics.replay_log() {
        replay
    } else {
        saved_replay = ReplayLog::load(replay_path.context("saved match diagnostic replay")?)?;
        &saved_replay
    };
    let hashes = recorded_simulation_hashes(replay, None)?;
    let (tick, hash) = hashes.last().copied().context("terminal replay hash")?;
    ensure!(
        tick == sim.session().tick(),
        "result lacks the terminal frame's recorded simulation hash"
    );
    Ok(
        json!({"tick":tick,"native_frame":sim.session().binary_frame(),
        "hash":hash,"recorded_hashes":hashes,"score_finalized":true,
        "state_hash_owners":sim.state_hash_owners().to_vec()}),
    )
}

fn local_owner(session: &MatchSession) -> Result<String> {
    let launch = session.network_setup().context("network setup")?;
    if session.campaign_room().is_some() {
        return session
            .network_source_owner(launch.local_player_index)
            .context("campaign player House");
    }
    crate::sim::scenario_bootstrap::normalized_launch_slots(launch)
        .into_iter()
        .find(|slot| slot.is_controlled_by(launch.local_player_index))
        .map(|slot| slot.owner_name)
        .context("local normalized House")
}

/// Source membership is the frozen launch; House IDs come only from the
/// constructed world, never a previous resident runtime.
fn startup_receipt(wol: Option<&WolVisit>, match_state: &ShellMatchView<'_>) -> Result<Value> {
    let session = match_state.session;
    let launch = session.network_setup().context("network setup")?;
    let sim = &match_state
        .sim_runtime
        .runtime()
        .context("simulation")?
        .simulation;
    Ok(json!({
        "match_id":crate::app::shell_wol::online_match_id(wol),
        "seed":session.network_start_seed(),
        "map":launch.selected_map_file,
        "max_ahead":session.network_max_ahead_frames(),
        "local_source":launch.local_player_index,
        "sources":launch.humans.iter().enumerate().map(|(source,human)|json!({
            "source":source,"name":human.name,"raw_row":human.raw_slot_index,"slot":human.slot,
            "house":crate::app::match_runtime::network_match::source_house(session,sim,source),
            "endpoint":session.network_endpoint(source).map(|address|address.to_string())
        })).collect::<Vec<_>>()
    }))
}
