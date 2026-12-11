//! Native recording stream plus deterministic diagnostic-log helpers.
//!
//! Retail recordings are not save games. They contain a fixed startup header,
//! then presentation/sync records plus command batches at the command-transfer
//! rungs selected by the running session. Playback rebuilds the scenario
//! normally from the recorded header and consumes both record kinds at their
//! original scheduler rungs.
//!
//! [`ReplayLog`] is the Rust command/hash recording. It retains the admitted
//! rule policy and control grants in its authored startup for verification
//! through the normal loader and frame owner. Shared PlanMgr events are
//! regenerated at their native publication rungs.
//! It is separate from [`NativeReplay`]. Production
//! does not record or play native streams yet; only tests build
//! [`NativeReplay`], which is kept for native recording playback.

use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::rules::ruleset::RuleSet;
use crate::sim::command::{CommandEnvelope, CommandRecord};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::PathGrid;
use crate::sim::scenario_session::ScenarioPauseChange;
use crate::sim::skirmish_cheats::SkirmishCheat;
use crate::sim::world::Simulation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::TickLane;

pub use crate::sim::scenario_services::{ScenarioPauseInput, ScenarioServiceInput};
pub use vera20k_sim_world::sim::replay::*;

/// Inputs admitted between frames in the diagnostic replay. Existing scenario
/// services keep their original JSON string representation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RecordedServiceInput {
    Scenario(ScenarioServiceInput),
    Cheat { skirmish_cheat: SkirmishCheat },
}

impl RecordedServiceInput {
    fn replay(
        &self,
        sim: &mut Simulation,
        rules: &RuleSet,
    ) -> Result<Vec<crate::sim::trigger_runtime::TriggerEffect>> {
        match self {
            Self::Scenario(service) => Ok(service.apply(sim)),
            Self::Cheat { skirmish_cheat } => {
                sim.apply_skirmish_cheat(skirmish_cheat, rules)
                    .map_err(|reason| {
                        anyhow::anyhow!("recorded skirmish cheat rejected: {reason}")
                    })?;
                Ok(Vec::new())
            }
        }
    }
}

/// One tick in the Rust-only deterministic diagnostic log.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayTick {
    pub tick: u64,
    pub commands: Vec<CommandEnvelope>,
    /// The state hash after this tick, on the ticks that hashed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_hash: Option<u64>,
    /// Ordered inputs after this frame's hash and before the next frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenario_services: Vec<RecordedServiceInput>,
}

/// Rich Rust-only command/hash log used by tests and diagnostics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayLog {
    pub header: ReplayHeader,
    /// Present only for a self-contained, freshly constructed authored match.
    /// Diagnostic segments without a fresh launch record commands and hashes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup: Option<Box<ReplayStartup>>,
    pub ticks: Vec<ReplayTick>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub initial_scenario_services: Vec<RecordedServiceInput>,
    /// Independent endpoint, sampled after the last out-of-frame service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ending: Option<ReplayEnding>,
}

impl ReplayLog {
    #[cfg(any(test, feature = "test-support"))]
    pub fn ending_terminal_score_mut_for_test(
        &mut self,
    ) -> Option<&mut crate::sim::score::TerminalScoreSnapshot> {
        self.ending.as_mut()?.terminal_score_snapshot.as_mut()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReplayEnding {
    state_hash: u64,
    terminal_score_snapshot: Option<crate::sim::score::TerminalScoreSnapshot>,
}

/// 7: the command stream may hold VERA's per-building superweapon launch
/// (`SuperBuildingPlaceRecord`, 0x35), which a version-6 build cannot run.
const REPLAY_STARTUP_VERSION: u32 = 6;

mod blueprint;
pub use blueprint::{MatchStartBlueprint, ReplayLaunch, ReplayLaunchInput};

/// Accepted inputs needed in addition to the authored setup and frame-zero world.
#[derive(Debug, Default)]
pub struct ReplayStartOptions {
    pub every_frame_network: bool,
    pub quick_coop_starts: bool,
    pub personal_rules: crate::rules::personal_rules::PersonalRules,
    pub campaign_carry_over: Option<crate::sim::campaign_carry_over::CampaignCarryOver>,
}

/// The deterministic launch and frame-zero simulation session carry the
/// admitted rule policy and control grants. Transport and its endpoints,
/// service sessions and credentials stay in the live network owners.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayStartup {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_inis: Option<crate::rules::room_inis::RecordedRoomRules>,
    #[serde(default)]
    native_id_prefix: Option<u32>,
    /// The raw computer slots that used the adaptive commander at frame zero.
    /// A replay from before the commander has none and uses the old team AI.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    vera_commander_slots: Vec<u8>,
    tick_ms: u32,
    map_hash: u64,
    map_payload_len: usize,
    map_sha256: String,
    blueprint: MatchStartBlueprint,
    scenario_rng: crate::sim::rng::SimRng,
    main_rng: crate::sim::rng::SimRng,
    mapgen_rng: crate::sim::rng::SimRng,
    initial_hash: u64,
    every_frame_network: bool,
}

impl ReplayStartup {
    pub fn map_sha256(&self) -> &str {
        &self.map_sha256
    }

    pub fn blueprint(&self) -> &MatchStartBlueprint {
        &self.blueprint
    }

    pub fn session(&self) -> &crate::sim::scenario_session::ScenarioSession {
        self.blueprint.admitted()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_native_id_prefix_for_test(&mut self, prefix: Option<u32>) {
        self.native_id_prefix = prefix;
    }

    pub fn seed(&self) -> u32 {
        self.session().seed() as u32
    }

    pub fn game_mode(&self) -> crate::sim::scenario_session::ScenarioGameMode {
        self.recorded_game_mode()
    }

    pub fn recorded_game_mode(&self) -> crate::sim::scenario_session::ScenarioGameMode {
        self.session().game_mode()
    }

    pub fn rule_policy(&self) -> crate::rules::rule_policy::RulePolicy {
        self.session().rule_policy()
    }

    pub fn control_grants(&self) -> &[crate::sim::control_authority::ControlGrant] {
        self.session().control_grants()
    }

    pub fn authored_campaign(
        &self,
    ) -> Option<&crate::sim::scenario_bootstrap::AuthoredCampaignStart> {
        self.blueprint.map_houses()
    }

    /// Recorded before the first game frame, including older v6 solo starts.
    pub fn tiberium_flags(&self) -> crate::sim::scenario_session::TiberiumFlags {
        crate::sim::scenario_session::TiberiumFlags {
            accelerated_growth: self.session().tiberium_grows_flag(),
            spreads: self.session().tiberium_spreads_flag(),
        }
    }

    pub fn game_speed(&self) -> i32 {
        self.session().game_options().game_speed
    }

    pub fn launch_descriptor(
        &self,
        map_file: &str,
    ) -> Result<crate::sim::scenario_bootstrap::MatchLaunchDescriptor> {
        self.blueprint
            .launch_descriptor(map_file, &self.vera_commander_slots)
    }

    pub fn map_name(&self) -> &str {
        self.session().map_name()
    }

    pub fn native_id_prefix(&self) -> Result<u32> {
        self.native_id_prefix
            .context("replay lacks its native-ID startup prefix; record a fresh match")
    }

    pub fn capture(
        runtime: &crate::sim::runtime::SimRuntime,
        launch: ReplayLaunchInput<'_>,
        source: &crate::map::source::LoadedMapSource,
        map_hash: u64,
        tick_ms: u32,
        options: ReplayStartOptions,
    ) -> Result<Self> {
        let sim = &runtime.simulation;
        anyhow::ensure!(
            sim.session().tick() == 0
                && sim.session().binary_frame() == 0
                && sim.session().started(),
            "standalone replay requires a started frame-zero world"
        );
        anyhow::ensure!(
            sim.replay_presentation_enabled(),
            "standalone replay requires the normal App's batched paths, target scans, \
             presentation effect anims and turn streams"
        );
        let map_name = match launch {
            ReplayLaunchInput::Slots(session) => crate::map::source::portable_map_name(
                session
                    .selected_map_file
                    .as_deref()
                    .context("replay launch map")?,
            ),
            ReplayLaunchInput::MapHouses(_) => sim.session().map_name(),
        };
        crate::map::source::validate_network_map_name(map_name)?;
        anyhow::ensure!(
            map_name == sim.session().map_name(),
            "replay launch map differs from its world"
        );
        anyhow::ensure!(
            source.is_authored(),
            "generated/legacy maps lack authored replay startup"
        );
        let (map_payload_len, map_sha256) = source
            .physical_identity()
            .context("replay physical map identity")?;
        anyhow::ensure!(
            crate::map::source::valid_source_sha256(map_sha256),
            "invalid replay map identity"
        );
        anyhow::ensure!(
            tick_ms != 0 && tick_ms <= 1000,
            "invalid replay tick duration"
        );
        let every_frame_network = options.every_frame_network;
        let blueprint = MatchStartBlueprint::capture(launch, sim.session(), options)?;
        Ok(Self {
            version: REPLAY_STARTUP_VERSION,
            room_inis: None,
            vera_commander_slots: match launch {
                ReplayLaunchInput::MapHouses(_) => Vec::new(),
                ReplayLaunchInput::Slots(session) => session
                    .opponents
                    .iter()
                    .enumerate()
                    .filter_map(|(index, seat)| {
                        let owner = sim
                            .interner()
                            .get(&crate::skirmish_launch::computer_house_name(index))?;
                        sim.houses()
                            .get(&owner)?
                            .plays_commander()
                            .then_some(seat.raw_slot_index)
                    })
                    .collect(),
            },
            native_id_prefix: Some(
                sim.native_identity_prefix_checkpoint()
                    .context("replay native-ID prefix")?,
            ),
            tick_ms,
            map_hash,
            map_payload_len,
            map_sha256: map_sha256.to_owned(),
            blueprint,
            scenario_rng: sim.scenario_rng().clone(),
            main_rng: sim.main_rng().clone(),
            mapgen_rng: sim.mapgen_rng().clone(),
            initial_hash: sim.state_hash(),
            every_frame_network,
        })
    }

    pub fn validate_header(&self, header: &ReplayHeader) -> Result<()> {
        check_replay_version(header.version, REPLAY_VERSION, "diagnostic replay")?;
        check_replay_version(self.version, REPLAY_STARTUP_VERSION, "replay startup")?;
        self.native_id_prefix()?;
        anyhow::ensure!(
            self.tick_ms != 0
                && self.tick_ms <= 1000
                && header.tick_hz != 0
                && 1000 / header.tick_hz == self.tick_ms,
            "replay tick duration/header disagree"
        );
        anyhow::ensure!(
            header.seed == self.session().seed() && header.seed <= u64::from(u32::MAX),
            "replay seed/header disagree"
        );
        anyhow::ensure!(
            header.map_name == self.map_name(),
            "replay map/header disagree"
        );
        crate::map::source::validate_network_map_name(&header.map_name)?;
        self.blueprint.validate()?;
        anyhow::ensure!(
            self.map_payload_len > 0 && crate::map::source::valid_source_sha256(&self.map_sha256),
            "invalid replay map identity"
        );
        anyhow::ensure!(
            self.session().tick() == 0 && self.session().binary_frame() == 0,
            "replay startup is not frame zero"
        );
        anyhow::ensure!(
            header.pixel_conversion_bounds == self.session().pixel_conversion_bounds(),
            "replay pixel bounds/header disagree"
        );
        Ok(())
    }
}

fn check_replay_version(actual: u32, expected: u32, format: &str) -> Result<()> {
    anyhow::ensure!(
        actual == expected,
        "incompatible {format} version {actual}; expected {expected}. Record a fresh replay."
    );
    Ok(())
}

impl ReplayLog {
    /// Validate the immutable startup before a CLI or rendered loader opens
    /// assets. Diagnostic-only segments cannot silently become new matches.
    pub fn standalone_startup(&self) -> Result<&ReplayStartup> {
        let startup = self
            .startup
            .as_deref()
            .context("diagnostic log has no standalone startup; record a fresh authored match")?;
        startup.validate_header(&self.header)?;
        self.ending
            .as_ref()
            .context("diagnostic replay has no completed endpoint")?;
        Ok(startup)
    }

    pub fn new(header: ReplayHeader) -> Self {
        Self {
            header,
            startup: None,
            ticks: Vec::new(),
            initial_scenario_services: Vec::new(),
            ending: None,
        }
    }

    pub fn finish(&mut self, sim: &Simulation) {
        self.ending =
            (self.startup.is_some() && !sim.has_suspended_frame()).then(|| ReplayEnding {
                state_hash: sim.state_hash(),
                terminal_score_snapshot: sim.terminal_score_snapshot().cloned(),
            });
    }

    fn validate_ending(&self, sim: &Simulation) -> Result<()> {
        if let Some(ending) = &self.ending {
            let state_hash = sim.state_hash();
            anyhow::ensure!(
                state_hash == ending.state_hash,
                "replay final state hash mismatch: recorded {:#018x}, replayed {state_hash:#018x}",
                ending.state_hash
            );
            anyhow::ensure!(
                sim.terminal_score_snapshot() == ending.terminal_score_snapshot.as_ref(),
                "replay terminal score snapshot differs"
            );
        }
        Ok(())
    }

    pub fn record_tick(
        &mut self,
        tick: u64,
        commands: Vec<CommandEnvelope>,
        state_hash: Option<u64>,
    ) {
        self.ending = None;
        self.ticks.push(ReplayTick {
            tick,
            commands,
            state_hash,
            scenario_services: Vec::new(),
        });
    }

    /// Apply and record at one boundary so live service cannot omit its input.
    pub fn apply_scenario_service(
        &mut self,
        sim: &mut Simulation,
        input: ScenarioServiceInput,
    ) -> Vec<crate::sim::trigger_runtime::TriggerEffect> {
        let effects = input.apply(sim);
        // A timed pause also polls an inactive Chrono effect. It changes nothing.
        if input != ScenarioServiceInput::StepChronoScreen || !effects.is_empty() {
            self.record_service(RecordedServiceInput::Scenario(input));
        }
        effects
    }

    /// [`Self::apply_scenario_service`] for a pause service, with its typed
    /// change: it records the same input at the same boundary.
    pub fn apply_scenario_pause(
        &mut self,
        sim: &mut Simulation,
        input: ScenarioPauseInput,
    ) -> ScenarioPauseChange {
        let change = input.apply(sim);
        self.record_service(RecordedServiceInput::Scenario(input.into()));
        change
    }

    /// Record every admitted cheat at the boundary where it changed the world.
    pub fn apply_skirmish_cheat(
        &mut self,
        sim: &mut Simulation,
        rules: &RuleSet,
        command: SkirmishCheat,
    ) -> Result<crate::sim::skirmish_cheats::CheatEffect, &'static str> {
        let effect = sim.apply_skirmish_cheat(&command, rules)?;
        self.record_service(RecordedServiceInput::Cheat {
            skirmish_cheat: command,
        });
        Ok(effect)
    }

    fn record_service(&mut self, input: RecordedServiceInput) {
        self.ending = None;
        match self.ticks.last_mut() {
            Some(frame) => frame.scenario_services.push(input),
            None => self.initial_scenario_services.push(input),
        }
    }

    pub fn write_json(&self, writer: &mut impl std::io::Write) -> Result<()> {
        use std::io::Write;
        // Keep every record and hash while bounding the serialization buffer;
        // a scale match's fixed byte arrays need no per-element indentation.
        let mut buffered = std::io::BufWriter::new(writer);
        serde_json::to_writer(&mut buffered, self).context("Failed to write diagnostic log")?;
        // BufWriter's Drop discards errors. The segment owner must observe a
        // final write/flush failure so it retains the log and removes the file.
        buffered.flush().context("Failed to flush diagnostic log")
    }

    pub fn load(path: &Path) -> Result<Self> {
        Self::load_bound(path).map(|(replay, _)| replay)
    }

    /// Decode and bind the exact immutable bytes used by a rendered capture.
    pub fn load_bound(path: &Path) -> Result<(Self, String)> {
        use std::io::Read;
        let mut bytes = Vec::new();
        replay_reader(path)?.read_to_end(&mut bytes)?;
        let replay = Self::decode_json(&bytes)?;
        Ok((replay, crate::util::sha256::sha256_hex(&bytes)))
    }

    /// Read the list entry without allocating the recorded frame journal.
    pub fn inspect(
        path: &Path,
    ) -> Result<(String, crate::sim::scenario_session::ScenarioGameMode)> {
        #[derive(Deserialize)]
        struct Inspection {
            header: ReplayHeader,
            startup: Option<ReplayStartup>,
            ending: Option<serde::de::IgnoredAny>,
        }

        let file: Inspection =
            serde_json::from_reader(std::io::BufReader::new(replay_reader(path)?))?;
        let startup = file
            .startup
            .context("diagnostic log has no standalone startup")?;
        startup.validate_header(&file.header)?;
        file.ending
            .context("diagnostic replay has no completed endpoint")?;
        Ok((file.header.map_name, startup.recorded_game_mode()))
    }

    pub fn decode_json(bytes: &[u8]) -> Result<Self> {
        // Use only version fields before decoding the startup/session shape.
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }

        #[derive(Deserialize)]
        struct Versions {
            header: Version,
            startup: Option<Version>,
        }

        let versions: Versions =
            serde_json::from_slice(bytes).context("Failed to read diagnostic JSON versions")?;
        check_replay_version(versions.header.version, REPLAY_VERSION, "diagnostic replay")?;
        if let Some(startup) = versions.startup {
            check_replay_version(startup.version, REPLAY_STARTUP_VERSION, "replay startup")?;
        }
        serde_json::from_slice(bytes).context("Failed to parse deterministic diagnostic JSON")
    }
}

fn replay_reader(path: &Path) -> Result<Box<dyn std::io::Read>> {
    let file = std::fs::File::open(path)
        .with_context(|| format!("Failed to open diagnostic log: {}", path.display()))?;
    if path.extension().is_some_and(|ext| ext == "gz") {
        Ok(Box::new(flate2::read::GzDecoder::new(file)))
    } else {
        Ok(Box::new(file))
    }
}

/// Headless runner for the Rust-only deterministic diagnostic log.
pub struct ReplayRunner;

#[derive(Debug, Serialize)]
pub struct ReplayVerification {
    pub ticks: usize,
    pub checked_hashes: usize,
    pub final_tick: u64,
    pub final_state_hash: u64,
    pub terminal_score_snapshot: Option<crate::sim::score::TerminalScoreSnapshot>,
}

/// Only the queue-exchange decision differs from native diagnostic playback:
/// canonical records already contain their accepted frame and source order.
/// The existing checksum owner and simulation dispatcher remain shared.
pub struct ReplayNetworkBoundary {
    pub checksum: crate::sim::command_queue::FrameChecksumState,
    pub every_frame_network: bool,
}

impl crate::sim::world::NetworkCommandBoundary for ReplayNetworkBoundary {
    fn exchange_commands(
        &mut self,
        context: crate::sim::world::NetworkQueueContext,
        _queues: &mut crate::sim::world::NetworkCommandQueues<'_>,
    ) -> std::result::Result<
        Option<crate::sim::world::NetworkQueuePass>,
        crate::sim::world::NetworkCommandError,
    > {
        Ok(self.every_frame_network.then_some(if context.frame == 0 {
            crate::sim::world::NetworkQueuePass::SkipDispatch
        } else {
            crate::sim::world::NetworkQueuePass::Dispatch
        }))
    }

    fn record_frame_checksum(&mut self, frame: u32, checksum: u32) {
        self.checksum.record_frame_checksum(frame, checksum);
    }

    fn compare_frame_info(
        &self,
        record: &CommandRecord,
        frame: i32,
    ) -> std::result::Result<bool, crate::sim::world::NetworkCommandError> {
        crate::sim::world::NetworkCommandBoundary::compare_frame_info(&self.checksum, record, frame)
    }
}

/// One playback cursor shared by headless verification and the normal client.
/// Recorded admissions enter the sole SimRuntime transaction; rendering uses
/// that transaction's output, without another Logic or command queue.
pub struct ReplayPlayback {
    replay: std::sync::Arc<ReplayLog>,
    index: usize,
    tick_ms: u32,
    network: ReplayNetworkBoundary,
    initial_effects: Vec<crate::sim::trigger_runtime::TriggerEffect>,
    failure: Option<String>,
}

impl ReplayPlayback {
    /// Bind an authored world after map/rules checks, restoring only the
    /// recorded startup projection. App and headless loaders share this gate.
    pub fn prepare(
        runtime: &mut crate::sim::runtime::SimRuntime,
        replay: std::sync::Arc<ReplayLog>,
        source: &crate::map::source::LoadedMapSource,
        map_hash: u64,
    ) -> Result<Self> {
        let startup = replay.standalone_startup()?;
        anyhow::ensure!(
            source.physical_identity()
                == Some((startup.map_payload_len, startup.map_sha256.as_str())),
            "replay map bytes differ"
        );
        anyhow::ensure!(map_hash == startup.map_hash, "replay parsed map differs");
        anyhow::ensure!(
            runtime.resources.rules.simulation_config_hash() == replay.header.rules_hash,
            "replay rules/art differ"
        );
        let sim = &mut runtime.simulation;
        let reconstructed = sim.session();
        let house_count = sim.houses().len();
        anyhow::ensure!(
            reconstructed.rule_policy() == startup.rule_policy()
                && reconstructed.control_grants() == startup.control_grants()
                && reconstructed.admitted_control_source_count()
                    == startup.session().admitted_control_source_count()
                && reconstructed
                    .network_sources(house_count)
                    .eq(startup.session().network_sources(house_count)),
            "constructed replay rules or source authority differ from the recording"
        );
        startup
            .session()
            .validate_restored_control_grants(sim.houses())?;
        // Restore the incoming single record after Start_Scenario (0x004C6210),
        // as stock Cooperative does. Its globals also reset Tag timers.
        if let Some(record) = startup.blueprint().campaign_carry_over() {
            sim.restore_campaign_carry_over(record, &runtime.resources.rules);
        }
        let admitted = startup.session().clone();
        let admitted = if startup.authored_campaign().is_some() {
            admitted.with_replay_view(Some(sim.session()))
        } else {
            admitted
        };
        sim.restore_replay_startup_state(
            admitted,
            startup.scenario_rng.clone(),
            startup.main_rng.clone(),
            startup.mapgen_rng.clone(),
        )
        .map_err(anyhow::Error::msg)?;
        let tick_ms = startup.tick_ms;
        Self::from_runtime(runtime, replay, tick_ms)
    }

    fn from_runtime(
        runtime: &mut crate::sim::runtime::SimRuntime,
        replay: std::sync::Arc<ReplayLog>,
        tick_ms: u32,
    ) -> Result<Self> {
        runtime
            .simulation
            .set_debug_session_context(crate::sim::cheats::DebugSessionContext::Replay);
        anyhow::ensure!(
            runtime.simulation.session().pixel_conversion_bounds()
                == replay.header.pixel_conversion_bounds,
            "replay pixel conversion bounds differ from the initialized match"
        );
        anyhow::ensure!(
            runtime.simulation.session().seed() == replay.header.seed,
            "replay playback sim must be constructed from header.seed"
        );
        let current = runtime.resources.rules.simulation_config_hash();
        anyhow::ensure!(
            replay.header.rules_hash == 0 || replay.header.rules_hash == current,
            "replay rules hash mismatch: header {:#018x}, current {current:#018x}",
            replay.header.rules_hash
        );
        anyhow::ensure!(
            replay.header.version == REPLAY_VERSION,
            "unsupported replay version"
        );
        anyhow::ensure!(
            runtime.simulation.session().map_name() == replay.header.map_name,
            "replay map name mismatch"
        );
        if let Some(startup) = replay.startup.as_deref() {
            startup.validate_header(&replay.header)?;
            anyhow::ensure!(
                tick_ms == startup.tick_ms
                    && runtime.simulation.state_hash() == startup.initial_hash,
                "reconstructed replay startup hash differs: recorded {:#018x}, reconstructed {:#018x}",
                startup.initial_hash,
                runtime.simulation.state_hash()
            );
        }
        runtime
            .simulation
            .hash_state_every(std::num::NonZeroU64::MIN);
        let mut initial_effects = Vec::new();
        for input in &replay.initial_scenario_services {
            initial_effects
                .extend(input.replay(&mut runtime.simulation, &runtime.resources.rules)?);
        }
        if replay.ticks.is_empty() {
            replay.validate_ending(&runtime.simulation)?;
        }
        let every_frame_network = replay
            .startup
            .as_ref()
            .is_some_and(|startup| startup.every_frame_network);
        Ok(Self {
            replay,
            index: 0,
            tick_ms,
            initial_effects,
            failure: None,
            network: ReplayNetworkBoundary {
                checksum: crate::sim::command_queue::FrameChecksumState::new(),
                every_frame_network,
            },
        })
    }

    pub fn is_finished(&self) -> bool {
        self.index == self.replay.ticks.len()
    }
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }
    pub fn can_advance(&self) -> bool {
        !self.is_finished() && self.failure.is_none()
    }

    /// Return frame-zero presentation effects to the caller installing playback.
    /// This also works when the recording ends without advancing a frame.
    pub fn take_initial_effects(&mut self) -> Vec<crate::sim::trigger_runtime::TriggerEffect> {
        std::mem::take(&mut self.initial_effects)
    }

    pub fn recorded_final_hash(&self) -> Option<u64> {
        self.replay
            .ending
            .as_ref()
            .map(|ending| ending.state_hash)
            .or_else(|| self.replay.ticks.last().and_then(|tick| tick.state_hash))
    }

    /// Advance one recorded frame, retaining the ordinary client's sound,
    /// radar and presentation effects. Only network exchange is substituted.
    pub fn advance(
        &mut self,
        runtime: &mut crate::sim::runtime::SimRuntime,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Result<Option<crate::sim::world::SimFrameOutput>> {
        if !self.can_advance() {
            return Ok(None);
        }
        let result = self.advance_inner(runtime, effects);
        if let Err(error) = &result {
            self.failure = Some(format!("{error:#}"));
        }
        result.map(Some)
    }

    fn advance_inner(
        &mut self,
        runtime: &mut crate::sim::runtime::SimRuntime,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Result<crate::sim::world::SimFrameOutput> {
        let entry = &self.replay.ticks[self.index];
        // A JSON replay carries raw interned ids, and `StringInterner::resolve`
        // panics on an unknown one. A recorded id was interned before its
        // command was issued and playback rebuilds the same interner, so a
        // genuine replay passes; a hand-edited one ends playback with this
        // message, which the replay failure path shows in the game.
        // SynchronizedRecord's placeholder owner is index 0, always interned.
        let interned = runtime.simulation.interner().len();
        let known = |id: crate::sim::intern::InternedId| (id.index() as usize) < interned;
        anyhow::ensure!(
            entry
                .commands
                .iter()
                .all(|command| known(command.owner) && command.payload.interned_ids().all(known)),
            "replay command names an unknown house or type at tick {}",
            entry.tick
        );
        let commands = runtime
            .simulation
            .take_due_replay_commands(entry.commands.iter().cloned());
        let mut output = runtime.advance_frame(
            &commands,
            self.tick_ms,
            crate::sim::world::TickLane::Ordinary,
            &mut effects.reborrow().with_network_commands(&mut self.network),
        )?;
        if output.network_failure.is_some() {
            anyhow::ensure!(
                self.index + 1 == self.replay.ticks.len(),
                "diagnostic log continues after a fatal FRAMEINFO mismatch"
            );
            output = runtime.resume_after_network_failure(
                &mut effects.reborrow().with_network_commands(&mut self.network),
            )?;
        }
        anyhow::ensure!(
            !output.network_waiting && !output.outcome_waiting,
            "replay frame suspended without a recorded completion"
        );
        if self.replay.startup.is_some() {
            // Standalone recordings label the completed frame. Legacy
            // diagnostic segments may instead label its pre-frame input;
            // their accepted stream and hashes still determine playback.
            anyhow::ensure!(
                output.tick.tick == entry.tick,
                "replay tick order differs at record {}",
                self.index
            );
        }
        if let Some(expected) = entry.state_hash {
            anyhow::ensure!(
                output.tick.state_hash == Some(expected),
                "replay state hash mismatch at tick {}: recorded {expected:#018x}, replayed {:?}",
                entry.tick,
                output.tick.state_hash
            );
        }
        for input in &entry.scenario_services {
            output
                .trigger_effects
                .extend(input.replay(&mut runtime.simulation, &runtime.resources.rules)?);
        }
        if !self.initial_effects.is_empty() {
            let mut initial_effects = self.take_initial_effects();
            initial_effects.append(&mut output.trigger_effects);
            output.trigger_effects = initial_effects;
        }
        if self.index + 1 == self.replay.ticks.len() {
            self.replay.validate_ending(&runtime.simulation)?;
        }
        self.index += 1;
        Ok(output)
    }

    pub fn verification(
        &self,
        runtime: &crate::sim::runtime::SimRuntime,
    ) -> Result<ReplayVerification> {
        anyhow::ensure!(
            self.is_finished() && self.failure.is_none(),
            "replay did not finish successfully"
        );
        let checked_hashes = self
            .replay
            .ticks
            .iter()
            .filter(|tick| tick.state_hash.is_some())
            .count();
        anyhow::ensure!(
            checked_hashes > 0 || self.replay.ending.is_some(),
            "replay contains no recorded state hashes"
        );
        self.replay.validate_ending(&runtime.simulation)?;
        let final_state_hash = runtime.simulation.state_hash();
        let terminal_score_snapshot = runtime.simulation.terminal_score_snapshot().cloned();
        Ok(ReplayVerification {
            ticks: self.index,
            checked_hashes,
            final_tick: runtime.simulation.session().tick(),
            final_state_hash,
            terminal_score_snapshot,
        })
    }
}

pub fn prepare_authored_replay_world(sim: &mut Simulation) {
    sim.prepare_authored_replay_world();
}

impl ReplayRunner {
    /// Diagnostic fixtures retain their preconstructed world, but consume
    /// commands through exactly the production per-frame playback cursor.
    pub fn run_runtime(
        runtime: &mut crate::sim::runtime::SimRuntime,
        replay: &ReplayLog,
        tick_ms: u32,
    ) -> Result<Vec<Option<u64>>> {
        let mut playback =
            ReplayPlayback::from_runtime(runtime, std::sync::Arc::new(replay.clone()), tick_ms)?;
        let mut hashes = Vec::with_capacity(replay.ticks.len());
        while playback.can_advance() {
            if let Some(output) =
                playback.advance(runtime, &mut crate::sim::world::FrameEffects::empty())?
            {
                hashes.push(output.tick.state_hash);
            }
        }
        Ok(hashes)
    }

    /// Fixture-only replay runner (F09): re-run diagnostic-log ticks with
    /// explicitly supplied resources. Production replay execution goes
    /// through `run_runtime`, whose resources are bound in the `SimRuntime`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn run_fixture(
        sim: &mut Simulation,
        replay: &ReplayLog,
        rules: Option<&RuleSet>,
        path_grid: Option<&PathGrid>,
        tick_ms: u32,
    ) -> Vec<Option<u64>> {
        Self::run_fixture_with_overlay_registry(sim, replay, rules, path_grid, None, tick_ms)
    }

    /// Fixture-only variant with the static overlay type registry used by the
    /// recorded map. Overlay-backed simulation authority (including miner
    /// resource queries) must see the same registry on record and replay.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn run_fixture_with_overlay_registry(
        sim: &mut Simulation,
        replay: &ReplayLog,
        rules: Option<&RuleSet>,
        path_grid: Option<&PathGrid>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        tick_ms: u32,
    ) -> Vec<Option<u64>> {
        Self::run_fixture_master_frame(
            sim,
            replay,
            rules,
            path_grid,
            overlay_registry,
            tick_ms,
            false,
        )
    }

    /// Fixture-only replay through the same master-frame admission gameplay
    /// uses; `poll_triggers` polls the simulation's installed triggers.
    /// Diagnostic logs own commands and hashes. Production replay execution
    /// is `run_runtime`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn run_fixture_master_frame(
        sim: &mut Simulation,
        replay: &ReplayLog,
        rules: Option<&RuleSet>,
        path_grid: Option<&PathGrid>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        tick_ms: u32,
        poll_triggers: bool,
    ) -> Vec<Option<u64>> {
        sim.set_debug_session_context(crate::sim::cheats::DebugSessionContext::Replay);
        // The diagnostic playback must be constructed from the recorded seed.
        assert_eq!(
            sim.session().pixel_conversion_bounds(),
            replay.header.pixel_conversion_bounds,
            "replay pixel conversion bounds differ from the initialized match"
        );
        // A sim seeded
        // differently than the header it replays is a guaranteed silent
        // divergence.
        debug_assert_eq!(
            sim.session().seed(),
            replay.header.seed,
            "replay playback sim must be constructed from header.seed"
        );
        // A replay recorded under different processed rules or resolved ART
        // timing desyncs silently. Surface it. `rules_hash == 0` is
        // the "not stamped" sentinel (test/headless paths), so skip those.
        if let Some(rules) = rules {
            let current = rules.simulation_config_hash();
            if replay.header.rules_hash != 0 && replay.header.rules_hash != current {
                log::warn!(
                    "replay rules_hash mismatch (header {:#018x} vs current \
                     {:#018x}) — recorded under a different rules set; \
                     playback will desync",
                    replay.header.rules_hash,
                    current
                );
            }
        }
        sim.install_fixture_path_grid_for_test(path_grid);
        // Playback returns every frame's hash, so a test world hashes each one;
        // a recording compared with it must ask for the same.
        sim.hash_state_every(std::num::NonZeroU64::MIN);
        let mut network = crate::sim::command_queue::FrameChecksumState::new();
        let mut hashes: Vec<Option<u64>> = Vec::with_capacity(replay.ticks.len());
        for input in &replay.initial_scenario_services {
            input
                .replay(sim, rules.unwrap_or(RuleSet::empty_for_test()))
                .expect("valid fixture service input");
        }
        for (index, entry) in replay.ticks.iter().enumerate() {
            let due_commands = sim.take_due_replay_commands(entry.commands.iter().cloned());
            let mut result = sim
                .advance_master_frame_tick_for_test(
                    &due_commands,
                    rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
                    overlay_registry,
                    tick_ms,
                    TickLane::Ordinary,
                    poll_triggers,
                    &mut crate::sim::world::FrameEffects::default()
                        .with_network_commands(&mut network),
                )
                .expect("fixture frame must complete");
            if sim.pending_network_failure().is_some() {
                assert_eq!(
                    index + 1,
                    replay.ticks.len(),
                    "diagnostic log continues after a fatal FRAMEINFO mismatch"
                );
                result = sim
                    .resume_after_network_failure_for_test(
                        rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
                        overlay_registry,
                        &mut crate::sim::world::FrameEffects::default()
                            .with_network_commands(&mut network),
                    )
                    .expect("recorded checksum modal tail must complete")
                    .tick;
            }
            // Replay has no app layer to consume presentation-only trigger effects.
            let _ = sim.drain_trigger_effects();
            hashes.push(result.state_hash);
            for input in &entry.scenario_services {
                input
                    .replay(sim, rules.unwrap_or(RuleSet::empty_for_test()))
                    .expect("valid fixture service input");
            }
        }
        hashes
    }
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests {
    use super::*;
    use crate::sim::command::{COMMAND_RECORD_LEN, CommandRecord};

    #[test]
    fn obsolete_diagnostic_replay_versions_are_rejected_before_startup_decode() {
        // Version 6 predates the per-building superweapon launch (0x35).
        let old_log = br#"{"header":{"version":6},"startup":{"version":6},"ticks":[]}"#;
        let error = ReplayLog::decode_json(old_log).unwrap_err().to_string();
        assert!(error.contains("incompatible diagnostic replay version 6; expected 7"));

        let old_startup = br#"{"header":{"version":7},"startup":{"version":5},"ticks":[]}"#;
        let error = ReplayLog::decode_json(old_startup).unwrap_err().to_string();
        assert!(error.contains("incompatible replay startup version 5; expected 6"));
    }

    use crate::sim::command::Command;

    #[test]
    fn native_frame_layout_and_unknown_command_bytes_round_trip() {
        let mut unknown = [0x7b; COMMAND_RECORD_LEN];
        unknown[0] = 0xfe;
        unknown[1] = 0xa4;
        unknown[2] = 3;
        unknown[3..7].copy_from_slice(&17_i32.to_le_bytes());
        let command = CommandRecord::decode_exact(&unknown).unwrap();

        let presentation = NativeReplayPresentation::new(
            [1, 2, 3, 4, 5, 6, 7, 8],
            vec![0x3400_0001, 0x3400_0002],
            [0x1122_3344, 0x5566_7788],
        );
        let frame = NativeReplayFrame::record(presentation, 17, true, [&command]);
        let replay = NativeReplay {
            header: NativeReplayHeader::new(9, "x.map"),
            frames: vec![frame],
        };

        let bytes = replay.encode().unwrap();
        assert_eq!(&bytes[0x1d0..0x1d8], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(&bytes[0x1d8..0x1dc], &2_i32.to_le_bytes());
        assert_eq!(&bytes[0x1dc..0x1e0], &0x6800_0003_u32.to_le_bytes());
        assert_eq!(&bytes[0x1e0..0x1e4], &0x3400_0001_u32.to_le_bytes());
        assert_eq!(&bytes[0x1e4..0x1e8], &0x3400_0002_u32.to_le_bytes());
        assert_eq!(&bytes[0x1e8..0x1ec], &0x1122_3344_u32.to_le_bytes());
        assert_eq!(&bytes[0x1ec..0x1f0], &0x5566_7788_u32.to_le_bytes());
        assert_eq!(&bytes[0x1f0..0x1f4], &1_i32.to_le_bytes());
        assert_eq!(&bytes[0x1f4..0x263], &unknown);
        assert_eq!(
            NativeReplay::decode_with_command_schedule(&bytes, |_, _| true).unwrap(),
            replay
        );
    }

    #[test]
    fn native_selection_checksum_wraps_and_playback_starts_from_header() {
        assert_eq!(selection_checksum(&[u32::MAX, 2]), 1);
        assert_eq!(pack_selection_identity(0, 123), u32::MAX);
        assert_eq!(pack_selection_identity(0x34, 0xff12_3456), 0x3412_3456);

        let mut live_cursor = [44, 55];
        let captured = NativeReplayPresentation::record([0; 8], vec![1], &mut live_cursor);
        assert_eq!(captured.cursor, [44, 55]);
        assert_eq!(live_cursor, [0, 0]);

        let replay = NativeReplay {
            header: NativeReplayHeader::new(0xdead_beef, "arena.map"),
            frames: vec![
                NativeReplayFrame::record(
                    NativeReplayPresentation::new([0; 8], vec![1], [0; 2]),
                    0,
                    true,
                    std::iter::empty::<&CommandRecord>(),
                ),
                NativeReplayFrame::record(
                    NativeReplayPresentation::new([0; 8], vec![2], [0; 2]),
                    1,
                    true,
                    std::iter::empty::<&CommandRecord>(),
                ),
            ],
        };
        let mut playback = replay
            .initialize_playback(|header| {
                Ok::<_, ()>((header.seed, header.scenario_name(), Vec::<u32>::new()))
            })
            .unwrap();
        assert_eq!(playback.state.0, 0xdead_beef);
        assert_eq!(playback.state.1, "arena.map");
        while let Some(presentation) = playback.begin_frame() {
            playback.state.2.push(presentation.selected_objects[0]);
            assert!(playback.finish_frame().unwrap().is_empty());
        }
        assert_eq!(playback.state.2, vec![1, 2]);
    }

    /// Play one recorded command built from the replay's real House id and
    /// return the playback error.
    fn play_unknown_id(
        command: impl FnOnce(crate::sim::intern::InternedId) -> CommandEnvelope,
    ) -> String {
        use crate::sim::runtime::SimRuntime;
        let mut sim = Simulation::with_seed(73);
        let human = sim.intern("Human");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                human, 0, None, true, 0, 10,
            ));
        let mut runtime = SimRuntime::from_simulation(sim);
        let mut replay = ReplayLog::new(ReplayHeader {
            version: REPLAY_VERSION,
            tick_hz: 15,
            seed: 73,
            map_name: runtime.simulation.session().map_name().to_owned(),
            rules_hash: 0,
            pixel_conversion_bounds: runtime.simulation.session().pixel_conversion_bounds(),
        });
        replay.record_tick(0, vec![command(human)], None);
        let mut playback =
            ReplayPlayback::from_runtime(&mut runtime, std::sync::Arc::new(replay), 33).unwrap();
        let error = playback
            .advance(&mut runtime, &mut crate::sim::world::FrameEffects::empty())
            .unwrap_err();
        assert_eq!(playback.failure(), Some(format!("{error:#}").as_str()));
        format!("{error:#}")
    }

    #[test]
    fn replay_refuses_a_command_from_an_unknown_house() {
        let error = play_unknown_id(|_| {
            let select = Command::Select {
                entity_ids: Vec::new(),
                additive: false,
            };
            CommandEnvelope::new(
                crate::sim::intern::InternedId::from_index(u32::MAX),
                0,
                select,
            )
        });
        assert_eq!(
            error,
            "replay command names an unknown house or type at tick 0"
        );
    }

    #[test]
    fn replay_refuses_a_command_naming_an_unknown_type() {
        let error = play_unknown_id(|human| {
            let queue = Command::QueueProduction {
                type_id: crate::sim::intern::InternedId::from_index(u32::MAX),
            };
            CommandEnvelope::new(human, 0, queue)
        });
        assert_eq!(
            error,
            "replay command names an unknown house or type at tick 0"
        );
    }

    #[test]
    fn diagnostic_log_json_roundtrip() {
        let mut log = ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: 1,
            tick_hz: 30,
            seed: 42,
            map_name: "test".to_string(),
            rules_hash: 123,
        });
        log.record_tick(
            1,
            vec![
                CommandEnvelope::new(
                    crate::sim::intern::test_intern("Americans"),
                    1,
                    Command::SetRally {
                        rx: 10,
                        ry: 11,
                        producer_ids: vec![1, 2],
                    },
                ),
                CommandEnvelope::synchronized(
                    CommandRecord::encode(
                        0xfe,
                        2,
                        7,
                        &[0xa5; crate::sim::command::COMMAND_RECORD_PAYLOAD_LEN],
                    )
                    .unwrap(),
                    1,
                ),
            ],
            Some(999),
        );
        // A tick that did not hash leaves its hash out.
        log.record_tick(2, Vec::new(), None);
        log.initial_scenario_services
            .push(RecordedServiceInput::Scenario(ScenarioServiceInput::Pause));
        log.ticks[0]
            .scenario_services
            .push(RecordedServiceInput::Scenario(ScenarioServiceInput::Resume));
        let mut bytes = Vec::new();
        log.write_json(&mut bytes).expect("write diagnostic log");
        let json = std::str::from_utf8(&bytes).expect("JSON is UTF-8");
        assert_eq!(json.matches("state_hash").count(), 1);
        let parsed: ReplayLog = serde_json::from_slice(&bytes).expect("deserialize");
        assert_eq!(parsed.header.tick_hz, 30);
        assert_eq!(parsed.ticks.len(), 2);
        assert_eq!(parsed.ticks[0].tick, 1);
        assert_eq!(parsed.ticks[0].state_hash, Some(999));
        assert_eq!(parsed.ticks[0].commands, log.ticks[0].commands);
        assert_eq!(
            parsed.initial_scenario_services,
            log.initial_scenario_services
        );
        assert_eq!(
            parsed.ticks[0].scenario_services,
            log.ticks[0].scenario_services
        );
        assert_eq!(parsed.ticks[1].state_hash, None);
    }

    #[test]
    fn gsi_01_04_exit_diagnostic_replay_roundtrips_without_native_version_bump() {
        let mut sim = Simulation::with_seed(7);
        let owner = sim.intern("Local");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        sim.session_mut_for_test().set_tick_for_test(3);
        let mut log = ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: 1,
            tick_hz: 15,
            seed: 7,
            map_name: "abort.map".to_string(),
            rules_hash: 9,
        });
        log.record_tick(
            4,
            vec![CommandEnvelope::new(owner, 4, Command::ExitMatch)],
            Some(11),
        );

        let json = serde_json::to_string(&log).unwrap();
        let decoded: ReplayLog = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded.header.version, 1);
        assert_eq!(decoded.ticks[0].commands[0].payload, Command::ExitMatch);
        assert_eq!(NATIVE_REPLAY_VERSION, 10);

        let hashes = ReplayRunner::run_fixture(&mut sim, &decoded, None, None, 33);
        assert_eq!(hashes.len(), 1);
        assert!(sim.quit_requested());
        assert_eq!(sim.take_executed_exit_owner(), Some(owner));
        assert_eq!(sim.take_executed_exit_owner(), None);
    }

    #[test]
    fn diagnostic_replay_reproduces_midmatch_game_speed_transition() {
        let make_sim = || {
            let mut sim = Simulation::with_seed(7);
            sim.hash_state_every(std::num::NonZeroU64::MIN);
            let owner = sim.intern("Local");
            sim.houses_mut_for_test()
                .register(crate::sim::house_state::HouseState::new(
                    owner, 0, None, true, 0, 10,
                ));
            (sim, owner)
        };
        let (mut recorded, owner) = make_sim();
        let command = CommandEnvelope::new(owner, 1, Command::SetGameSpeed { speed: 4 });
        let tick = recorded.advance_tick(std::slice::from_ref(&command), None, None, None, 67);
        assert_eq!(recorded.session().game_options().game_speed, 4);

        let mut log = ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: 1,
            tick_hz: 15,
            seed: 7,
            map_name: "speed.map".to_string(),
            rules_hash: 0,
        });
        log.record_tick(tick.tick, vec![command], tick.state_hash);
        let json = serde_json::to_string(&log).expect("serialize GameSpeed replay");
        let decoded: ReplayLog = serde_json::from_str(&json).expect("decode GameSpeed replay");

        let (mut replayed, _) = make_sim();
        let hashes = ReplayRunner::run_fixture(&mut replayed, &decoded, None, None, 67);
        assert_eq!(hashes, vec![tick.state_hash]);
        assert_eq!(replayed.session().game_options().game_speed, 4);
        assert_eq!(replayed.state_hash(), recorded.state_hash());
        assert_eq!(NATIVE_REPLAY_VERSION, 10);
    }

    #[test]
    fn diagnostic_replay_retains_a_future_admission_until_its_frame() {
        let mut sim = Simulation::with_seed(7);
        let owner = sim.intern("Local");
        let mut log = ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: 1,
            tick_hz: 15,
            seed: 7,
            map_name: "future-command.map".to_string(),
            rules_hash: 0,
        });
        log.record_tick(
            1,
            vec![CommandEnvelope::new(
                owner,
                9,
                Command::Stop { entity_id: 41 },
            )],
            Some(0),
        );
        log.record_tick(2, Vec::new(), Some(0));

        let hashes = ReplayRunner::run_fixture(&mut sim, &log, None, None, 33);

        assert_eq!(hashes.len(), 2);
        assert!(
            matches!(sim.pending_command_snapshot().as_slice(), [command] if command.execute_tick == 9),
            "the admission journal retains accepted future work"
        );
    }

    #[test]
    fn diagnostic_replay_reconciles_each_recorded_admission_once() {
        let mut sim = Simulation::with_seed(7);
        let owner = sim.intern("Local");
        let place = CommandEnvelope::new(
            owner,
            1,
            Command::PlaceProducedMobile {
                category: crate::sim::production::ProductionCategory::Infantry,
            },
        );
        let future = CommandEnvelope::new(owner, 9, place.payload.clone());
        let unrelated = CommandEnvelope::new(owner, 1, Command::Stop { entity_id: 41 });
        sim.queue_commands([
            place.clone(),
            unrelated.clone(),
            place.clone(),
            future.clone(),
        ]);

        let due = sim.take_due_replay_commands([place.clone(), future.clone()]);

        assert_eq!(due, [place.clone(), future]);
        assert_eq!(
            sim.pending_command_snapshot(),
            &[unrelated, place],
            "each recorded admission consumes one matching copy, including future work"
        );
    }
}
