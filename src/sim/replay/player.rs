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

use super::recording::{RecordingPlayback, RecordingRun};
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
    /// What the bots did in the module phase, before this frame's hash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bot_inputs: Vec<crate::sim::ext_state::recorded::RecordedBotInput>,
    /// What the computer players decided, in the order they decided it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub computer_inputs: Vec<crate::sim::computer_inputs::RecordedComputerInput>,
    /// The state hash after this tick, on the ticks that hashed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_hash: Option<u64>,
    /// Ordered inputs after this frame's hash and before the next frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenario_services: Vec<RecordedServiceInput>,
}

/// Informational provenance of a recording. This is never a playback
/// requirement and does not affect simulation hashes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayMetadata {
    pub game_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vera20k_commit: Option<String>,
}

impl ReplayMetadata {
    pub fn current() -> Self {
        Self {
            game_version: crate::util::version::GAME_VERSION.to_owned(),
            vera20k_commit: option_env!("VERA20K_COMMIT")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        }
    }
}

/// Rich Rust-only command/hash log used by tests and diagnostics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayLog {
    /// Reader-owned data. Neither an untrusted JSON field nor part of the
    /// identity of the command stream.
    #[serde(skip)]
    pub(super) archive: Option<std::sync::Arc<dyn ReplayArchive>>,
    pub header: ReplayHeader,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<ReplayMetadata>,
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
    /// None when the match was left inside a frame, such as the wait after a
    /// victory. That frame is not part of the recording.
    state_hash: Option<u64>,
    terminal_score_snapshot: Option<crate::sim::score::TerminalScoreSnapshot>,
}

/// A normal authored start. The command format is versioned independently.
const REPLAY_STARTUP_VERSION: u32 = 6;
/// Older clients must refuse a checkpoint instead of starting at tick zero.
const CHECKPOINT_VERSION: u32 = 7;
/// The recording carries what its bots and computer players did, so playing
/// it back runs neither. Pre-release builds wrote an incomplete version 8.
const ACTION_VERSION: u32 = 9;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReplayCheckpoint {
    layout: u32,
    tick: u64,
    hash: u64,
    sha256: String,
    data: String,
    /// What a world whose controllers play from the recording needs besides
    /// its save data; a checkpoint with live controllers has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extras: Option<String>,
}

impl ReplayCheckpoint {
    /// The start of a recording that carries its controllers' actions.
    fn with_actions(boundary: crate::sim::snapshot_restore::ReplayBoundary) -> Result<Self> {
        let pack = |bytes: &[u8]| -> Result<String> {
            Ok(crate::util::base64::base64_encode(
                &crate::util::gzip::pack(bytes)?,
            ))
        };
        Ok(Self {
            layout: crate::sim::snapshot::snapshot_layout(),
            tick: boundary.tick,
            hash: boundary.hash,
            sha256: crate::util::sha256::sha256_hex(&boundary.world),
            data: pack(&boundary.world)?,
            extras: Some(pack(&boundary.extras)?),
        })
    }

    /// The world and extras of [`Self::with_actions`].
    fn decode_with_actions(&self) -> Result<(Vec<u8>, Vec<u8>)> {
        let unpack = |text: &str| -> Result<Vec<u8>> {
            let packed = crate::util::base64::base64_decode(text).map_err(anyhow::Error::msg)?;
            Ok(crate::util::gzip::unpack(
                &packed,
                Simulation::MAX_CHECKPOINT_BYTES,
            )?)
        };
        let world = unpack(&self.data)?;
        anyhow::ensure!(
            crate::util::sha256::sha256_hex(&world) == self.sha256,
            "the recorded start is damaged"
        );
        let extras = self
            .extras
            .as_deref()
            .context("the recorded start is incomplete")?;
        Ok((world, unpack(extras)?))
    }

    fn valid_size(len: usize) -> bool {
        len != 0 && len <= Simulation::MAX_CHECKPOINT_BYTES.div_ceil(3) * 4
    }

    fn decode(&self) -> Result<Vec<u8>> {
        let bytes = crate::util::base64::base64_decode(&self.data).map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            crate::util::sha256::sha256_hex(&bytes) == self.sha256
                && crate::util::base64::base64_encode(&bytes) == self.data,
            "invalid checkpoint payload"
        );
        Ok(bytes)
    }
}

#[cfg(all(test, tests_sim_snapshot))]
#[test]
fn checkpoint_rejects_invalid_size_encoding_and_digest() {
    assert!(!ReplayCheckpoint::valid_size(0));
    assert!(!ReplayCheckpoint::valid_size(
        Simulation::MAX_CHECKPOINT_BYTES.div_ceil(3) * 4 + 1
    ));
    let mut checkpoint = ReplayCheckpoint {
        layout: 0,
        tick: 0,
        hash: 0,
        sha256: crate::util::sha256::sha256_hex(b"a"),
        data: "YQ==".to_owned(),
        extras: None,
    };
    assert_eq!(checkpoint.decode().unwrap(), b"a");
    for bad in ["Yg==", "YQ==!", "YQ== ", "!!!"] {
        checkpoint.data = bad.to_owned();
        assert!(checkpoint.decode().is_err());
    }
}

#[path = "blueprint.rs"]
mod blueprint;
#[path = "seek.rs"]
mod seek;
pub use blueprint::{MatchStartBlueprint, ReplayLaunch, ReplayLaunchInput};
pub use seek::{ReplayCacheStats, ReplaySeekProgress};

/// Accepted inputs needed in addition to the authored setup and frame-zero world.
#[derive(Debug, Default)]
pub struct ReplayStartOptions {
    pub every_frame_network: bool,
    pub quick_coop_starts: bool,
    pub personal_rules: crate::rules::personal_rules::PersonalRules,
    pub phobos_setting: Option<crate::util::phobos_launch::PhobosSetting>,
    pub campaign_carry_over: Option<crate::sim::campaign_carry_over::CampaignCarryOver>,
    pub continuation_locals: Option<crate::sim::trigger_runtime::RetainedLocalVariables>,
}

/// The deterministic launch and frame-zero simulation session carry the
/// admitted rule policy and control grants. Transport and its endpoints,
/// service sessions and credentials stay in the live network owners.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayStartup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoint: Option<ReplayCheckpoint>,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_inis: Option<crate::rules::room_inis::RecordedRoomRules>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    phobos_setting: Option<crate::util::phobos_launch::PhobosSetting>,
    #[serde(default)]
    native_id_prefix: Option<u32>,
    /// Opening unit IDs depend on when each house received its support units.
    #[serde(default)]
    per_house_starting_armies: bool,
    /// Map marks influence both the initial hash and later random draws.
    #[serde(default)]
    direct_map_smudges: bool,
    /// Older recorded routes assumed crate cells blocked computer infantry.
    #[serde(default)]
    commander_crate_entry: bool,
    /// Older starts and saved games retain the animation types they recorded.
    #[serde(default)]
    damaged_weather_effects: bool,
    /// Raw computer slots that used either VERA commander at frame zero.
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
    /// How often the match had been saved and loaded before this recording.
    #[serde(default, skip_serializing_if = "is_zero")]
    saved_loads: u32,
    /// The random seed the loaded world went on with. A load does not bring
    /// back the one its match began with, which the world is rebuilt from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    loaded_seed: Option<u64>,
}

/// Far more loads than a match sees, so that a damaged file cannot stall.
const MAX_SAVED_LOADS: u32 = 1000;

fn is_zero(count: &u32) -> bool {
    *count == 0
}

impl ReplayStartup {
    /// How often the recorded match had been loaded from a save, each of
    /// which its playback repeats on the rules (`rules_after_loads`).
    pub fn saved_loads(&self) -> u32 {
        self.saved_loads
    }

    fn recorded_bots(&self) -> bool {
        self.version == ACTION_VERSION && !self.blueprint.recorded_seats().is_empty()
    }

    /// Identity of the map after loading the client mode and option code.
    pub fn parsed_map_hash(&self) -> u64 {
        self.map_hash
    }

    pub fn map_sha256(&self) -> &str {
        &self.map_sha256
    }

    pub fn phobos_setting(&self) -> Option<crate::util::phobos_launch::PhobosSetting> {
        self.phobos_setting
    }

    pub fn blueprint(&self) -> &MatchStartBlueprint {
        &self.blueprint
    }

    pub fn controller_names(&self) -> Vec<(String, String)> {
        self.blueprint.controller_names(&self.vera_commander_slots)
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

    pub fn legacy_weather_control(&self) -> bool {
        !self.damaged_weather_effects
    }

    pub fn smudge_placement(&self) -> crate::sim::smudge_grid::MapSmudgePlacement {
        use crate::sim::smudge_grid::MapSmudgePlacement;
        if self.direct_map_smudges {
            MapSmudgePlacement::Authored
        } else {
            MapSmudgePlacement::LegacyReplay
        }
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

    /// The launch under the map's recorded name. The caller chooses the file
    /// that supplies the map's bytes, whatever its own name is.
    pub fn launch_descriptor(
        &self,
    ) -> Result<crate::sim::scenario_bootstrap::MatchLaunchDescriptor> {
        let map_file = self.map_name();
        let launch = if self.recorded_bots() {
            self.blueprint
                .launch_for_playback(map_file, &self.vera_commander_slots, true)?
        } else {
            self.blueprint
                .launch_descriptor(map_file, &self.vera_commander_slots)?
        };
        Ok(if self.per_house_starting_armies {
            launch
        } else {
            launch.with_legacy_base_order_for_replay()
        })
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
        let phobos_setting = options.phobos_setting;
        let blueprint = MatchStartBlueprint::capture(launch, sim.session(), options)?;
        Ok(Self {
            version: if sim.records_actions() {
                ACTION_VERSION
            } else {
                REPLAY_STARTUP_VERSION
            },
            checkpoint: None,
            per_house_starting_armies: true,
            direct_map_smudges: true,
            commander_crate_entry: true,
            damaged_weather_effects: true,
            room_inis: None,
            phobos_setting,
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
            initial_hash: sim.recording_hash(),
            every_frame_network,
            saved_loads: 0,
            loaded_seed: None,
        })
    }

    /// What a save keeps of its match's start, so that the match can still be
    /// recorded when it goes on. `None` for a match whose replay needs its
    /// bots, which a save does not carry on.
    pub fn for_save(&self) -> Option<Vec<u8>> {
        if self.version != ACTION_VERSION {
            return None;
        }
        let mut start = Self {
            checkpoint: None,
            loaded_seed: None,
            ..self.clone()
        };
        // A saved world already owns its live locals. Only standalone replay
        // construction needs the values from before the map was read.
        start.blueprint.continuation_locals = None;
        serde_json::to_vec(&start)
            .inspect_err(|error| log::warn!("The save holds no replay start: {error}"))
            .ok()
    }

    /// The start of the recording of a match loaded from a save: the match as
    /// it began, from [`Self::for_save`], and `sim`, the world just loaded.
    pub fn resume(saved: &[u8], sim: &mut Simulation, every_frame_network: bool) -> Result<Self> {
        let mut start: Self = serde_json::from_slice(saved).context("the save's replay start")?;
        check_replay_version(start.version, ACTION_VERSION, "saved replay start")?;
        anyhow::ensure!(
            sim.replay_presentation_enabled(),
            "the loaded match does not run as a normal match"
        );
        sim.resume_action_recording()?;
        start.commander_crate_entry = true;
        start.checkpoint = Some(ReplayCheckpoint::with_actions(sim.recording_boundary()?)?);
        start.every_frame_network = every_frame_network;
        start.saved_loads += 1;
        start.loaded_seed = Some(sim.session().seed());
        Ok(start)
    }

    pub fn validate_header(&self, header: &ReplayHeader) -> Result<()> {
        check_replay_version(header.version, REPLAY_VERSION, "diagnostic replay")?;
        if let Some(checkpoint) = &self.checkpoint {
            anyhow::ensure!(
                checkpoint.layout == crate::sim::snapshot::snapshot_layout(),
                "this replay continues a saved game of another version of the game, \
                 which this version cannot open"
            );
            let live = self.version != ACTION_VERSION;
            if live {
                check_replay_version(self.version, CHECKPOINT_VERSION, "checkpoint startup")?;
            }
            anyhow::ensure!(
                self.session().is_offline_skirmish()
                    && self.authored_campaign().is_none()
                    && self.room_inis.is_none()
                    && (self.every_frame_network || !live)
                    && checkpoint.extras.is_none() == live
                    && ReplayCheckpoint::valid_size(checkpoint.data.len())
                    && crate::map::source::valid_source_sha256(&checkpoint.sha256),
                "invalid or unsupported skirmish checkpoint"
            );
        } else if self.version == ACTION_VERSION {
            anyhow::ensure!(
                self.session().is_battle() && self.authored_campaign().is_none(),
                "only a battle records its controllers' actions"
            );
        } else {
            check_replay_version(self.version, REPLAY_STARTUP_VERSION, "replay startup")?;
        }
        self.native_id_prefix()?;
        anyhow::ensure!(
            self.saved_loads <= MAX_SAVED_LOADS
                && (self.saved_loads == 0) == self.loaded_seed.is_none()
                && (self.saved_loads == 0)
                    == !(self.checkpoint.is_some() && self.version == ACTION_VERSION),
            "invalid count of saved games in the replay"
        );
        anyhow::ensure!(
            self.tick_ms != 0
                && self.tick_ms <= 1000
                && header.tick_hz != 0
                && 1000 / header.tick_hz == self.tick_ms,
            "replay tick duration/header disagree"
        );
        anyhow::ensure!(
            header.seed == self.loaded_seed.unwrap_or(self.session().seed())
                && header.seed <= u64::from(u32::MAX),
            "replay seed/header disagree"
        );
        anyhow::ensure!(
            header.map_name == self.map_name(),
            "replay map/header disagree"
        );
        crate::map::source::validate_network_map_name(&header.map_name)?;
        self.blueprint.validate()?;
        anyhow::ensure!(
            self.blueprint.continuation_locals.is_none()
                || self.recorded_game_mode() == crate::sim::scenario_session::ScenarioGameMode::Lan,
            "only a LAN continuation can restore local variables"
        );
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
        let startup = self.valid_startup()?;
        let ending = self
            .ending
            .as_ref()
            .context("diagnostic replay has no completed endpoint")?;
        let seats = startup.blueprint.recorded_seats();
        anyhow::ensure!(
            self.ticks.iter().all(|entry| {
                entry.bot_inputs.is_empty() && entry.computer_inputs.is_empty()
                    || startup.version == ACTION_VERSION
                        && entry
                            .bot_inputs
                            .iter()
                            .all(|input| seats.iter().any(|seat| seat.raw_slot_index == input.seat))
            }),
            "the recording carries actions its startup does not declare"
        );
        if let Some(checkpoint) = &startup.checkpoint
            && startup.version == CHECKPOINT_VERSION
        {
            for (i, entry) in self.ticks.iter().enumerate() {
                // Final scoring runs before the native frame counter advances.
                // Only that last transaction may repeat the previous tick.
                let scores = i + 1 == self.ticks.len() && ending.terminal_score_snapshot.is_some();
                let offset = i as u64 + u64::from(!scores);
                anyhow::ensure!(
                    checkpoint.tick.checked_add(offset) == Some(entry.tick)
                        && entry.state_hash.is_some(),
                    "invalid checkpoint tick or missing hash"
                );
            }
        }
        Ok(startup)
    }

    /// The startup of a recording that may still be running.
    pub(super) fn valid_startup(&self) -> Result<&ReplayStartup> {
        let startup = self
            .startup
            .as_deref()
            .context("diagnostic log has no standalone startup; record a fresh authored match")?;
        startup.validate_header(&self.header)?;
        Ok(startup)
    }

    /// Whether playback runs without the bots and computer players.
    pub fn carries_actions(&self) -> bool {
        self.startup
            .as_deref()
            .is_some_and(|startup| startup.version == ACTION_VERSION)
    }

    /// A battle recorded before its controllers' actions were, which playing
    /// it once with those controllers can add.
    pub fn convertible_startup(&self) -> Result<&ReplayStartup> {
        let startup = self.standalone_startup()?;
        anyhow::ensure!(
            startup.version == REPLAY_STARTUP_VERSION
                && startup.session().is_battle()
                && startup.authored_campaign().is_none(),
            "only a whole skirmish or network match can be converted, not a campaign \
             mission or a recording that starts at a checkpoint"
        );
        Ok(startup)
    }

    /// Play this recording with its original controllers, check every hash it
    /// has, and return it with their actions added. `runtime` is the freshly
    /// loaded match. The caller plays the result on another fresh match before
    /// it replaces anything.
    pub fn with_actions(
        &self,
        runtime: &mut crate::sim::runtime::SimRuntime,
        source: &crate::map::source::LoadedMapSource,
        map_hash: u64,
    ) -> Result<Self> {
        self.convertible_startup()?;
        let mut original =
            ReplayPlayback::prepare(runtime, std::sync::Arc::new(self.clone()), source, map_hash)?;
        runtime.simulation.begin_action_capture()?;
        let mut copy = self.clone();
        let startup = copy.startup.as_mut().context("no startup")?;
        startup.version = ACTION_VERSION;
        startup.initial_hash = runtime.simulation.action_world_hash();
        for entry in &mut copy.ticks {
            let mut output = original
                .advance(runtime, &mut crate::sim::world::FrameEffects::empty())?
                .context("the recording ended early")?;
            let actions = output.take_actions();
            if let Some(error) = actions.error {
                anyhow::bail!("tick {}: {error}", entry.tick);
            }
            entry.bot_inputs = actions.bots;
            entry.computer_inputs = actions.computers;
            // A service after the frame has already changed this world, so
            // only a frame without one can be hashed here.
            entry.state_hash = (entry.scenario_services.is_empty()
                && (entry.state_hash.is_some()
                    || entry.tick.is_multiple_of(super::PLAY_HASH_INTERVAL.get())))
            .then(|| runtime.simulation.action_world_hash());
        }
        original.verification(runtime)?;
        copy.ending.as_mut().context("missing endpoint")?.state_hash =
            Some(runtime.simulation.action_world_hash());
        copy.standalone_startup()?;
        Ok(copy)
    }

    /// Start a new standalone segment at a committed offline frame.
    pub fn checkpoint(&self, sim: &mut Simulation) -> Result<Self> {
        let mut startup = self.standalone_startup()?.clone();
        self.validate_ending(sim)?;
        anyhow::ensure!(
            !sim.has_suspended_frame(),
            "cannot checkpoint a suspended frame"
        );
        anyhow::ensure!(
            sim.terminal_score_snapshot().is_none(),
            "cannot start a continuation after final scoring"
        );
        let bytes = sim.skirmish_checkpoint()?;
        startup.version = CHECKPOINT_VERSION;
        startup.checkpoint = Some(ReplayCheckpoint {
            layout: crate::sim::snapshot::snapshot_layout(),
            tick: sim.session().tick(),
            hash: sim.state_hash(),
            sha256: crate::util::sha256::sha256_hex(&bytes),
            data: crate::util::base64::base64_encode(&bytes),
            extras: None,
        });
        startup.validate_header(&self.header)?;
        let mut log = Self::new(self.header.clone());
        log.metadata = self.metadata.clone();
        log.startup = Some(Box::new(startup));
        log.finish(sim);
        Ok(log)
    }

    pub fn is_checkpoint(&self) -> bool {
        self.startup
            .as_deref()
            .is_some_and(|startup| startup.checkpoint.is_some())
    }

    pub fn new(header: ReplayHeader) -> Self {
        Self {
            archive: None,
            header,
            metadata: None,
            startup: None,
            ticks: Vec::new(),
            initial_scenario_services: Vec::new(),
            ending: None,
        }
    }

    pub fn finish(&mut self, sim: &Simulation) {
        let whole = !sim.has_suspended_frame();
        self.ending = self.startup.is_some().then(|| ReplayEnding {
            state_hash: whole.then(|| sim.recording_hash()),
            terminal_score_snapshot: sim.terminal_score_snapshot().filter(|_| whole).cloned(),
        });
    }

    fn validate_ending(&self, sim: &Simulation) -> Result<()> {
        if let Some(ending) = &self.ending
            && let Some(recorded) = ending.state_hash
        {
            let state_hash = sim.state_hash();
            anyhow::ensure!(
                state_hash == recorded,
                "replay final state hash mismatch: recorded {recorded:#018x}, replayed {state_hash:#018x}",
            );
            anyhow::ensure!(
                sim.terminal_score_snapshot() == ending.terminal_score_snapshot.as_ref(),
                "replay terminal score snapshot differs"
            );
        }
        Ok(())
    }

    /// Append one completed simulation transaction. Returns true at final
    /// scoring, where the host must stop without advancing the clock again.
    pub fn record_completed_frame(
        &mut self,
        frame: &mut crate::sim::world::SimFrameOutput,
    ) -> Result<bool> {
        let finished = frame.tick.terminal_score_finalized;
        anyhow::ensure!(
            (frame.tick.frame_committed || finished)
                && frame.tick.state_hash.is_some()
                && frame.network_failure.is_none()
                && !frame.network_waiting
                && !frame.outcome_waiting
                && !frame.trigger_movie_waiting,
            "incomplete replay frame at tick {}",
            frame.tick.tick
        );
        self.record_frame(frame);
        Ok(finished)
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
            bot_inputs: Vec::new(),
            computer_inputs: Vec::new(),
            state_hash,
            scenario_services: Vec::new(),
        });
    }

    /// Record one completed frame of a running match.
    pub fn record_frame(&mut self, output: &mut crate::sim::world::SimFrameOutput) {
        self.record_tick(
            output.tick.tick,
            output.take_admitted_commands(),
            output.tick.state_hash,
        );
        let actions = output.take_actions();
        if let Some(error) = actions.error {
            // Keep the commands and hashes for a diagnosis. Without its
            // startup the log no longer offers itself for playback.
            if self.startup.take().is_some() {
                log::error!(
                    "This match cannot be replayed from tick {}: {error}",
                    output.tick.tick
                );
            }
        } else if let Some(entry) = self.ticks.last_mut() {
            entry.bot_inputs = actions.bots;
            entry.computer_inputs = actions.computers;
        }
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
            if !matches!(startup.version, CHECKPOINT_VERSION | ACTION_VERSION) {
                check_replay_version(startup.version, REPLAY_STARTUP_VERSION, "replay startup")?;
            }
        }
        let replay: Self = serde_json::from_slice(bytes)
            .context("Failed to parse deterministic diagnostic JSON")?;
        if replay.startup.as_ref().is_some_and(|s| {
            matches!(s.version, CHECKPOINT_VERSION | ACTION_VERSION) || s.checkpoint.is_some()
        }) {
            replay.standalone_startup()?;
        }
        Ok(replay)
    }
}

/// Headless runner for the Rust-only deterministic diagnostic log.
pub struct ReplayRunner;

#[derive(Debug, PartialEq, Eq, Serialize)]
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
#[derive(Clone)]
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

/// Immutable authored origin and validated bytes. Each run owns a new world.
pub struct SkirmishCheckpoint {
    origin: crate::sim::runtime::SimRuntime,
    log: ReplayLog,
    bytes: Vec<u8>,
    tick: u64,
    hash: u64,
}

impl SkirmishCheckpoint {
    pub fn bind(
        mut origin: crate::sim::runtime::SimRuntime,
        log: ReplayLog,
        source: &crate::map::source::LoadedMapSource,
        map_hash: u64,
    ) -> Result<Self> {
        anyhow::ensure!(
            log.is_checkpoint() && log.ticks.is_empty() && log.initial_scenario_services.is_empty(),
            "expected a standalone skirmish checkpoint"
        );
        prepare_authored_replay_world(&mut origin.simulation);
        ReplayPlayback::prepare_origin(&mut origin, &log, source, map_hash)?;
        let checkpoint = log
            .standalone_startup()?
            .checkpoint
            .as_ref()
            .context("missing checkpoint")?;
        Ok(Self {
            origin,
            bytes: checkpoint.decode()?,
            tick: checkpoint.tick,
            hash: checkpoint.hash,
            log,
        })
    }

    /// Each run owns its mutable simulation. Its immutable match resources
    /// remain shared with this handle and any other restored runs.
    pub fn restore(&self) -> Result<crate::sim::runtime::SimRuntime> {
        let runtime = self
            .origin
            .restore_skirmish_checkpoint(&self.bytes, self.tick, self.hash)?;
        self.log.validate_ending(&runtime.simulation)?;
        Ok(runtime)
    }

    pub fn begin_recording(&self) -> ReplayLog {
        let mut segment = self.log.clone();
        segment.metadata = Some(ReplayMetadata::current());
        segment
    }
}

#[cfg(all(test, tests_sim_snapshot))]
#[test]
fn checkpoint_recording_identifies_the_build_recording_the_new_segment() {
    let mut checkpoint = SkirmishCheckpoint {
        origin: crate::sim::runtime::SimRuntime::from_simulation(Simulation::new()),
        log: ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: REPLAY_VERSION,
            tick_hz: 45,
            seed: 7,
            map_name: "Test.map".to_owned(),
            rules_hash: 17,
        }),
        bytes: Vec::new(),
        tick: 0,
        hash: 0,
    };
    for original in [
        None,
        Some(ReplayMetadata {
            game_version: "previous-build".to_owned(),
            vera20k_commit: None,
        }),
    ] {
        checkpoint.log.metadata = original.clone();
        let recording = checkpoint.begin_recording();
        assert_eq!(recording.metadata, Some(ReplayMetadata::current()));
        assert_eq!(checkpoint.log.metadata, original);
        assert_eq!(recording.header.rules_hash, checkpoint.log.header.rules_hash);
    }
}

/// One playback cursor shared by headless verification and the normal client.
/// Recorded admissions enter the sole SimRuntime transaction; rendering uses
/// that transaction's output, without another Logic or command queue.
pub struct ReplayPlayback {
    // Only a rendered viewer or an explicit seek verification builds a cache.
    seek: Option<Box<seek::ViewerCache>>,
    pub(super) replay: std::sync::Arc<ReplayLog>,
    /// A CnCNet client's recording plays instead of `replay`, which then has
    /// only a header.
    recording: Option<RecordingPlayback>,
    index: usize,
    tick_ms: u32,
    pub(super) network: ReplayNetworkBoundary,
    initial_effects: Vec<crate::sim::trigger_runtime::TriggerEffect>,
    failure: Option<String>,
}

/// The player has no filesystem dependency. A container lends the viewer its
/// map and, through a reader of their own, its minute boundaries.
pub(super) trait ReplayArchive: Send + Sync + std::fmt::Debug {
    fn map_file(&self) -> &str;
    fn open_minutes(&self) -> Result<Box<dyn ReplayMinutes>>;
}

pub(super) trait ReplayMinutes: Send + Sync {
    /// The minutes this build can restore, ascending from 1.
    fn stored(&self) -> Vec<usize>;
    fn restore(
        &mut self,
        current: &crate::sim::runtime::SimRuntime,
        record: usize,
        entry: &ReplayTick,
    ) -> Result<(
        crate::sim::runtime::SimRuntime,
        crate::sim::command_queue::FrameChecksumState,
    )>;
}

impl ReplayLog {
    pub fn embedded_map(&self) -> Option<&str> {
        self.archive.as_ref().map(|data| data.map_file())
    }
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
        let startup = Self::prepare_origin(runtime, &replay, source, map_hash)?;
        if let Some(checkpoint) = &startup.checkpoint {
            if let Some(seed) = startup.loaded_seed {
                runtime.simulation.resume_loaded_seed(seed);
            }
            *runtime = if startup.version == ACTION_VERSION {
                let (world, extras) = checkpoint.decode_with_actions()?;
                runtime.restore_replay_payload(&world, &extras, checkpoint.tick, checkpoint.hash)?
            } else {
                runtime.restore_skirmish_checkpoint(
                    &checkpoint.decode()?,
                    checkpoint.tick,
                    checkpoint.hash,
                )?
            };
        }
        let tick_ms = startup.tick_ms;
        Self::from_runtime(runtime, replay, tick_ms)
    }

    fn prepare_origin<'a>(
        runtime: &mut crate::sim::runtime::SimRuntime,
        replay: &'a ReplayLog,
        source: &crate::map::source::LoadedMapSource,
        map_hash: u64,
    ) -> Result<&'a ReplayStartup> {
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
        if startup.version == ACTION_VERSION {
            anyhow::ensure!(
                sim.ext_modules().status().is_empty(),
                "live extension in computer replay"
            );
            sim.play_computer_inputs_with_crate_entry(startup.commander_crate_entry)?;
        }
        if startup.checkpoint.is_some() {
            anyhow::ensure!(
                sim.state_hash() == startup.initial_hash,
                "authored checkpoint origin differs"
            );
        }
        Ok(startup)
    }

    pub(super) fn from_runtime(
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
                runtime.simulation.ext_modules().recorded_bots().playing()
                    == startup.recorded_bots()
                    && runtime.simulation.playing_computer_inputs()
                        == (startup.version == ACTION_VERSION),
                "replay controller mode differs from the authored startup"
            );
            let expected = startup
                .checkpoint
                .as_ref()
                .map_or(startup.initial_hash, |c| c.hash);
            anyhow::ensure!(
                tick_ms == startup.tick_ms && runtime.simulation.state_hash() == expected,
                "reconstructed replay startup hash differs: recorded {:#018x}, reconstructed {:#018x}",
                expected,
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
            recording: None,
            index: 0,
            seek: None,
            tick_ms,
            initial_effects,
            failure: None,
            network: ReplayNetworkBoundary {
                checksum: crate::sim::command_queue::FrameChecksumState::new(),
                every_frame_network,
            },
        })
    }

    /// Play `recording` instead of a journal; `header` describes its match.
    pub fn with_recording(
        header: ReplayHeader,
        recording: RecordingPlayback,
        tick_ms: u32,
    ) -> Self {
        Self {
            seek: None,
            replay: std::sync::Arc::new(ReplayLog::new(header)),
            recording: Some(recording),
            index: 0,
            tick_ms,
            network: ReplayNetworkBoundary {
                checksum: crate::sim::command_queue::FrameChecksumState::new(),
                every_frame_network: false,
            },
            initial_effects: Vec::new(),
            failure: None,
        }
    }

    /// What a CnCNet client's recording did so far; `None` for a VERA replay.
    pub fn recording_run(&self) -> Option<&RecordingRun> {
        self.recording.as_ref().map(RecordingPlayback::run)
    }

    pub fn is_finished(&self) -> bool {
        self.index == self.duration_frames()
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
            .and_then(|ending| ending.state_hash)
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
        } else if !self.is_finished() {
            if let Some(cache) = &mut self.seek {
                cache.remember(runtime, self.index, &self.network, self.recording.as_ref());
            }
        }
        result.map(Some)
    }

    fn advance_inner(
        &mut self,
        runtime: &mut crate::sim::runtime::SimRuntime,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Result<crate::sim::world::SimFrameOutput> {
        if let Some(recording) = &mut self.recording {
            let output = recording
                .advance(
                    runtime,
                    &mut effects.reborrow().with_network_commands(&mut self.network),
                )?
                .context("the recording has no more frames")?;
            self.index += 1;
            if self.index == recording.frames() {
                log::info!(
                    "The CnCNet recording ended: {}",
                    serde_json::to_string(recording.run())?
                );
            }
            return Ok(output);
        }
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
        runtime
            .simulation
            .queue_computer_inputs(&entry.computer_inputs)
            .with_context(|| format!("computer inputs at tick {}", entry.tick))?;
        let bots = runtime.simulation.ext_modules_mut().recorded_bots_mut();
        if bots.playing() {
            bots.queue(&entry.bot_inputs)?;
        } else {
            anyhow::ensure!(entry.bot_inputs.is_empty(), "unexpected bot inputs");
        }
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
        runtime
            .simulation
            .check_computer_inputs()
            .with_context(|| format!("computer inputs at tick {}", entry.tick))?;
        let bots = runtime.simulation.ext_modules().recorded_bots();
        if bots.playing() {
            bots.check()
                .with_context(|| format!("bot inputs at tick {}", entry.tick))?;
        }
        if self.replay.is_checkpoint() && !output.tick.frame_committed {
            anyhow::ensure!(
                output.tick.terminal_score_finalized && self.index + 1 == self.replay.ticks.len(),
                "checkpoint replay stopped before final scoring"
            );
        }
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
    pub fn run_fixture_with_overlay_registry(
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
