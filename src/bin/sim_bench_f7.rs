//! Native F7 benchmark emitter (`vera20k.bench.v1`) for `sim-bench`.
//!
//! The emitter records only committed simulation frames in the measured window.
//! Per-frame timing is taken around `SimRuntime::advance_frame(TickLane::Ordinary)`
//! (including global/ordered/commit/publish), `phase_ns` comes from the native
//! `FrameProfile` phase stamps of the same frame, and CPU/RSS come from the
//! operating system for this process. `workload.activity` is computed from the
//! actual measured simulation state: live on-map mobile entities (foot category,
//! with a locomotor, alive and reachable), membership in the native Logic order,
//! real displacement or active locomotor motion, attack targets/fire events,
//! harvesting/unload latches, running native factories, live structures and live
//! projectiles. Dead, limbo, static and synthetic rows are never counted.
//!
//! `bench.py` enforces a closed frame/metadata schema. Window activity is a
//! **peak per-frame concurrency** summary (not a union of distinct ids):
//! `eligible` is the peak count of live on-map mobile units with a locomotor,
//! `logic_visited` the peak count of those actually in the native Logic order,
//! and `meaningful_active == active_units` the peak count that performed
//! actual native movement, attack/fire or harvest work in that frame. Thus
//! `meaningful_active <= logic_visited <= eligible`, with `eligible` and
//! `logic_visited` independent of the headline `active_units`. `moving`,
//! `attacking` and `mining` are peak per-frame simultaneously active mobile
//! unit counts; `producing` is the peak number of running native factories
//! (factory holders, not mobile units). Window-distinct action ids are kept
//! only as an explicit `activity_detail` diagnostic. Per-frame raw activity
//! samples, the native state hashes and SHA-256 bindings to the emitted profile
//! files are written to the separate `--bench-raw` and `--bench-state` sidecars.
//!
//! The driver (`tools/spatial_federation/f7_bench.py`) supplies build, hardware,
//! map, rules and command provenance in the `--bench-meta` JSON object. This
//! emitter cross-checks seed, seat count, warmup, command count and map-derived
//! fields that the engine itself owns, patches `mode`, `profile_id`, `activity`
//! and the command count, and writes fresh files only (never overwrites evidence).
//!
//! This is a benchmark instrumentation path only. Without the `--bench-*` flags
//! and `--spatial-mode` the classic `sim-bench` path is unchanged.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{Value, json};
use vera20k_core::map::entities::EntityCategory;
use vera20k_core::sim::frame_profile::{PHASE_COUNT, PHASE_KEYS};
use vera20k_core::sim::mission::MissionType;
use vera20k_core::sim::movement::motion_query;
use vera20k_core::sim::production::FactoryHolder;
use vera20k_core::sim::runtime::SimRuntime;
use vera20k_core::sim::world::spatial_compute::ComputeMode;
use vera20k_core::sim::world::{FrameEffects, SimFrameOutput, Simulation, TickLane};

/// The empty-byte SHA-256 used by the battle workload's empty command stream.
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
/// Bits kept in the dense per-id window flags.
const MOVED: u8 = 1;
const ATTACKED: u8 = 2;
const MINING: u8 = 4;
const ACTION_MASK: u8 = MOVED | ATTACKED | MINING;
/// Marks a live mobile entity that was in the native Logic order this frame.
/// Cleared at the end of every measured frame.
const VISITED_THIS_FRAME: u8 = 8;
/// Per-frame raw classifiers, cleared at the end of the frame.
const MEANINGFUL_THIS_FRAME: u8 = 16;
const ATTACK_THIS_FRAME: u8 = 32;

/// Schema-visible benchmark modes. The simulation itself only knows
/// `ordinary/serial/parallel`; the profile schema names the regional modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchMode {
    Ordinary,
    Serial,
    Parallel,
}

impl BenchMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "ordinary" | "classic" => Ok(Self::Ordinary),
            "serial" | "regional_serial" => Ok(Self::Serial),
            "parallel" | "regional_parallel" => Ok(Self::Parallel),
            other => Err(format!(
                "--spatial-mode needs ordinary, serial/regional_serial or parallel/regional_parallel, got {other:?}"
            )),
        }
    }

    pub fn schema_label(self) -> &'static str {
        match self {
            Self::Ordinary => "ordinary",
            Self::Serial => "regional_serial",
            Self::Parallel => "regional_parallel",
        }
    }

    pub fn compute_mode(self) -> ComputeMode {
        match self {
            Self::Ordinary => ComputeMode::Ordinary,
            Self::Serial => ComputeMode::Serial,
            Self::Parallel => ComputeMode::Parallel,
        }
    }
}

/// Flags accepted by `sim-bench` for the F7 emitter.
#[derive(Clone, Debug, Default)]
pub struct F7Options {
    pub spatial_mode: Option<BenchMode>,
    pub spatial_tile: u16,
    pub jsonl: Option<PathBuf>,
    pub csv: Option<PathBuf>,
    pub raw: Option<PathBuf>,
    pub state: Option<PathBuf>,
    pub meta: Option<PathBuf>,
    pub profile_id: Option<String>,
}

impl F7Options {
    pub fn default_tile() -> u16 {
        64
    }
}

/// Engine-owned facts supplied by the caller to check the driver's metadata.
#[derive(Clone, Copy, Debug)]
pub struct EngineFacts {
    pub seed: u32,
    pub seat_count: usize,
    pub warmup: u64,
    pub total_ticks: u64,
}

/// Configuration resolved from the command line and metadata file.
#[derive(Clone, Debug)]
pub struct EmitterConfig {
    pub options: F7Options,
    pub facts: EngineFacts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PosKey {
    rx: u16,
    ry: u16,
    sub_x: i32,
    sub_y: i32,
}

impl PosKey {
    fn of(entity: &vera20k_core::sim::game_entity::GameEntity) -> Self {
        Self {
            rx: entity.position.rx(),
            ry: entity.position.ry(),
            sub_x: entity.position.sub_x().to_bits(),
            sub_y: entity.position.sub_y().to_bits(),
        }
    }
}

/// Schema-visible peak per-frame window activity. `active_units ==
/// `meaningful_active` (peak meaningful units); `logic_visited` and `eligible`
/// are independent peaks with `meaningful_active <= logic_visited <= eligible`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct MeasuredActivity {
    active_units: u64,
    eligible: u64,
    logic_visited: u64,
    meaningful_active: u64,
    moving: u64,
    attacking: u64,
    mining: u64,
    producing: u64,
    structures: u64,
    projectiles: u64,
}

impl MeasuredActivity {
    fn to_json(self) -> Value {
        json!({
            "active_units": self.active_units,
            "eligible": self.eligible,
            "logic_visited": self.logic_visited,
            "meaningful_active": self.meaningful_active,
            "moving": self.moving,
            "attacking": self.attacking,
            "mining": self.mining,
            "producing": self.producing,
            "structures": self.structures,
            "projectiles": self.projectiles,
            "dead": 0,
            "limbo": 0,
            "dummy": 0,
            "static": 0,
            "synthetic": 0,
        })
    }

    fn validate(self) -> Result<(), String> {
        if self.active_units == 0 {
            return Err("measured window has no live, logic-visited mobile unit with meaningful activity".into());
        }
        if self.active_units != self.meaningful_active {
            return Err(format!(
                "measured activity invariant failed: active_units {} != meaningful_active {}",
                self.active_units, self.meaningful_active
            ));
        }
        if self.meaningful_active > self.logic_visited || self.logic_visited > self.eligible {
            return Err(format!(
                "measured activity invariant failed: meaningful {} logic_visited {} eligible {}",
                self.meaningful_active, self.logic_visited, self.eligible
            ));
        }
        for (name, value) in [
            ("moving", self.moving),
            ("attacking", self.attacking),
            ("mining", self.mining),
        ] {
            if value > self.active_units {
                return Err(format!(
                    "measured activity invariant failed: {name} {value} > active_units {}",
                    self.active_units
                ));
            }
        }
        if self.moving + self.attacking + self.mining + self.producing == 0 {
            return Err("measured activity has no moving/attacking/mining/producing action".into());
        }
        Ok(())
    }
}

#[derive(Default)]
struct ActivityDetail {
    frames: u64,
    max_live_mobile: u64,
    max_visited_mobile: u64,
    max_meaningful_now: u64,
    max_moving_now: u64,
    max_attack_target: u64,
    max_attacking_now: u64,
    max_mining_now: u64,
    max_producing_now: u64,
    max_structures: u64,
    max_projectiles: u64,
    max_sleeping: u64,
    max_live_entities: u64,
    window_distinct_action_ids: u64,
    total_live_mobile_samples: u64,
    total_visited_mobile_samples: u64,
    fired_events: u64,
    fired_attackers: HashSet<u64>,
    producing_holders: HashSet<FactoryHolder>,
    structure_ids: HashSet<u64>,
}

impl ActivityDetail {
    fn to_json(&self) -> Value {
        json!({
            "window_frames": self.frames,
            "max_live_mobile": self.max_live_mobile,
            "max_logical_mobile": self.max_visited_mobile,
            "max_meaningful_now": self.max_meaningful_now,
            "max_moving_now": self.max_moving_now,
            "max_attack_target_now": self.max_attack_target,
            "max_attacking_now": self.max_attacking_now,
            "max_mining_now": self.max_mining_now,
            "max_producing_now": self.max_producing_now,
            "max_structures_now": self.max_structures,
            "max_projectiles_now": self.max_projectiles,
            "max_sleeping_now": self.max_sleeping,
            "max_live_entities": self.max_live_entities,
            "window_distinct_action_ids": self.window_distinct_action_ids,
            "mean_live_mobile": if self.frames == 0 { 0.0 } else { self.total_live_mobile_samples as f64 / self.frames as f64 },
            "mean_logical_mobile": if self.frames == 0 { 0.0 } else { self.total_visited_mobile_samples as f64 / self.frames as f64 },
            "fired_events": self.fired_events,
            "fired_distinct_attackers": self.fired_attackers.len(),
            "producing_distinct_holders": self.producing_holders.len(),
            "distinct_structures": self.structure_ids.len(),
        })
    }
}

#[derive(Clone)]
struct ProfileFrame {
    frame: u64,
    wall_start_ns: u64,
    native_tick_wall_ns: u64,
    phase_ns: [u64; PHASE_COUNT],
    cpu_percent: f64,
    rss_bytes: u64,
    correctness_ok: bool,
}

struct RawFrame {
    tick: u64,
    correctness_ok: bool,
    wall_ns: u64,
    phase_sum_ns: u64,
    cpu_percent: f64,
    rss_bytes: u64,
    live_mobile: u64,
    eligible: u64,
    logic_visited: u64,
    active_units: u64,
    meaningful_active: u64,
    moving: u64,
    attacking: u64,
    mining: u64,
    producing: u64,
    structures: u64,
    projectiles: u64,
    fired_events: u64,
    sleeping: u64,
    live_entities: u64,
}

/// Running F7 emitter. One instance exists for one process / one mode.
pub struct F7Emitter {
    mode: BenchMode,
    tile_side: u16,
    warmup: u64,
    total_ticks: u64,
    profile_id: String,
    profile_id_override: Option<String>,
    meta: Option<Value>,
    jsonl: Option<PathBuf>,
    csv: Option<PathBuf>,
    raw: Option<PathBuf>,
    state: Option<PathBuf>,
    logical_cpus: u64,
    cpu_limit_percent: f64,
    anchor: Instant,
    next_tick_index: u64,
    prev_end_ns: u64,
    start_state_hash: Option<u64>,
    frames: Vec<ProfileFrame>,
    raw_frames: Vec<RawFrame>,
    prev_positions: Vec<(u64, PosKey)>,
    pos_scratch: Vec<(u64, PosKey)>,
    order_scratch: Vec<u64>,
    live_scratch: Vec<u64>,
    window_flags: Vec<u8>,
    active_ids: Vec<u64>,
    detail: ActivityDetail,
    commands_total: u64,
    cpu_clamped_frames: u64,
}

impl F7Emitter {
    pub fn new(config: EmitterConfig) -> Result<Self, String> {
        let options = config.options.clone();
        if (options.jsonl.is_some() || options.csv.is_some()) && options.meta.is_none() {
            return Err("--bench-jsonl/--bench-csv require --bench-meta <metadata.json>".into());
        }
        if options.meta.is_some()
            && options.jsonl.is_none()
            && options.csv.is_none()
            && options.raw.is_none()
            && options.state.is_none()
        {
            return Err("--bench-meta needs --bench-jsonl, --bench-csv, --bench-raw or --bench-state".into());
        }
        if config.facts.total_ticks <= config.facts.warmup {
            return Err(format!(
                "--ticks {} must be greater than the F7 warmup {}",
                config.facts.total_ticks, config.facts.warmup
            ));
        }
        let meta = match &options.meta {
            Some(path) => {
                let text = std::fs::read_to_string(path)
                    .map_err(|error| format!("reading --bench-meta {}: {error}", path.display()))?;
                let value: Value = serde_json::from_str(&text)
                    .map_err(|error| format!("--bench-meta {}: invalid JSON: {error}", path.display()))?;
                if !value.is_object() {
                    return Err("--bench-meta must contain a JSON object".into());
                }
                Some(value)
            }
            None => None,
        };
        let mode = options.spatial_mode.unwrap_or(BenchMode::Ordinary);
        let profile_id_override = options.profile_id.clone();
        let mut emitter = Self {
            mode,
            tile_side: options.spatial_tile,
            warmup: config.facts.warmup,
            total_ticks: config.facts.total_ticks,
            profile_id: String::new(),
            profile_id_override,
            meta,
            jsonl: options.jsonl,
            csv: options.csv,
            raw: options.raw,
            state: options.state,
            logical_cpus: 1,
            cpu_limit_percent: 100.0,
            anchor: Instant::now(),
            next_tick_index: 0,
            prev_end_ns: 0,
            start_state_hash: None,
            frames: Vec::new(),
            raw_frames: Vec::new(),
            prev_positions: Vec::new(),
            pos_scratch: Vec::new(),
            order_scratch: Vec::new(),
            live_scratch: Vec::new(),
            window_flags: Vec::new(),
            active_ids: Vec::new(),
            detail: ActivityDetail::default(),
            commands_total: 0,
            cpu_clamped_frames: 0,
        };
        emitter.prepare_metadata(&config)?;
        Ok(emitter)
    }

    fn prepare_metadata(&mut self, config: &EmitterConfig) -> Result<(), String> {
        let Some(meta) = self.meta.as_mut() else {
            return Ok(());
        };
        if meta.get("schema").and_then(Value::as_str) != Some("vera20k.bench.v1") {
            return Err("bench metadata schema must be \"vera20k.bench.v1\"".into());
        }
        if meta.get("seed").and_then(Value::as_u64) != Some(u64::from(config.facts.seed)) {
            return Err(format!(
                "bench metadata seed {:?} does not match --seed {}",
                meta.get("seed"),
                config.facts.seed
            ));
        }
        if meta.pointer("/workload/seat_count").and_then(Value::as_u64)
            != Some(config.facts.seat_count as u64)
        {
            return Err(format!(
                "bench metadata workload.seat_count {:?} does not match loaded seats {}",
                meta.pointer("/workload/seat_count"),
                config.facts.seat_count
            ));
        }
        if meta.pointer("/execution/warmup_committed_frames").and_then(Value::as_u64)
            != Some(config.facts.warmup)
        {
            return Err(format!(
                "bench metadata execution.warmup_committed_frames {:?} does not match F7 warmup {}",
                meta.pointer("/execution/warmup_committed_frames"),
                config.facts.warmup
            ));
        }
        let profile_id = self
            .profile_id_override
            .clone()
            .or_else(|| meta.get("profile_id").and_then(Value::as_str).map(str::to_owned))
            .filter(|id| !id.trim().is_empty())
            .ok_or("--bench-profile-id or metadata.profile_id must be a non-empty string")?;
        meta.as_object_mut()
            .expect("metadata object checked")
            .insert("profile_id".into(), json!(profile_id));
        meta.as_object_mut()
            .expect("metadata object checked")
            .insert("mode".into(), json!(self.mode.schema_label()));
        self.profile_id = profile_id;
        let logical = meta
            .pointer("/cpu_budget/logical_cpus")
            .and_then(Value::as_u64)
            .filter(|value| *value > 0)
            .unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map(|n| n.get() as u64)
                    .unwrap_or(1)
            });
        self.logical_cpus = logical;
        self.cpu_limit_percent = logical as f64 * 100.0;
        Ok(())
    }

    /// Enable the native per-phase frame profile for this measured run.
    pub fn configure_simulation(&self, simulation: &mut Simulation) {
        simulation.set_frame_profiling(true);
    }

    /// Advance one frame and capture the measured record when it is in the
    /// measured window. Returns the same multiplayer checksum as
    /// `advance_frame_for_tooling`.
    pub fn advance(
        &mut self,
        runtime: &mut SimRuntime,
        commands: &[vera20k_core::sim::command::CommandEnvelope],
        tick_ms: u32,
    ) -> Result<Option<u32>, String> {
        let frame_index = self.next_tick_index;
        self.next_tick_index += 1;
        self.commands_total += commands.len() as u64;
        let measured = frame_index >= self.warmup;
        if measured && frame_index == self.warmup {
            self.start_state_hash = Some(runtime.simulation.state_hash());
        }
        let profile_frames_before = runtime.simulation.frame_profile().frames();
        let cpu_before = if measured { process_cpu_ns() } else { None };
        let wall_start_measured = u64::try_from(self.anchor.elapsed().as_nanos())
            .map_err(|_| "monotonic clock exceeded u64 nanoseconds".to_string())?;
        let started = Instant::now();
        let mut effects = FrameEffects::empty();
        let output = runtime
            .advance_frame(commands, tick_ms, TickLane::Ordinary, &mut effects)
            .map_err(|error| format!("tick {frame_index}: {error}"))?;
        let wall = started.elapsed();
        let wall_ns = u64::try_from(wall.as_nanos())
            .unwrap_or(u64::MAX)
            .max(1);
        let expected_tick = frame_index + 1;
        if !output.tick.frame_committed || output.tick.tick != expected_tick {
            return Err(format!(
                "tick {frame_index}: frame was not committed exactly once (committed={}, tick={}, expected={expected_tick})",
                output.tick.frame_committed, output.tick.tick
            ));
        }
        let checksum = output
            .multiplayer_checksum
            .and_then(|sync| sync.checksum.ok())
            .map(|frame| frame.value);
        if !measured {
            return Ok(checksum);
        }
        let cpu_after = process_cpu_ns();
        let (Some(cpu_before), Some(cpu_after)) = (cpu_before, cpu_after) else {
            return Err("process CPU time is unavailable on this target; cannot emit F7 profile".into());
        };
        let cpu_raw = if wall_ns == 0 {
            0.0
        } else {
            (cpu_after.saturating_sub(cpu_before) as f64) * 100.0 / (wall_ns as f64)
        };
        let cpu_percent = if cpu_raw > self.cpu_limit_percent {
            self.cpu_clamped_frames += 1;
            self.cpu_limit_percent
        } else {
            cpu_raw
        };
        let cpu_percent = (cpu_percent * 1000.0).round() / 1000.0;
        let rss_bytes = process_rss_bytes()
            .filter(|bytes| *bytes > 0)
            .ok_or("process working set is unavailable; cannot emit F7 profile")?;
        let last = runtime
            .simulation
            .frame_profile()
            .last_frame()
            .ok_or_else(|| format!("tick {frame_index}: native frame profile is missing"))?;
        if runtime.simulation.frame_profile().frames() != profile_frames_before + 1 {
            return Err(format!(
                "tick {frame_index}: native frame profile did not advance exactly once"
            ));
        }
        let mut phase_ns = [0u64; PHASE_COUNT];
        let mut phase_sum: u128 = 0;
        for (slot, value) in phase_ns.iter_mut().enumerate() {
            let nanos = last.0.get(slot).as_nanos();
            *value = u64::try_from(nanos)
                .map_err(|_| format!("tick {frame_index}: phase {slot} exceeds u64 nanoseconds"))?;
            phase_sum += nanos;
        }
        if phase_sum > wall_ns as u128 {
            return Err(format!(
                "tick {frame_index}: native phase sum {phase_sum} ns exceeds measured tick wall {wall_ns} ns"
            ));
        }
        let prev_end_before = self.prev_end_ns;
        let wall_start_ns = wall_start_measured.max(prev_end_before);
        self.prev_end_ns = wall_start_ns.saturating_add(wall_ns);
        let correctness_ok = output.tick.frame_committed
            && output.tick.tick == expected_tick
            && runtime.simulation.frame_profile().frames() == profile_frames_before + 1
            && phase_sum <= wall_ns as u128
            && wall_ns > 0
            && rss_bytes > 0
            && cpu_percent.is_finite()
            && wall_start_measured >= prev_end_before;
        self.frames.push(ProfileFrame {
            frame: output.tick.tick,
            wall_start_ns,
            native_tick_wall_ns: wall_ns,
            phase_ns,
            cpu_percent,
            rss_bytes,
            correctness_ok,
        });
        self.observe_activity(&runtime.simulation, &output, correctness_ok)?;
        Ok(checksum)
    }

    fn observe_activity(
        &mut self,
        simulation: &Simulation,
        output: &SimFrameOutput,
        correctness_ok: bool,
    ) -> Result<(), String> {
        let next_id = simulation.next_stable_object_id();
        if next_id > 16_777_216 {
            return Err(format!(
                "stable object id {next_id} exceeds the F7 activity tracker's dense range"
            ));
        }
        let required = next_id as usize + 1;
        if self.window_flags.len() < required {
            self.window_flags.resize(required, 0);
        }

        let mut order = std::mem::take(&mut self.order_scratch);
        order.clear();
        order.extend_from_slice(simulation.logic_order());
        order.sort_unstable();

        let prev = std::mem::take(&mut self.prev_positions);
        let mut next_positions = std::mem::take(&mut self.pos_scratch);
        next_positions.clear();
        let mut prev_index = 0usize;

        let mut live_mobile = 0u64;
        let mut visited_mobile = 0u64;
        let mut meaningful_now = 0u64;
        let mut attacking_now = 0u64;
        let mut moving_now = 0u64;
        let mut mining_now = 0u64;
        let mut structures_now = 0u64;
        let mut live_entities = 0u64;
        let mut frame_live = std::mem::take(&mut self.live_scratch);
        frame_live.clear();

        for (id, entity, hot) in simulation.entities().iter_with_hot() {
            live_entities += 1;
            if entity.category() == EntityCategory::Structure
                && hot.status().reachable_in_cell_list(hot.is_alive())
            {
                structures_now += 1;
                self.detail.structure_ids.insert(id);
            }
            if !(entity.category().is_foot()
                && entity.locomotor.is_some()
                && hot.status().reachable_in_cell_list(hot.is_alive()))
            {
                continue;
            }
            live_mobile += 1;
            let pos = PosKey::of(entity);
            while prev_index < prev.len() && prev[prev_index].0 < id {
                prev_index += 1;
            }
            let position_changed = if prev_index < prev.len() && prev[prev_index].0 == id {
                prev[prev_index].1 != pos
            } else {
                false
            };
            if prev_index < prev.len() && prev[prev_index].0 == id {
                prev_index += 1;
            }
            next_positions.push((id, pos));
            let visited = order.binary_search(&id).is_ok();
            if !visited {
                continue;
            }
            visited_mobile += 1;
            let slot = id as usize;
            frame_live.push(id);
            let moving = position_changed || motion_query::is_moving(entity) == Some(true);
            let attack_target = hot.attack_target().target().is_some();
            let mining = simulation
                .miner(id)
                .is_some_and(|miner| miner.is_harvesting() || miner.unload_active())
                || hot.current_mission() == MissionType::Harvest;
            moving_now += u64::from(moving);
            mining_now += u64::from(mining);
            let action = (u8::from(moving) * MOVED)
                | (u8::from(attack_target) * ATTACKED)
                | (u8::from(mining) * MINING);
            let before = self.window_flags[slot];
            let mut frame_bits = VISITED_THIS_FRAME;
            if action != 0 {
                if before & ACTION_MASK == 0 {
                    self.active_ids.push(id);
                }
                frame_bits |= MEANINGFUL_THIS_FRAME;
                meaningful_now += 1;
            }
            if attack_target {
                frame_bits |= ATTACK_THIS_FRAME;
                attacking_now += 1;
            }
            self.window_flags[slot] = before | frame_bits | action;
        }

        // Fire events belong to this frame's authoritative output; they mark an
        // already live/Logic-visited mobile unit as attacking even if the shot
        // cleared its target during the same tick.
        let mut fired_events = 0u64;
        for event in &output.fire_events {
            fired_events += 1;
            self.detail.fired_attackers.insert(event.attacker_id);
            if let Some(slot) = usize::try_from(event.attacker_id).ok().filter(|slot| *slot < self.window_flags.len()) {
                let before = self.window_flags[slot];
                if before & VISITED_THIS_FRAME != 0 {
                    if before & ACTION_MASK == 0 {
                        self.active_ids.push(event.attacker_id);
                    }
                    if before & MEANINGFUL_THIS_FRAME == 0 {
                        meaningful_now += 1;
                    }
                    if before & ATTACK_THIS_FRAME == 0 {
                        attacking_now += 1;
                    }
                    self.window_flags[slot] = before
                        | ATTACKED
                        | MEANINGFUL_THIS_FRAME
                        | ATTACK_THIS_FRAME;
                }
            }
        }
        for id in &frame_live {
            if let Some(flags) = self.window_flags.get_mut(*id as usize) {
                *flags &= !(VISITED_THIS_FRAME | MEANINGFUL_THIS_FRAME | ATTACK_THIS_FRAME);
            }
        }

        let mut producing_now = 0u64;
        for (holder, factory) in simulation.production().factories().holders_insertion_ordered() {
            let view = factory.view();
            if view.is_running() && view.object.is_some() {
                producing_now += 1;
                self.detail.producing_holders.insert(holder);
            }
        }
        let projectiles_now = simulation.projectiles().len() as u64;
        let (sleeping_now, _) = simulation.idle_sleep_counts();
        let sleeping_now = sleeping_now as u64;

        let detail = &mut self.detail;
        detail.frames += 1;
        detail.total_live_mobile_samples += live_mobile;
        detail.total_visited_mobile_samples += visited_mobile;
        detail.max_live_mobile = detail.max_live_mobile.max(live_mobile);
        detail.max_visited_mobile = detail.max_visited_mobile.max(visited_mobile);
        detail.max_meaningful_now = detail.max_meaningful_now.max(meaningful_now);
        detail.max_moving_now = detail.max_moving_now.max(moving_now);
        detail.max_attack_target = detail.max_attack_target.max(attacking_now);
        detail.max_attacking_now = detail.max_attacking_now.max(attacking_now);
        detail.max_mining_now = detail.max_mining_now.max(mining_now);
        detail.max_producing_now = detail.max_producing_now.max(producing_now);
        detail.max_structures = detail.max_structures.max(structures_now);
        detail.max_projectiles = detail.max_projectiles.max(projectiles_now);
        detail.max_sleeping = detail.max_sleeping.max(sleeping_now);
        detail.max_live_entities = detail.max_live_entities.max(live_entities);
        detail.window_distinct_action_ids = self.active_ids.len() as u64;
        detail.fired_events += fired_events;

        let phase_sum: u64 = self
            .frames
            .last()
            .map_or(0, |frame| frame.phase_ns.iter().sum());
        let last_frame = self.frames.last().ok_or("missing profile frame")?;
        self.raw_frames.push(RawFrame {
            tick: output.tick.tick,
            correctness_ok,
            wall_ns: last_frame.native_tick_wall_ns,
            phase_sum_ns: phase_sum,
            cpu_percent: last_frame.cpu_percent,
            rss_bytes: last_frame.rss_bytes,
            live_mobile,
            eligible: live_mobile,
            logic_visited: visited_mobile,
            active_units: meaningful_now,
            meaningful_active: meaningful_now,
            moving: moving_now,
            attacking: attacking_now,
            mining: mining_now,
            producing: producing_now,
            structures: structures_now,
            projectiles: projectiles_now,
            fired_events,
            sleeping: sleeping_now,
            live_entities,
        });

        std::mem::swap(&mut self.prev_positions, &mut next_positions);
        self.pos_scratch = std::mem::take(&mut next_positions);
        self.order_scratch = std::mem::take(&mut order);
        self.live_scratch = std::mem::take(&mut frame_live);
        Ok(())
    }

    fn measured_activity(&self) -> MeasuredActivity {
        // Peak per-frame concurrency, never the window-distinct union.
        let active = self.detail.max_meaningful_now;
        MeasuredActivity {
            active_units: active,
            eligible: self.detail.max_live_mobile,
            logic_visited: self.detail.max_visited_mobile,
            meaningful_active: active,
            moving: self.detail.max_moving_now,
            attacking: self.detail.max_attacking_now,
            mining: self.detail.max_mining_now,
            producing: self.detail.max_producing_now,
            structures: self.detail.max_structures,
            projectiles: self.detail.max_projectiles,
        }
    }

    /// Finish the run: write strict-schema profiles and sidecars, or preserve a
    /// failed run's raw trace without emitting a valid-looking profile.
    pub fn finish(
        &mut self,
        simulation: &Simulation,
        run_error: Option<&str>,
    ) -> Result<(), String> {
        if let Some(error) = run_error {
            let _ = self.write_failure_raw(error);
            return Ok(());
        }
        if self.next_tick_index != self.total_ticks {
            return Err(format!(
                "F7 run ended at {} ticks, expected {}",
                self.next_tick_index, self.total_ticks
            ));
        }
        let expected_frames = (self.total_ticks - self.warmup) as usize;
        if self.frames.len() != expected_frames {
            return Err(format!(
                "F7 emitted {} measured frames, expected {expected_frames}",
                self.frames.len()
            ));
        }
        for (index, frame) in self.frames.iter().enumerate() {
            let expected = self.warmup + 1 + index as u64;
            if frame.frame != expected {
                return Err(format!(
                    "F7 measured frame sequence mismatch: got {}, expected {expected}",
                    frame.frame
                ));
            }
            if frame.native_tick_wall_ns == 0 || frame.rss_bytes == 0 {
                return Err(format!("F7 frame {} has invalid timing or RSS", frame.frame));
            }
            if !frame.correctness_ok {
                return Err(format!(
                    "F7 frame {} failed native correctness checks; refusing to emit profile",
                    frame.frame
                ));
            }
        }
        let activity = self.measured_activity();
        activity.validate()?;
        let final_hash = simulation.state_hash();
        let state_hash = format!("{final_hash:016x}");
        let start_hash = self.start_state_hash.map(|hash| format!("{hash:016x}"));

        if let Some(meta) = self.meta.as_mut() {
            let meta_commands = meta.pointer("/commands/count").and_then(Value::as_u64);
            if meta_commands != Some(self.commands_total) {
                return Err(format!(
                    "bench metadata commands.count {:?} does not match native command count {}",
                    meta_commands, self.commands_total
                ));
            }
            if self.commands_total == 0
                && meta.pointer("/commands/sha256").and_then(Value::as_str) != Some(EMPTY_SHA256)
            {
                return Err(
                    "bench metadata commands.sha256 must be the empty-stream SHA-256 for a zero-command battle"
                        .into(),
                );
            }
            let workload = meta
                .get_mut("workload")
                .and_then(Value::as_object_mut)
                .ok_or("bench metadata workload must be an object")?;
            workload.insert("activity".into(), activity.to_json());
        }

        let mut profile_sha256 = None;
        let mut csv_sha256 = None;
        if self.jsonl.is_some() || self.csv.is_some() {
            let meta = self
                .meta
                .as_ref()
                .ok_or("profile output requires --bench-meta")?;
            if let Some(path) = &self.jsonl {
                write_fresh(path, |writer| write_jsonl_profile(writer, meta, &self.frames))?;
                let bytes = std::fs::read(path)
                    .map_err(|error| format!("reading emitted profile {}: {error}", path.display()))?;
                profile_sha256 = Some(vera20k_core::util::sha256::sha256_hex(&bytes));
            }
            if let Some(path) = &self.csv {
                write_fresh(path, |writer| write_csv_profile(writer, meta, &self.frames))?;
                let bytes = std::fs::read(path)
                    .map_err(|error| format!("reading emitted CSV {}: {error}", path.display()))?;
                csv_sha256 = Some(vera20k_core::util::sha256::sha256_hex(&bytes));
            }
        }
        let correctness_ok = self.frames.iter().all(|frame| frame.correctness_ok);
        if let Some(path) = &self.raw {
            let summary = json!({
                "record": "summary",
                "mode": self.mode.schema_label(),
                "profile_id": self.profile_id,
                "committed_frames": self.frames.len(),
                "raw_frames": self.raw_frames.len(),
                "warmup_committed_frames": self.warmup,
                "ticks": self.next_tick_index,
                "start_state_hash": start_hash,
                "final_state_hash": state_hash,
                "correctness_ok": correctness_ok,
                "profile_sha256": profile_sha256.as_deref(),
                "csv_sha256": csv_sha256.as_deref(),
                "activity": activity.to_json(),
                "activity_detail": self.detail.to_json(),
                "window_distinct_action_ids": self.active_ids.len(),
                "cpu_clamped_frames": self.cpu_clamped_frames,
                "error": null,
            });
            write_fresh(path, |writer| {
                write_raw_header(writer, self.mode, &self.profile_id, self.tile_side, self.warmup)?;
                for raw in &self.raw_frames {
                    write_raw_frame(writer, raw)?;
                }
                writeln!(writer, "{}", serde_json::to_string(&summary).map_err(json_io)?)
            })?;
        }
        if let Some(path) = &self.state {
            let state = json!({
                "schema": "vera20k.bench.state.v1",
                "mode": self.mode.schema_label(),
                "profile_id": self.profile_id,
                "spatial_tile": self.tile_side,
                "warmup_committed_frames": self.warmup,
                "ticks": self.next_tick_index,
                "measured_frames": self.frames.len(),
                "start_state_hash": start_hash,
                "final_state_hash": state_hash,
                "correctness_ok": correctness_ok,
                "profile_sha256": profile_sha256.as_deref(),
                "csv_sha256": csv_sha256.as_deref(),
                "activity": activity.to_json(),
                "activity_detail": self.detail.to_json(),
                "window_distinct_action_ids": self.active_ids.len(),
                "cpu_clamped_frames": self.cpu_clamped_frames,
                "logical_cpus": self.logical_cpus,
                "error": null,
            });
            write_fresh(path, |writer| {
                writeln!(writer, "{}", serde_json::to_string_pretty(&state).map_err(json_io)?)
            })?;
        }
        let first = self.frames.first().map_or(0, |f| f.native_tick_wall_ns);
        let last = self.frames.last().map_or(0, |f| f.native_tick_wall_ns);
        println!(
            "f7_profile mode={} profile_id={} frames={} warmup={} active_units={} moving={} attacking={} mining={} producing={} structures={} projectiles={} start_hash={} final_hash={state_hash} first_tick_ns={first} last_tick_ns={last} cpu_clamped_frames={}",
            self.mode.schema_label(),
            self.profile_id,
            self.frames.len(),
            self.warmup,
            activity.active_units,
            activity.moving,
            activity.attacking,
            activity.mining,
            activity.producing,
            activity.structures,
            activity.projectiles,
            start_hash.as_deref().unwrap_or("-"),
            self.cpu_clamped_frames,
        );
        Ok(())
    }

    fn write_failure_raw(&self, error: &str) -> Result<(), String> {
        if let Some(path) = &self.raw {
            let summary = json!({
                "record": "summary",
                "mode": self.mode.schema_label(),
                "profile_id": self.profile_id,
                "committed_frames": self.frames.len(),
                "warmup_committed_frames": self.warmup,
                "ticks": self.next_tick_index,
                "activity_detail": self.detail.to_json(),
                "cpu_clamped_frames": self.cpu_clamped_frames,
                "error": error,
            });
            write_fresh(path, |writer| {
                write_raw_header(writer, self.mode, &self.profile_id, self.tile_side, self.warmup)?;
                for raw in &self.raw_frames {
                    write_raw_frame(writer, raw)?;
                }
                writeln!(writer, "{}", serde_json::to_string(&summary).map_err(json_io)?)
            })?;
        }
        if let Some(path) = &self.state {
            let state = json!({
                "schema": "vera20k.bench.state.v1",
                "mode": self.mode.schema_label(),
                "profile_id": self.profile_id,
                "warmup_committed_frames": self.warmup,
                "ticks": self.next_tick_index,
                "measured_frames": self.frames.len(),
                "activity_detail": self.detail.to_json(),
                "error": error,
            });
            write_fresh(path, |writer| {
                writeln!(writer, "{}", serde_json::to_string_pretty(&state).map_err(json_io)?)
            })?;
        }
        Ok(())
    }
}

fn json_io(error: serde_json::Error) -> std::io::Error {
    std::io::Error::other(error)
}

fn write_fresh(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<std::fs::File>) -> std::io::Result<()>,
) -> Result<(), String> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("creating fresh F7 output {}: {error}", path.display()))?;
    let mut writer = BufWriter::new(file);
    write(&mut writer).map_err(|error| format!("writing F7 output {}: {error}", path.display()))?;
    writer
        .flush()
        .map_err(|error| format!("flushing F7 output {}: {error}", path.display()))
}

fn write_raw_header(
    writer: &mut impl Write,
    mode: BenchMode,
    profile_id: &str,
    tile_side: u16,
    warmup: u64,
) -> std::io::Result<()> {
    let header = json!({
        "record": "run",
        "schema": "vera20k.bench.raw.v1",
        "mode": mode.schema_label(),
        "profile_id": profile_id,
        "spatial_tile": tile_side,
        "warmup_committed_frames": warmup,
        "wall_clock": "wall_start_ns is monotonic elapsed nanoseconds since emitter construction",
    });
    writeln!(writer, "{}", serde_json::to_string(&header).map_err(json_io)?)
}

fn write_raw_frame(writer: &mut impl Write, raw: &RawFrame) -> std::io::Result<()> {
    let line = json!({
        "record": "frame",
        "tick": raw.tick,
        "committed": true,
        "correctness_ok": raw.correctness_ok,
        "native_tick_wall_ns": raw.wall_ns,
        "phase_sum_ns": raw.phase_sum_ns,
        "cpu_percent": raw.cpu_percent,
        "rss_bytes": raw.rss_bytes,
        "live_mobile": raw.live_mobile,
        "eligible": raw.eligible,
        "logic_visited": raw.logic_visited,
        "active_units": raw.active_units,
        "meaningful_active": raw.meaningful_active,
        "moving": raw.moving,
        "attacking": raw.attacking,
        "mining": raw.mining,
        "producing": raw.producing,
        "structures": raw.structures,
        "projectiles": raw.projectiles,
        "fired_events": raw.fired_events,
        "sleeping": raw.sleeping,
        "live_entities": raw.live_entities,
    });
    writeln!(writer, "{}", serde_json::to_string(&line).map_err(json_io)?)
}

fn phase_object(phase_ns: &[u64; PHASE_COUNT]) -> Value {
    let mut map = serde_json::Map::with_capacity(PHASE_COUNT);
    for (key, value) in PHASE_KEYS.iter().zip(phase_ns.iter()) {
        map.insert((*key).to_owned(), json!(value));
    }
    Value::Object(map)
}

fn frame_object(frame: &ProfileFrame) -> Value {
    json!({
        "record": "frame",
        "frame": frame.frame,
        "committed": true,
        "wall_start_ns": frame.wall_start_ns,
        "native_tick_wall_ns": frame.native_tick_wall_ns,
        "phase_ns": phase_object(&frame.phase_ns),
        "cpu_percent": frame.cpu_percent,
        "rss_bytes": frame.rss_bytes,
        "correctness_ok": frame.correctness_ok,
        "error": null,
    })
}

fn write_jsonl_profile(
    writer: &mut impl Write,
    meta: &Value,
    frames: &[ProfileFrame],
) -> std::io::Result<()> {
    let run = json!({ "record": "run", "metadata": meta });
    writeln!(writer, "{}", serde_json::to_string(&run).map_err(json_io)?)?;
    for frame in frames {
        writeln!(writer, "{}", serde_json::to_string(&frame_object(frame)).map_err(json_io)?)?;
    }
    Ok(())
}

fn csv_escape(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') || field.contains('\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

fn write_csv_profile(
    writer: &mut impl Write,
    meta: &Value,
    frames: &[ProfileFrame],
) -> std::io::Result<()> {
    writeln!(
        writer,
        "record,metadata,frame,committed,wall_start_ns,native_tick_wall_ns,phase_ns,cpu_percent,rss_bytes,error,correctness_ok"
    )?;
    let meta_json = serde_json::to_string(meta).map_err(json_io)?;
    writeln!(writer, "run,{},,,,,,,,,", csv_escape(&meta_json))?;
    for frame in frames {
        let phase_json = serde_json::to_string(&phase_object(&frame.phase_ns)).map_err(json_io)?;
        let fields = [
            "frame".to_owned(),
            String::new(),
            frame.frame.to_string(),
            "true".to_owned(),
            frame.wall_start_ns.to_string(),
            frame.native_tick_wall_ns.to_string(),
            csv_escape(&phase_json),
            format!("{}", frame.cpu_percent),
            frame.rss_bytes.to_string(),
            String::new(),
            frame.correctness_ok.to_string(),
        ];
        writeln!(writer, "{}", fields.join(","))?;
    }
    Ok(())
}

// ---------------------------------------------------------------- process stats

#[cfg(windows)]
mod process_stats {
    //! Read-only Win32 queries; local ABI declarations avoid new Cargo features.
    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(
            process: isize,
            creation_time: *mut u64,
            exit_time: *mut u64,
            kernel_time: *mut u64,
            user_time: *mut u64,
        ) -> i32;
    }

    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: isize,
            counters: *mut ProcessMemoryCounters,
            size: u32,
        ) -> i32;
    }

    pub(super) fn cpu_ns() -> Option<u64> {
        // SAFETY: every pointer points at a live, correctly sized local; return values are checked.
        unsafe {
            let process = GetCurrentProcess();
            let mut creation = 0u64;
            let mut exit = 0u64;
            let mut kernel = 0u64;
            let mut user = 0u64;
            if GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) == 0 {
                return None;
            }
            Some(kernel.saturating_add(user).saturating_mul(100))
        }
    }

    pub(super) fn rss_bytes() -> Option<u64> {
        // SAFETY: the counters local is live and initialized with its size; return value is checked.
        unsafe {
            let process = GetCurrentProcess();
            let mut counters = ProcessMemoryCounters {
                cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
                page_fault_count: 0,
                peak_working_set_size: 0,
                working_set_size: 0,
                quota_peak_paged_pool_usage: 0,
                quota_paged_pool_usage: 0,
                quota_peak_non_paged_pool_usage: 0,
                quota_non_paged_pool_usage: 0,
                pagefile_usage: 0,
                peak_pagefile_usage: 0,
            };
            if GetProcessMemoryInfo(
                process,
                &mut counters,
                std::mem::size_of::<ProcessMemoryCounters>() as u32,
            ) == 0
            {
                return None;
            }
            Some(counters.working_set_size as u64)
        }
    }
}

#[cfg(target_os = "linux")]
mod process_stats {
    pub(super) fn cpu_ns() -> Option<u64> {
        let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
        // SAFETY: clock_gettime writes the provided timespec when it returns 0.
        let ok = unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, time.as_mut_ptr()) } == 0;
        if !ok {
            return None;
        }
        // SAFETY: clock_gettime succeeded, so the timespec is initialized.
        let time = unsafe { time.assume_init() };
        Some((time.tv_sec as u64).saturating_mul(1_000_000_000).saturating_add(time.tv_nsec as u64))
    }

    pub(super) fn rss_bytes() -> Option<u64> {
        let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
        let resident_pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
        // SAFETY: sysconf takes no pointers.
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let page_size = u64::try_from(page_size).ok().filter(|value| *value > 0)?;
        Some(resident_pages.saturating_mul(page_size))
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod process_stats {
    pub(super) fn cpu_ns() -> Option<u64> {
        None
    }
    pub(super) fn rss_bytes() -> Option<u64> {
        None
    }
}

fn process_cpu_ns() -> Option<u64> {
    process_stats::cpu_ns()
}

fn process_rss_bytes() -> Option<u64> {
    process_stats::rss_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_activity() -> MeasuredActivity {
        MeasuredActivity {
            active_units: 20_000,
            eligible: 20_000,
            logic_visited: 20_000,
            meaningful_active: 20_000,
            moving: 6_000,
            attacking: 5_000,
            mining: 100,
            producing: 12,
            structures: 600,
            projectiles: 1_500,
        }
    }

    #[test]
    fn mode_names_map_to_schema_and_compute_modes() {
        assert_eq!(BenchMode::parse("ordinary").unwrap().schema_label(), "ordinary");
        assert_eq!(BenchMode::parse("serial").unwrap().schema_label(), "regional_serial");
        assert_eq!(BenchMode::parse("regional_parallel").unwrap().schema_label(), "regional_parallel");
        assert_eq!(BenchMode::parse("parallel").unwrap().compute_mode(), ComputeMode::Parallel);
        assert!(BenchMode::parse("bogus").is_err());
    }

    #[test]
    fn phase_keys_are_unique_and_cover_the_native_slots() {
        assert_eq!(PHASE_KEYS.len(), PHASE_COUNT);
        let mut keys: Vec<_> = PHASE_KEYS.to_vec();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), PHASE_COUNT);
        assert!(PHASE_KEYS.iter().all(|key| !key.trim().is_empty()));
    }

    #[test]
    fn activity_validation_enforces_schema_invariants() {
        let valid = sample_activity();
        assert!(valid.validate().is_ok());
        let mut bad = valid;
        bad.meaningful_active -= 1;
        assert!(bad.validate().is_err());
        let mut bad = valid;
        bad.eligible = 19_999;
        assert!(bad.validate().is_err());
        let mut distinct = valid;
        distinct.eligible = 20_100;
        distinct.logic_visited = 20_050;
        assert!(distinct.validate().is_ok(), "eligible and logic_visited are independent per-frame peaks");
        let mut bad = valid;
        bad.logic_visited = 20_001;
        assert!(bad.validate().is_err(), "logic_visited cannot exceed eligible");
        let mut producing_structs = valid;
        producing_structs.producing = 25_000;
        assert!(producing_structs.validate().is_ok(), "producing counts factory holders, not mobile units");
        let mut bad = valid;
        bad.moving = 0;
        bad.attacking = 0;
        bad.mining = 0;
        bad.producing = 0;
        assert!(bad.validate().is_err());
        let bad = MeasuredActivity::default();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn jsonl_and_csv_profiles_match_the_closed_schema() {
        let mut meta = json!({
            "schema": "vera20k.bench.v1",
            "profile_id": "unit",
            "mode": "ordinary",
            "build": {
                "revision": "c7d5fe380d434579f9d87673b5fc0f3634c3fb17",
                "lock_sha256": "a".repeat(64),
                "binary_sha256": "b".repeat(64),
                "release_flags": ["profile=release"],
                "toolchain": {"rustc": "rustc test", "cargo": "cargo test", "target": "test", "profile": "release"}
            },
            "hardware": {"cpu_model": "unit", "physical_cores": 1, "logical_cpus": 2, "memory_bytes": 1024, "os": "unit"},
            "map": {"name": "unit.map", "sha256": "c".repeat(64), "width": 4, "height": 4},
            "seed": 1,
            "rules": {"sha256": "d".repeat(64)},
            "commands": {"sha256": EMPTY_SHA256, "count": 0},
            "rng_policy": "separated_turn_stream",
            "ai_difficulty": "hard",
            "cpu_budget": {"logical_cpus": 2, "max_threads": 2, "affinity": "all", "cache_policy": "warm"},
            "execution": {"worker_threads": 2, "pacing": "unpaced", "target_tps": 45, "warmup_committed_frames": 300, "snapshot": "disabled", "network": "disabled", "trace": "minimal"},
            "workload": {"name": "unit", "seat_count": 2, "activity": sample_activity().to_json()}
        });
        meta["workload"]["activity"] = sample_activity().to_json();
        let frames = vec![ProfileFrame {
            frame: 301,
            wall_start_ns: 1_000,
            native_tick_wall_ns: 1_000_000,
            phase_ns: [1; PHASE_COUNT],
            cpu_percent: 150.5,
            rss_bytes: 4096,
            correctness_ok: true,
        }];
        let mut jsonl = Vec::new();
        write_jsonl_profile(&mut jsonl, &meta, &frames).unwrap();
        let text = String::from_utf8(jsonl).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let run: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(run["record"], "run");
        assert_eq!(run["metadata"]["mode"], "ordinary");
        let frame: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(frame["record"], "frame");
        assert_eq!(frame["correctness_ok"], true);
        assert_eq!(frame["phase_ns"].as_object().unwrap().len(), PHASE_COUNT);

        let mut csv = Vec::new();
        write_csv_profile(&mut csv, &meta, &frames).unwrap();
        let text = String::from_utf8(csv).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "record,metadata,frame,committed,wall_start_ns,native_tick_wall_ns,phase_ns,cpu_percent,rss_bytes,error,correctness_ok");
        assert!(lines[1].starts_with("run,\"{"));
        assert!(lines[2].starts_with("frame,,"));
        assert!(lines[2].ends_with(",true"));
        let bad_frames = vec![ProfileFrame {
            correctness_ok: false,
            ..frames[0].clone()
        }];
        let mut bad_jsonl = Vec::new();
        write_jsonl_profile(&mut bad_jsonl, &meta, &bad_frames).unwrap();
        let bad_text = String::from_utf8(bad_jsonl).unwrap();
        let bad_frame: Value = serde_json::from_str(bad_text.lines().nth(1).unwrap()).unwrap();
        assert_eq!(bad_frame["correctness_ok"], false);
    }
}
