// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Headless AI match records and model-readable digests.
//!
//! One match directory contains:
//! - `meta.json`: inputs, roster, sampling rate and final hash/status.
//! - `samples.jsonl`: one structured snapshot per sampling interval (economy,
//!   power, population, roster, factories, teams, base plan).
//! - `events.jsonl`: AI decision reason codes from [`ai_observation`], plus
//!   derived transition markers (`source: "derived"`).
//! - `summary.json`: final per-house numbers and outcome for batch comparison.
//! - `digest.json` / `digest.md`: a compact, downsampled package meant to be
//!   sent to an LLM for analysis; the full files stay beside it for drill-down.
//!
//! Recording is observation only: it reads live state after a frame and the
//! reason hooks write to a thread-local observer, never into `Simulation`, so
//! opening a report does not change RNG streams, timers, saves or state hashes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufWriter, Seek, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::rules::ruleset::RuleSet;
use crate::sim::ai_observation::{self, AiReasonEvent};
use crate::sim::base_plan::unpack_base_plan_cell;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::production::PRODUCTION_STEPS;
use crate::sim::world::Simulation;
use vera20k_map::map::entities::EntityCategory;

/// Version of the report schema written by this module.
pub const AI_REPORT_SCHEMA_VERSION: u32 = 1;

/// Metadata for one recorded computer house.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HouseMeta {
    /// Simulation house owner name (`sim.resolve(owner)`), unique in a match.
    pub name: String,
    /// Computer seat number counted from 1 in `Computer<n>` order, when known.
    pub seat: Option<u32>,
    /// `HouseState::name()` resolved through the interner.
    pub house_name: String,
    /// Human-readable AI label (`computer, VERA AI`, `computer, Original AI`, ...).
    pub ai_kind: String,
    pub is_human: bool,
    pub passive: bool,
    pub difficulty: String,
    pub side_index: i32,
}

impl HouseMeta {
    /// Read one house's metadata from a live simulation.
    pub fn from_sim(
        sim: &Simulation,
        owner: InternedId,
        seat: Option<u32>,
        ai_kind: String,
    ) -> Option<Self> {
        let house = sim.houses().get(&owner)?;
        Some(Self {
            name: sim.resolve(owner).to_owned(),
            seat,
            house_name: sim.resolve(house.name()).to_owned(),
            ai_kind,
            is_human: house.is_human(),
            passive: house.multiplay_passive(),
            difficulty: difficulty_label(house.difficulty()).to_owned(),
            side_index: house.side_index(),
        })
    }
}

fn difficulty_label(difficulty: HouseDifficulty) -> &'static str {
    match difficulty {
        HouseDifficulty::Hard => "hard",
        HouseDifficulty::Normal => "normal",
        HouseDifficulty::Easy => "easy",
    }
}

/// Match metadata written to `meta.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchMeta {
    pub schema_version: u32,
    pub map: String,
    pub seed: u32,
    pub scenario: String,
    pub tick_ms: u32,
    pub ticks_requested: u64,
    pub ticks_completed: u64,
    pub final_tick: u64,
    pub final_binary_frame: u32,
    pub final_state_hash: Option<String>,
    pub sample_every_ticks: u64,
    pub error: Option<String>,
    /// Inputs that shaped the match (difficulty, teams, AI overrides, watchers,
    /// handicap, fix-original-bugs, bot seats), as plain JSON for consumers.
    pub options: serde_json::Value,
    pub houses: Vec<HouseMeta>,
}

impl MatchMeta {
    pub fn new(
        map: String,
        seed: u32,
        scenario: String,
        tick_ms: u32,
        ticks_requested: u64,
        sample_every_ticks: u64,
        houses: Vec<HouseMeta>,
        options: serde_json::Value,
    ) -> Self {
        Self {
            schema_version: AI_REPORT_SCHEMA_VERSION,
            map,
            seed,
            scenario,
            tick_ms,
            ticks_requested,
            ticks_completed: 0,
            final_tick: 0,
            final_binary_frame: 0,
            final_state_hash: None,
            sample_every_ticks,
            error: None,
            options,
            houses,
        }
    }
}

/// One house category population.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryCountSample {
    pub unit: u32,
    pub infantry: u32,
    pub aircraft: u32,
    pub structure: u32,
}

/// One object type count, largest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeCountSample {
    pub type_name: String,
    pub category: String,
    pub count: u32,
}

/// One factory's current production line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionSample {
    pub category: String,
    pub active_type: Option<String>,
    pub progress: u16,
    pub on_hold: bool,
    pub suspended: bool,
    pub queue: Vec<String>,
    pub ready_to_place: Vec<String>,
}

/// One AI team/squad.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SquadSample {
    pub id: u64,
    pub team_type: Option<String>,
    pub task_force: Option<String>,
    pub members: u32,
    pub composition: Vec<TypeCountSample>,
    pub script_step: i32,
    pub formed: bool,
    pub under_strength: bool,
    pub suspended: bool,
}

/// One planned base position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasePlanSample {
    pub x: i16,
    pub y: i16,
    pub building: Option<String>,
    pub filled: bool,
    pub has_site: bool,
}

/// One computer house in a snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HouseSample {
    pub name: String,
    pub seat: Option<u32>,
    pub ai_kind: String,
    pub is_human: bool,
    pub passive: bool,
    pub defeated: bool,
    pub credits: i32,
    pub spent: i32,
    pub score: i32,
    pub power_output: i32,
    pub power_drain: i32,
    pub low_power: bool,
    pub built: u32,
    pub units_lost: u32,
    pub buildings_lost: u32,
    pub counts: CategoryCountSample,
    pub roster: Vec<TypeCountSample>,
    pub production: Vec<ProductionSample>,
    pub squads: Vec<SquadSample>,
    pub base_plan: Vec<BasePlanSample>,
}

/// One sampling tick of the match.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchSample {
    pub tick: u64,
    pub time_s: f64,
    pub entities_total: u32,
    pub houses: Vec<HouseSample>,
}

/// One event in `events.jsonl` (AI hook or derived transition).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportEvent {
    pub tick: u64,
    pub house: String,
    pub seat: Option<u32>,
    pub domain: String,
    pub code: String,
    pub subject: Option<String>,
    pub a: i64,
    pub b: i64,
    pub c: i64,
    /// `ai_hook` for direct decision sites, `derived` for recorder observations.
    pub source: String,
    pub transition: bool,
}

/// Compact per-house curve point kept for the digest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurvePoint {
    pub tick: u64,
    pub credits: i32,
    pub structures: u32,
    pub units: u32,
    pub infantry: u32,
    pub aircraft: u32,
    pub squads: u32,
    pub under_strength: u32,
    pub active_production: u32,
    pub low_power: bool,
    pub defeated: bool,
}

/// First occurrence of one reason code.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReasonOccurrence {
    pub tick: u64,
    pub house: String,
    pub seat: Option<u32>,
    pub subject: Option<String>,
    pub a: i64,
    pub b: i64,
    pub c: i64,
}

/// Final per-house summary for batch comparison.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HouseSummary {
    pub name: String,
    pub seat: Option<u32>,
    pub ai_kind: String,
    pub is_human: bool,
    pub passive: bool,
    pub defeated: bool,
    pub defeat_tick: Option<u64>,
    pub final_sample: Option<HouseSample>,
    pub peak_units: u32,
    pub peak_infantry: u32,
    pub peak_aircraft: u32,
    pub peak_structures: u32,
    pub peak_squads: u32,
    pub max_under_strength: u32,
    pub peak_credits: i32,
    pub min_credits: i32,
    pub avg_credits: f64,
    pub sample_count: u32,
    pub reason_events: BTreeMap<String, u32>,
}

/// Machine-readable match outcome and summary (`summary.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchSummary {
    pub schema_version: u32,
    pub map: String,
    pub seed: u32,
    pub scenario: String,
    pub tick_ms: u32,
    pub ticks_requested: u64,
    pub ticks_completed: u64,
    pub final_tick: u64,
    pub duration_s: f64,
    pub final_state_hash: Option<String>,
    pub completed: bool,
    pub error: Option<String>,
    pub decided: bool,
    pub winners: Vec<String>,
    pub winner_seats: Vec<u32>,
    pub houses: Vec<HouseSummary>,
    pub reason_events: BTreeMap<String, u32>,
    pub reason_events_dropped: u64,
}

/// Compact JSON digest sent to an LLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchDigest {
    pub schema_version: u32,
    pub meta: DigestMeta,
    pub outcome: DigestOutcome,
    pub houses: Vec<DigestHouse>,
    pub reason_codes: Vec<DigestReasonCode>,
    pub notable_events: Vec<ReportEvent>,
    pub files: DigestFiles,
    pub code_legend: BTreeMap<String, String>,
    pub reading_guide: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DigestMeta {
    pub map: String,
    pub seed: u32,
    pub scenario: String,
    pub tick_ms: u32,
    pub ticks_requested: u64,
    pub sample_every_ticks: u64,
    pub options: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DigestOutcome {
    pub decided: bool,
    pub winners: Vec<String>,
    pub winner_seats: Vec<u32>,
    pub duration_s: f64,
    pub ticks_completed: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DigestHouse {
    pub name: String,
    pub seat: Option<u32>,
    pub ai_kind: String,
    pub defeated: bool,
    pub defeat_tick: Option<u64>,
    pub final_stats: Option<DigestFinalStats>,
    pub peaks: DigestPeaks,
    pub reason_events: BTreeMap<String, u32>,
    pub timeline: Vec<CurvePoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DigestFinalStats {
    pub credits: i32,
    pub spent: i32,
    pub score: i32,
    pub low_power: bool,
    pub power_output: i32,
    pub power_drain: i32,
    pub built: u32,
    pub units_lost: u32,
    pub buildings_lost: u32,
    pub counts: CategoryCountSample,
    pub roster: Vec<TypeCountSample>,
    pub production: Vec<ProductionSample>,
    pub squads: Vec<SquadSample>,
    pub base_plan: Vec<BasePlanSample>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DigestPeaks {
    pub units: u32,
    pub infantry: u32,
    pub aircraft: u32,
    pub structures: u32,
    pub squads: u32,
    pub max_under_strength: u32,
    pub peak_credits: i32,
    pub min_credits: i32,
    pub avg_credits: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DigestReasonCode {
    pub code: String,
    pub count: u32,
    pub first: ReasonOccurrence,
    pub per_house: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DigestFiles {
    pub meta: String,
    pub samples: String,
    pub events: String,
    pub summary: String,
    pub digest_json: String,
    pub digest_md: String,
}

#[derive(Debug, Clone)]
struct HouseDigestState {
    peak_units: u32,
    peak_infantry: u32,
    peak_aircraft: u32,
    peak_structures: u32,
    peak_squads: u32,
    max_under_strength: u32,
    peak_credits: i32,
    min_credits: i32,
    sum_credits: i64,
    sample_count: u32,
    defeat_tick: Option<u64>,
    final_sample: Option<HouseSample>,
    timeline: Vec<CurvePoint>,
}

impl Default for HouseDigestState {
    fn default() -> Self {
        Self {
            peak_units: 0,
            peak_infantry: 0,
            peak_aircraft: 0,
            peak_structures: 0,
            peak_squads: 0,
            max_under_strength: 0,
            peak_credits: i32::MIN,
            min_credits: i32::MAX,
            sum_credits: 0,
            sample_count: 0,
            defeat_tick: None,
            final_sample: None,
            timeline: Vec::new(),
        }
    }
}

/// Writes one match's report files.
pub struct AiMatchRecorder {
    dir: PathBuf,
    meta: MatchMeta,
    sample_every: u64,
    tick_ms: u32,
    meta_out: File,
    samples_out: BufWriter<File>,
    events_out: BufWriter<File>,
    houses_by_name: BTreeMap<String, HouseMeta>,
    house_order: Vec<String>,
    defeated: BTreeSet<String>,
    decided: bool,
    winners: Vec<String>,
    winner_seats: Vec<u32>,
    last_sample_tick: Option<u64>,
    last_tick: u64,
    samples_written: u64,
    reason_counts: BTreeMap<String, u32>,
    first_reason: BTreeMap<String, ReportEvent>,
    house_reason_counts: BTreeMap<String, BTreeMap<String, u32>>,
    house_stats: BTreeMap<String, HouseDigestState>,
    notable_events: Vec<ReportEvent>,
    match_events: Vec<ReportEvent>,
    derived_last: BTreeMap<(String, String, String), (Option<String>, i64, i64, i64)>,
    dropped_reason_events: u64,
    write_error: Option<String>,
}

impl AiMatchRecorder {
    /// Create `dir`, open the JSONL streams and enable reason-code capture on
    /// the calling thread. `tick_ms` is only used to compute `time_s` fields.
    pub fn create(
        dir: impl Into<PathBuf>,
        meta: MatchMeta,
        tick_ms: u32,
        sample_every: u64,
    ) -> Result<Self, String> {
        let dir = dir.into();
        fs::create_dir_all(&dir).map_err(|error| format!("create {}: {error}", dir.display()))?;
        // A batch may already have opened its log here. Never replace any of
        // a previous recording's files, even if it stopped before finalization.
        for name in ["meta.json", "samples.jsonl", "events.jsonl", "summary.json", "digest.json", "digest.md"] {
            let path = dir.join(name);
            match fs::symlink_metadata(&path) {
                Ok(_) => return Err(format!("report file already exists: {}", path.display())),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("inspect {}: {error}", path.display())),
            }
        }
        let meta_out = File::create_new(dir.join("meta.json"))
            .map_err(|error| format!("create meta.json: {error}"))?;
        let samples_out = File::create_new(dir.join("samples.jsonl"))
            .map_err(|error| format!("create samples.jsonl: {error}"))?;
        let events_out = File::create_new(dir.join("events.jsonl"))
            .map_err(|error| format!("create events.jsonl: {error}"))?;
        let mut houses_by_name = BTreeMap::new();
        let mut house_order = Vec::new();
        let mut house_stats = BTreeMap::new();
        for house in &meta.houses {
            houses_by_name.insert(house.name.clone(), house.clone());
            house_order.push(house.name.clone());
            house_stats.insert(house.name.clone(), HouseDigestState::default());
        }
        let mut recorder = Self {
            meta_out,
            dir,
            meta,
            sample_every: sample_every.max(1),
            tick_ms,
            samples_out: BufWriter::new(samples_out),
            events_out: BufWriter::new(events_out),
            houses_by_name,
            house_order,
            defeated: BTreeSet::new(),
            decided: false,
            winners: Vec::new(),
            winner_seats: Vec::new(),
            last_sample_tick: None,
            last_tick: 0,
            samples_written: 0,
            reason_counts: BTreeMap::new(),
            first_reason: BTreeMap::new(),
            house_reason_counts: BTreeMap::new(),
            house_stats,
            notable_events: Vec::new(),
            match_events: Vec::new(),
            derived_last: BTreeMap::new(),
            dropped_reason_events: 0,
            write_error: None,
        };
        recorder.write_meta().map_err(|error| error.to_string())?;
        ai_observation::start_capture();
        Ok(recorder)
    }

    /// Directory holding this match's report files.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Mark the tick whose frame is about to advance, so reason hooks inside
    /// the frame carry it.
    pub fn begin_tick(&mut self, tick: u64) {
        self.last_tick = tick;
        ai_observation::begin_tick(tick);
    }

    /// Write the tick-0 snapshot before the first frame advances.
    pub fn initial_snapshot(&mut self, sim: &Simulation, rules: &RuleSet) -> Result<(), String> {
        let tick = sim.session().tick();
        self.last_tick = tick;
        let sample = take_sample(sim, rules, tick, self.tick_ms, &self.houses_by_name);
        self.write_sample(sample, tick)
    }

    /// Drain the frame's reason events, detect defeat/decision transitions and
    /// take a snapshot when the sample interval elapsed.
    pub fn end_tick(&mut self, sim: &Simulation, rules: &RuleSet, tick: u64) {
        self.last_tick = tick;
        let events = ai_observation::drain_events();
        for event in events {
            self.emit_hook(sim, event);
        }
        self.check_defeats(sim, tick);
        let due = self
            .last_sample_tick
            .is_none_or(|last| tick.saturating_sub(last) >= self.sample_every);
        if due {
            let sample = take_sample(sim, rules, tick, self.tick_ms, &self.houses_by_name);
            if let Err(error) = self.write_sample(sample, tick) {
                self.note_write_error(error);
            }
        }
    }

    /// Finish the report: drain pending events, add a final snapshot, write
    /// `summary.json`, `digest.json`, `digest.md` and the updated `meta.json`.
    pub fn finalize(
        mut self,
        sim: &Simulation,
        rules: &RuleSet,
        final_hash: Option<u64>,
        ticks_completed: u64,
        error: Option<&str>,
    ) -> Result<PathBuf, String> {
        let (pending, dropped) = ai_observation::stop_capture();
        self.dropped_reason_events = dropped;
        for event in pending {
            self.emit_hook(sim, event);
        }
        let final_tick = sim.session().tick();
        self.last_tick = self.last_tick.max(final_tick);
        self.check_defeats(sim, final_tick);
        if self.last_sample_tick != Some(final_tick) || self.samples_written == 0 {
            let sample = take_sample(sim, rules, final_tick, self.tick_ms, &self.houses_by_name);
            if let Err(error) = self.write_sample(sample, final_tick) {
                self.note_write_error(error);
            }
        }
        if let Some(error) = self.write_error.clone() {
            return Err(error);
        }
        self.samples_out
            .flush()
            .map_err(|error| format!("flush samples.jsonl: {error}"))?;
        self.events_out
            .flush()
            .map_err(|error| format!("flush events.jsonl: {error}"))?;

        self.meta.ticks_completed = ticks_completed;
        self.meta.final_tick = final_tick;
        self.meta.final_binary_frame = sim.session().binary_frame();
        self.meta.final_state_hash = final_hash.map(|hash| format!("{hash:016x}"));
        self.meta.error = error.map(str::to_owned);

        let summary = self.build_summary(error);
        let digest = self.build_digest(&summary);
        write_json(&self.dir.join("summary.json"), &summary)?;
        write_json(&self.dir.join("digest.json"), &digest)?;
        File::create_new(self.dir.join("digest.md"))
            .and_then(|mut file| file.write_all(digest_markdown(&summary, &digest).as_bytes()))
            .map_err(|error| format!("write digest.md: {error}"))?;
        self.write_meta()
            .map_err(|error| format!("write meta.json: {error}"))?;
        Ok(self.dir.clone())
    }

    fn note_write_error(&mut self, error: String) {
        if self.write_error.is_none() {
            self.write_error = Some(error);
        }
    }

    fn write_meta(&mut self) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(&self.meta).map_err(std::io::Error::other)?;
        self.meta_out.rewind()?;
        self.meta_out.write_all(&bytes)?;
        self.meta_out.set_len(bytes.len() as u64)
    }

    fn emit_event(&mut self, event: ReportEvent) {
        let code = format!("{}.{}", event.domain, event.code);
        *self.reason_counts.entry(code.clone()).or_insert(0) += 1;
        self.first_reason
            .entry(code.clone())
            .or_insert_with(|| event.clone());
        if event.house != "(match)" {
            *self
                .house_reason_counts
                .entry(event.house.clone())
                .or_default()
                .entry(code)
                .or_insert(0) += 1;
        }
        if event.domain == "match" {
            self.match_events.push(event.clone());
        } else if self.notable_events.len() < 500 {
            self.notable_events.push(event.clone());
        }
        if let Err(error) = serde_json::to_writer(&mut self.events_out, &event)
            .map_err(|error| error.to_string())
            .and_then(|()| {
                self.events_out
                    .write_all(b"\n")
                    .map_err(|error| format!("write events.jsonl: {error}"))
            })
        {
            self.note_write_error(error);
        }
    }

    fn emit_hook(&mut self, sim: &Simulation, event: AiReasonEvent) {
        let house = sim.resolve(event.house).to_owned();
        let seat = self.houses_by_name.get(&house).and_then(|meta| meta.seat);
        let subject = event.subject.map(|id| {
            sim.interner()
                .try_resolve(id)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("#{}", id.index()))
        });
        let report = ReportEvent {
            tick: event.tick,
            house,
            seat,
            domain: event.domain.to_owned(),
            code: event.code.to_owned(),
            subject,
            a: event.a,
            b: event.b,
            c: event.c,
            source: "ai_hook".to_owned(),
            transition: event.transition,
        };
        self.emit_event(report);
    }

    fn emit_derived(
        &mut self,
        tick: u64,
        house: &str,
        domain: &str,
        code: &str,
        subject: Option<String>,
        a: i64,
        b: i64,
        c: i64,
    ) {
        let seat = self.houses_by_name.get(house).and_then(|meta| meta.seat);
        let report = ReportEvent {
            tick,
            house: house.to_owned(),
            seat,
            domain: domain.to_owned(),
            code: code.to_owned(),
            subject,
            a,
            b,
            c,
            source: "derived".to_owned(),
            transition: true,
        };
        self.emit_event(report);
    }

    fn emit_derived_transition(
        &mut self,
        tick: u64,
        house: &str,
        domain: &str,
        code: &str,
        subject: Option<String>,
        a: i64,
        b: i64,
        c: i64,
    ) {
        let key = (house.to_owned(), domain.to_owned(), code.to_owned());
        let state = (subject.clone(), a, b, c);
        if self.derived_last.get(&key) == Some(&state) {
            return;
        }
        self.derived_last.insert(key, state);
        // Zero-count transitions only matter for the explicit `no_structures`
        // marker; other derived counters start at zero on the first sample.
        if a == 0 && code != "no_structures" {
            return;
        }
        self.emit_derived(tick, house, domain, code, subject, a, b, c);
    }

    fn clear_derived_transition(&mut self, house: &str, domain: &str, code: &str) {
        self.derived_last
            .remove(&(house.to_owned(), domain.to_owned(), code.to_owned()));
    }

    fn check_defeats(&mut self, sim: &Simulation, tick: u64) {
        for &owner in sim.houses().order() {
            let Some(house) = sim.houses().get(&owner) else {
                continue;
            };
            if house.is_human() || house.multiplay_passive() {
                continue;
            }
            let name = sim.resolve(owner).to_owned();
            if house.is_defeated() {
                if self.defeated.insert(name.clone()) {
                    if let Some(stats) = self.house_stats.get_mut(&name) {
                        stats.defeat_tick = Some(tick);
                    }
                    self.emit_derived(
                        tick,
                        &name,
                        "match",
                        "house_defeated",
                        None,
                        tick as i64,
                        0,
                        0,
                    );
                }
            }
        }
        // The network result lists human winners. In an observed match it
        // tells us when play ends, while the surviving computers decide the score.
        if !self.decided && sim.network_match_winners().is_some() {
            self.decided = true;
            for &owner in sim.houses().order() {
                let Some(house) = sim.houses().get(&owner) else { continue };
                if house.is_defeated() || house.is_human() || house.multiplay_passive() {
                    continue;
                }
                let name = sim.resolve(owner);
                if let Some(meta) = self.houses_by_name.get(name) {
                    self.winners.push(name.to_owned());
                    self.winner_seats.extend(meta.seat);
                }
            }
            let remaining = self.winners.len() as i64;
            self.emit_derived(
                tick,
                "(match)",
                "match",
                "match_decided",
                None,
                tick as i64,
                self.winners.len() as i64,
                remaining,
            );
        }
    }

    fn write_sample(&mut self, sample: MatchSample, tick: u64) -> Result<(), String> {
        for house in &sample.houses {
            self.observe_house_sample(tick, house);
        }
        serde_json::to_writer(&mut self.samples_out, &sample)
            .map_err(|error| format!("write samples.jsonl: {error}"))?;
        self.samples_out
            .write_all(b"\n")
            .map_err(|error| format!("write samples.jsonl: {error}"))?;
        self.samples_written += 1;
        self.last_sample_tick = Some(tick);
        for house in &sample.houses {
            self.derive_house_transitions(tick, house);
        }
        Ok(())
    }

    fn observe_house_sample(&mut self, tick: u64, house: &HouseSample) {
        let state = self.house_stats.entry(house.name.clone()).or_default();
        state.peak_units = state.peak_units.max(house.counts.unit);
        state.peak_infantry = state.peak_infantry.max(house.counts.infantry);
        state.peak_aircraft = state.peak_aircraft.max(house.counts.aircraft);
        state.peak_structures = state.peak_structures.max(house.counts.structure);
        state.peak_squads = state.peak_squads.max(house.squads.len() as u32);
        let under_strength = house.squads.iter().filter(|sq| sq.under_strength).count() as u32;
        state.max_under_strength = state.max_under_strength.max(under_strength);
        state.peak_credits = state.peak_credits.max(house.credits);
        state.min_credits = state.min_credits.min(house.credits);
        state.sum_credits += i64::from(house.credits);
        state.sample_count += 1;
        if house.defeated && state.defeat_tick.is_none() {
            state.defeat_tick = Some(tick);
        }
        state.final_sample = Some(house.clone());
        state.timeline.push(CurvePoint {
            tick,
            credits: house.credits,
            structures: house.counts.structure,
            units: house.counts.unit,
            infantry: house.counts.infantry,
            aircraft: house.counts.aircraft,
            squads: house.squads.len() as u32,
            under_strength,
            active_production: house
                .production
                .iter()
                .filter(|line| line.active_type.is_some() || !line.ready_to_place.is_empty())
                .count() as u32,
            low_power: house.low_power,
            defeated: house.defeated,
        });
    }

    fn derive_house_transitions(&mut self, tick: u64, house: &HouseSample) {
        let total_prod = house.production.len() as i64;
        let idle = house
            .production
            .iter()
            .filter(|line| {
                line.active_type.is_none()
                    && line.queue.is_empty()
                    && line.ready_to_place.is_empty()
                    && !line.on_hold
                    && !line.suspended
            })
            .count() as i64;
        let cash_stall = house.production.iter().filter(|line| line.on_hold).count() as i64;
        let suspended = house
            .production
            .iter()
            .filter(|line| line.suspended)
            .count() as i64;
        let ready = house
            .production
            .iter()
            .filter(|line| !line.ready_to_place.is_empty())
            .count() as i64;
        let under_strength = house.squads.iter().filter(|sq| sq.under_strength).count() as i64;
        let squad_suspended = house.squads.iter().filter(|sq| sq.suspended).count() as i64;
        let total_squads = house.squads.len() as i64;
        let unfilled_plan = house.base_plan.iter().filter(|node| !node.filled).count() as i64;
        let total_plan = house.base_plan.len() as i64;
        if total_prod > 0 {
            self.emit_derived_transition(
                tick,
                &house.name,
                "derived",
                "factory_idle",
                None,
                idle,
                total_prod,
                0,
            );
            self.emit_derived_transition(
                tick,
                &house.name,
                "derived",
                "factory_cash_stall",
                None,
                cash_stall,
                total_prod,
                0,
            );
            self.emit_derived_transition(
                tick,
                &house.name,
                "derived",
                "factory_suspended",
                None,
                suspended,
                total_prod,
                0,
            );
            self.emit_derived_transition(
                tick,
                &house.name,
                "derived",
                "factory_ready_to_place",
                None,
                ready,
                total_prod,
                0,
            );
        } else {
            for code in [
                "factory_idle",
                "factory_cash_stall",
                "factory_suspended",
                "factory_ready_to_place",
            ] {
                self.clear_derived_transition(&house.name, "derived", code);
            }
        }
        if total_squads > 0 {
            self.emit_derived_transition(
                tick,
                &house.name,
                "derived",
                "squads_under_strength",
                None,
                under_strength,
                total_squads,
                0,
            );
            self.emit_derived_transition(
                tick,
                &house.name,
                "derived",
                "squads_suspended",
                None,
                squad_suspended,
                total_squads,
                0,
            );
        } else {
            for code in ["squads_under_strength", "squads_suspended"] {
                self.clear_derived_transition(&house.name, "derived", code);
            }
        }
        if total_plan > 0 {
            self.emit_derived_transition(
                tick,
                &house.name,
                "derived",
                "base_plan_unfilled",
                None,
                unfilled_plan,
                total_plan,
                0,
            );
        } else {
            self.clear_derived_transition(&house.name, "derived", "base_plan_unfilled");
        }
        if !house.defeated && house.counts.structure == 0 {
            self.emit_derived_transition(
                tick,
                &house.name,
                "derived",
                "no_structures",
                None,
                0,
                0,
                0,
            );
        } else {
            self.clear_derived_transition(&house.name, "derived", "no_structures");
        }
    }

    fn build_summary(&self, error: Option<&str>) -> MatchSummary {
        let mut houses = Vec::new();
        for name in &self.house_order {
            let Some(meta) = self.houses_by_name.get(name) else {
                continue;
            };
            let state = self.house_stats.get(name).cloned().unwrap_or_default();
            let avg_credits = if state.sample_count > 0 {
                state.sum_credits as f64 / f64::from(state.sample_count)
            } else {
                0.0
            };
            houses.push(HouseSummary {
                name: meta.name.clone(),
                seat: meta.seat,
                ai_kind: meta.ai_kind.clone(),
                is_human: meta.is_human,
                passive: meta.passive,
                defeated: self.defeated.contains(name)
                    || state
                        .final_sample
                        .as_ref()
                        .is_some_and(|sample| sample.defeated),
                defeat_tick: state.defeat_tick,
                final_sample: state.final_sample,
                peak_units: state.peak_units,
                peak_infantry: state.peak_infantry,
                peak_aircraft: state.peak_aircraft,
                peak_structures: state.peak_structures,
                peak_squads: state.peak_squads,
                max_under_strength: state.max_under_strength,
                peak_credits: if state.sample_count > 0 {
                    state.peak_credits
                } else {
                    0
                },
                min_credits: if state.sample_count > 0 {
                    state.min_credits
                } else {
                    0
                },
                avg_credits,
                sample_count: state.sample_count,
                reason_events: self
                    .house_reason_counts
                    .get(name)
                    .cloned()
                    .unwrap_or_default(),
            });
        }
        let duration_s = self.meta.final_tick as f64 * f64::from(self.tick_ms) / 1000.0;
        MatchSummary {
            schema_version: AI_REPORT_SCHEMA_VERSION,
            map: self.meta.map.clone(),
            seed: self.meta.seed,
            scenario: self.meta.scenario.clone(),
            tick_ms: self.tick_ms,
            ticks_requested: self.meta.ticks_requested,
            ticks_completed: self.meta.ticks_completed,
            final_tick: self.meta.final_tick,
            duration_s,
            final_state_hash: self.meta.final_state_hash.clone(),
            completed: error.is_none() && self.meta.error.is_none(),
            error: error.map(str::to_owned).or_else(|| self.meta.error.clone()),
            decided: self.decided,
            winners: self.winners.clone(),
            winner_seats: self.winner_seats.clone(),
            houses,
            reason_events: self.reason_counts.clone(),
            reason_events_dropped: self.dropped_reason_events,
        }
    }

    fn build_digest(&self, summary: &MatchSummary) -> MatchDigest {
        let mut houses = Vec::new();
        for house in &summary.houses {
            let state = self
                .house_stats
                .get(&house.name)
                .cloned()
                .unwrap_or_default();
            let timeline = downsample(&state.timeline, 20);
            let final_stats = house.final_sample.as_ref().map(|sample| DigestFinalStats {
                credits: sample.credits,
                spent: sample.spent,
                score: sample.score,
                low_power: sample.low_power,
                power_output: sample.power_output,
                power_drain: sample.power_drain,
                built: sample.built,
                units_lost: sample.units_lost,
                buildings_lost: sample.buildings_lost,
                counts: sample.counts,
                roster: sample.roster.clone(),
                production: sample.production.clone(),
                squads: sample.squads.clone(),
                base_plan: sample.base_plan.clone(),
            });
            houses.push(DigestHouse {
                name: house.name.clone(),
                seat: house.seat,
                ai_kind: house.ai_kind.clone(),
                defeated: house.defeated,
                defeat_tick: house.defeat_tick,
                final_stats,
                peaks: DigestPeaks {
                    units: house.peak_units,
                    infantry: house.peak_infantry,
                    aircraft: house.peak_aircraft,
                    structures: house.peak_structures,
                    squads: house.peak_squads,
                    max_under_strength: house.max_under_strength,
                    peak_credits: house.peak_credits,
                    min_credits: house.min_credits,
                    avg_credits: house.avg_credits,
                },
                reason_events: house.reason_events.clone(),
                timeline,
            });
        }
        let mut reason_codes = Vec::new();
        for (code, count) in &self.reason_counts {
            let Some(first) = self.first_reason.get(code) else {
                continue;
            };
            let mut per_house = BTreeMap::new();
            for (house, counts) in &self.house_reason_counts {
                if let Some(house_count) = counts.get(code) {
                    per_house.insert(house.clone(), *house_count);
                }
            }
            reason_codes.push(DigestReasonCode {
                code: code.clone(),
                count: *count,
                first: ReasonOccurrence {
                    tick: first.tick,
                    house: first.house.clone(),
                    seat: first.seat,
                    subject: first.subject.clone(),
                    a: first.a,
                    b: first.b,
                    c: first.c,
                },
                per_house,
            });
        }
        reason_codes.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.code.cmp(&b.code)));
        let mut notable_events = Vec::new();
        const REGULAR_NOTABLE_LIMIT: usize = 60;
        let regular = &self.notable_events;
        if regular.len() <= REGULAR_NOTABLE_LIMIT {
            notable_events.extend(regular.iter().cloned());
        } else {
            let head = REGULAR_NOTABLE_LIMIT / 2;
            notable_events.extend(regular.iter().take(head).cloned());
            notable_events.extend(
                regular
                    .iter()
                    .skip(regular.len() - (REGULAR_NOTABLE_LIMIT - head))
                    .cloned(),
            );
        }
        notable_events.extend(self.match_events.iter().cloned());
        notable_events.sort_by_key(|event| event.tick);
        notable_events.truncate(120);
        let mut code_legend = BTreeMap::new();
        for code in self.reason_counts.keys() {
            if let Some(text) = code_legend_text(code) {
                code_legend.insert(code.clone(), text.to_owned());
            }
        }
        let files = DigestFiles {
            meta: "meta.json".to_owned(),
            samples: "samples.jsonl".to_owned(),
            events: "events.jsonl".to_owned(),
            summary: "summary.json".to_owned(),
            digest_json: "digest.json".to_owned(),
            digest_md: "digest.md".to_owned(),
        };
        MatchDigest {
            schema_version: AI_REPORT_SCHEMA_VERSION,
            meta: DigestMeta {
                map: summary.map.clone(),
                seed: summary.seed,
                scenario: summary.scenario.clone(),
                tick_ms: summary.tick_ms,
                ticks_requested: summary.ticks_requested,
                sample_every_ticks: self.sample_every,
                options: self.meta.options.clone(),
            },
            outcome: DigestOutcome {
                decided: summary.decided,
                winners: summary.winners.clone(),
                winner_seats: summary.winner_seats.clone(),
                duration_s: summary.duration_s,
                ticks_completed: summary.ticks_completed,
                error: summary.error.clone(),
            },
            houses,
            reason_codes,
            notable_events,
            files,
            code_legend,
            reading_guide: concat!(
                "This is a compact digest. `samples.jsonl` has every sampled tick ",
                "(economy, power, population, rosters, factories, teams, base plans); ",
                "`events.jsonl` has every AI reason code with tick, house, subject and detail ",
                "numbers a/b/c. Reason codes are `domain.code`: `team_creation.*` explain why ",
                "the team timer did or did not create a team, `building.*` explain base-plan ",
                "production choices and stalls, `production.*` explain why a factory did or did ",
                "not start a unit/building, and `derived.*` are recorder transition markers ",
                "observed from snapshots. Use timeline and event ticks together to locate the ",
                "first cause of a stall, then inspect the full JSONL around that tick."
            )
            .to_owned(),
        }
    }
}

impl Drop for AiMatchRecorder {
    fn drop(&mut self) {
        let _ = ai_observation::stop_capture();
    }
}

fn downsample<T: Clone>(items: &[T], limit: usize) -> Vec<T> {
    if items.len() <= limit || limit == 0 {
        return items.to_vec();
    }
    if limit == 1 {
        return vec![items[0].clone()];
    }
    let step = (items.len() - 1) as f64 / (limit - 1) as f64;
    (0..limit)
        .map(|index| items[(index as f64 * step).round() as usize].clone())
        .collect()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| format!("serialize {}: {error}", path.display()))?;
    File::create_new(path)
        .and_then(|mut file| file.write_all(&bytes))
        .map_err(|error| format!("write {}: {error}", path.display()))
}

fn category_label(category: EntityCategory) -> &'static str {
    match category {
        EntityCategory::Unit => "unit",
        EntityCategory::Infantry => "infantry",
        EntityCategory::Aircraft => "aircraft",
        EntityCategory::Structure => "structure",
    }
}

#[derive(Default)]
struct HouseEntityAccum {
    counts: CategoryCountSample,
    roster: BTreeMap<(String, &'static str), u32>,
}

fn take_sample(
    sim: &Simulation,
    rules: &RuleSet,
    tick: u64,
    tick_ms: u32,
    houses_by_name: &BTreeMap<String, HouseMeta>,
) -> MatchSample {
    let mut per_owner: BTreeMap<InternedId, HouseEntityAccum> = BTreeMap::new();
    let mut entities_total = 0u32;
    for (_, entity, hot) in sim.entities().iter_with_hot() {
        if !hot.is_alive() || hot.status().in_limbo() {
            continue;
        }
        entities_total = entities_total.saturating_add(1);
        let owner = entity.owner();
        let entry = per_owner.entry(owner).or_default();
        let category = entity.category();
        match category {
            EntityCategory::Unit => entry.counts.unit += 1,
            EntityCategory::Infantry => entry.counts.infantry += 1,
            EntityCategory::Aircraft => entry.counts.aircraft += 1,
            EntityCategory::Structure => entry.counts.structure += 1,
        }
        let type_name = sim.resolve(entity.type_ref()).to_owned();
        *entry
            .roster
            .entry((type_name, category_label(category)))
            .or_insert(0) += 1;
    }

    let factories = sim.production().factories().iter_insertion_ordered();
    let teams = sim.team_script_vm().teams_in_order().collect::<Vec<_>>();
    let mut houses = Vec::new();
    for &owner in sim.houses().order() {
        let Some(house) = sim.houses().get(&owner) else {
            continue;
        };
        if house.is_human() || house.multiplay_passive() {
            continue;
        }
        let name = sim.resolve(owner).to_owned();
        let meta = houses_by_name.get(&name);
        let mut roster: Vec<TypeCountSample> = per_owner
            .get(&owner)
            .map(|accum| {
                accum
                    .roster
                    .iter()
                    .map(|((type_name, category), count)| TypeCountSample {
                        type_name: type_name.clone(),
                        category: (*category).to_owned(),
                        count: *count,
                    })
                    .collect()
            })
            .unwrap_or_default();
        roster.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.type_name.cmp(&b.type_name))
                .then_with(|| a.category.cmp(&b.category))
        });
        roster.truncate(16);

        let counts = per_owner
            .get(&owner)
            .map_or_else(CategoryCountSample::default, |accum| accum.counts);
        let power = sim.power_states().get(&owner);
        let power_output = power.map_or(0, |power| power.total_output());
        let power_drain = power.map_or(0, |power| power.total_drain());
        let low_power = power.is_some_and(|power| power.is_low_power());
        let stats = house.stats();
        let economy = house.economy();

        let production: Vec<ProductionSample> = factories
            .iter()
            .filter(|factory| factory.owner() == owner)
            .map(|factory| {
                let (active_type, ready_to_place) = match factory.object() {
                    Some(object) if factory.progress() >= PRODUCTION_STEPS => {
                        (None, vec![sim.resolve(object.type_id).to_owned()])
                    }
                    Some(object) => (Some(sim.resolve(object.type_id).to_owned()), Vec::new()),
                    None => (None, Vec::new()),
                };
                ProductionSample {
                    category: factory.category().label().to_owned(),
                    active_type,
                    progress: factory.progress(),
                    on_hold: factory.on_hold(),
                    suspended: factory.suspended(),
                    queue: factory
                        .queue()
                        .iter()
                        .take(8)
                        .map(|entry| sim.resolve(entry.type_id).to_owned())
                        .collect(),
                    ready_to_place,
                }
            })
            .collect();

        let squads: Vec<SquadSample> = teams
            .iter()
            .filter(|team| team.owner() == owner)
            .map(|team| {
                let mut composition: BTreeMap<(String, &'static str), u32> = BTreeMap::new();
                let mut members = 0u32;
                for member in team.members() {
                    members = members.saturating_add(1);
                    if let Some(entity) = sim.entities().get(member) {
                        let category = category_label(entity.category());
                        let type_name = sim.resolve(entity.type_ref()).to_owned();
                        *composition.entry((type_name, category)).or_insert(0) += 1;
                    }
                }
                let mut composition: Vec<TypeCountSample> = composition
                    .into_iter()
                    .map(|((type_name, category), count)| TypeCountSample {
                        type_name,
                        category: category.to_owned(),
                        count,
                    })
                    .collect();
                composition.sort_by(|a, b| {
                    b.count
                        .cmp(&a.count)
                        .then_with(|| a.type_name.cmp(&b.type_name))
                });
                composition.truncate(8);
                SquadSample {
                    id: team.id(),
                    team_type: team.team_type_id().map(|id| sim.resolve(id).to_owned()),
                    task_force: team.task_force_id().map(|id| sim.resolve(id).to_owned()),
                    members,
                    composition,
                    script_step: team.cursor(),
                    formed: team.formed(),
                    under_strength: team.under_strength(),
                    suspended: team.is_suspended(),
                }
            })
            .collect();

        let base_plan: Vec<BasePlanSample> = house
            .base_plan()
            .nodes()
            .iter()
            .map(|node| {
                let building = if node.type_or_control >= 0 {
                    rules
                        .building_type_at(node.type_or_control)
                        .map(|ty| ty.id.clone())
                        .or_else(|| Some(format!("invalid:{}", node.type_or_control)))
                } else {
                    Some(format!("control:{}", node.type_or_control))
                };
                let (x, y) = unpack_base_plan_cell(node.packed_cell);
                BasePlanSample {
                    x,
                    y,
                    building,
                    filled: node.filled,
                    has_site: node.packed_cell != 0,
                }
            })
            .collect();

        houses.push(HouseSample {
            name,
            seat: meta.and_then(|meta| meta.seat),
            ai_kind: meta
                .map(|meta| meta.ai_kind.clone())
                .unwrap_or_else(|| "computer".to_owned()),
            is_human: house.is_human(),
            passive: house.multiplay_passive(),
            defeated: house.is_defeated(),
            credits: economy.credits(),
            spent: economy.spent_credits(),
            score: economy.score(),
            power_output,
            power_drain,
            low_power,
            built: stats.built(),
            units_lost: stats.units_lost(),
            buildings_lost: stats.buildings_lost(),
            counts,
            roster,
            production,
            squads,
            base_plan,
        });
    }

    MatchSample {
        tick,
        time_s: tick as f64 * f64::from(tick_ms) / 1000.0,
        entities_total,
        houses,
    }
}

fn code_legend_text(code: &str) -> Option<&'static str> {
    Some(match code {
        "team_creation.roll_above_ratio" => {
            "Team timer expired but the 1..100 roll exceeded RatioAITriggerTeam"
        }
        "team_creation.ai_triggers_inactive" => "Team timer expired while AI triggers are inactive",
        "team_creation.team_cap_reached" => "House already holds TotalAITeamCap teams",
        "team_creation.defense_team_evicted" => "Oldest base-defense team evicted to make room",
        "team_creation.no_eligible_trigger" => "No AITriggerType passed eligibility or weight draw",
        "team_creation.forming_team_blocks" => {
            "A picked TeamType still has a forming team; selection cancelled"
        }
        "team_creation.team_selected" => "AITrigger weight draw chose this TeamType",
        "team_creation.team_created" => {
            "Team object created for this TeamType; detail a=frame, b=restart delay, c=teams created"
        }
        "building.no_construction_yard" => {
            "choose_building found no construction yard / build const order"
        }
        "building.no_open_plan_node" => "No unsatisfied base-plan node to build",
        "building.extra_factory_selected" => "VERA AI planned an extra war factory",
        "building.naval_node_removed" => {
            "Naval building node dropped because naval building is off"
        }
        "building.perimeter_scan" => "Perimeter control node executed (wall scan)",
        "building.wall_defense_built" => "Wall defense built for the selected defense node",
        "building.defense_planned" => "Defense production branch chose/placed a defense node",
        "building.no_defense_chosen" => "Defense production branch found no defense to choose",
        "building.control_returned" => "Base-plan node held control value -2 and was skipped",
        "building.invalid_building_type" => "Base-plan node named no building type",
        "building.power_plant_spliced" => "Power plant inserted ahead of the drain building",
        "building.power_plant_deferred" => {
            "Power plant choice deferred behind an existing same-type node"
        }
        "building.player_rules_no_factory" => {
            "Player-rules commander found no factory for the building"
        }
        "building.building_selected" => {
            "Building choice set for the construction yard; detail a=type index, b=plan index, c=retry count"
        }
        "production.parallel_queue_refused" => "Parallel factory slots refused this producer",
        "production.low_credits" => "Factory did not start because available credits are <= 10",
        "production.no_production_choice" => "suggest_new_object returned no type for this factory",
        "production.rejected_by_rule" => "Start rejected by civilian ban or NPatch AI build limit",
        "production.parallel_reservation_failed" => "DisableParallelAIQueues reservation failed",
        "production.naval_category_mismatch" => {
            "Vehicle choice does not match the factory's Naval setting"
        }
        "production.module_refused" => "Wasm ProductionQueued decision refused the start",
        "production.start_failed" => "Factory created but StartProduction failed",
        "production.production_started" => {
            "AI factory started a build; subject=type, detail a=cost, b=factory entity, c=factory RTTI"
        }
        "derived.factory_idle" => {
            "Snapshot transition: factories with no active build/queue/ready item and not held"
        }
        "derived.factory_cash_stall" => "Snapshot transition: factories held for cash (OnHold)",
        "derived.factory_suspended" => "Snapshot transition: factories suspended",
        "derived.factory_ready_to_place" => {
            "Snapshot transition: factories holding a finished unplaced object"
        }
        "derived.squads_under_strength" => "Snapshot transition: teams below TaskForce strength",
        "derived.squads_suspended" => {
            "Snapshot transition: teams suspended (e.g. base defense response)"
        }
        "derived.base_plan_unfilled" => "Snapshot transition: unfilled base-plan nodes",
        "derived.no_structures" => {
            "Snapshot transition: an undefeated computer house has no structures"
        }
        "match.house_defeated" => "House defeat observed",
        "match.match_decided" => {
            "network_match_winners became Some; detail a=tick, b=winner count, c=computer houses still alive"
        }
        _ => return None,
    })
}

fn digest_markdown(summary: &MatchSummary, digest: &MatchDigest) -> String {
    let mut out = String::new();
    out.push_str("# AI match digest\n\n");
    out.push_str(&format!(
        "- Map: `{}`  Seed: `{}`  Scenario: `{}`  Tick: `{} ms`\n",
        summary.map, summary.seed, summary.scenario, summary.tick_ms
    ));
    out.push_str(&format!(
        "- Requested: `{}` ticks, completed: `{}`, duration: `{:.1} s`, hash: `{}`\n",
        summary.ticks_requested,
        summary.ticks_completed,
        summary.duration_s,
        summary.final_state_hash.as_deref().unwrap_or("-")
    ));
    if summary.decided {
        out.push_str(&format!(
            "- Outcome: decided; winners: `{}` (seats {:?})\n",
            summary.winners.join(", "),
            summary.winner_seats
        ));
    } else {
        out.push_str("- Outcome: not decided within tick limit\n");
    }
    if let Some(error) = &summary.error {
        out.push_str(&format!("- Run error: `{error}`\n"));
    }
    out.push_str("\n## Final houses\n\n");
    out.push_str("| Seat | House | AI | Defeated | Defeat tick | Credits | Structures | Units | Infantry | Aircraft | Squads | Spent | Built | Units lost | Bldg lost | Peak units |\n");
    out.push_str(
        "|---:|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    for house in &summary.houses {
        let final_sample = house.final_sample.as_ref();
        let counts = final_sample.map_or_else(CategoryCountSample::default, |sample| sample.counts);
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            house
                .seat
                .map_or_else(|| "-".to_owned(), |seat| seat.to_string()),
            house.name,
            house.ai_kind,
            yes_no(house.defeated),
            house
                .defeat_tick
                .map_or_else(|| "-".to_owned(), |tick| tick.to_string()),
            final_sample.map_or(0, |sample| sample.credits),
            counts.structure,
            counts.unit,
            counts.infantry,
            counts.aircraft,
            final_sample.map_or(0, |sample| sample.squads.len()),
            final_sample.map_or(0, |sample| sample.spent),
            final_sample.map_or(0, |sample| sample.built),
            final_sample.map_or(0, |sample| sample.units_lost),
            final_sample.map_or(0, |sample| sample.buildings_lost),
            house.peak_units,
        ));
    }

    out.push_str("\n## Reason codes\n\n");
    if digest.reason_codes.is_empty() {
        out.push_str("No AI reason events were recorded.\n");
    } else {
        out.push_str("| Code | Count | First tick | First house | Detail (subject a,b,c) |\n");
        out.push_str("|---|---:|---:|---|---|\n");
        for code in &digest.reason_codes {
            let first = &code.first;
            let subject = first.subject.as_deref().unwrap_or("-");
            out.push_str(&format!(
                "| `{}` | {} | {} | {} | {} / {}, {}, {} |\n",
                code.code, code.count, first.tick, first.house, subject, first.a, first.b, first.c
            ));
        }
    }

    out.push_str("\n## Timelines (downsampled; full samples in `samples.jsonl`)\n");
    for house in &digest.houses {
        out.push_str(&format!(
            "\n### {} (seat {}, {})\n\n",
            house.name,
            house
                .seat
                .map_or_else(|| "-".to_owned(), |seat| seat.to_string()),
            house.ai_kind
        ));
        out.push_str("| Tick | Credits | Structures | Units | Inf | Air | Squads | Under-strength | Active prod | Low power | Defeated |\n");
        out.push_str("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---|\n");
        for point in &house.timeline {
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                point.tick,
                point.credits,
                point.structures,
                point.units,
                point.infantry,
                point.aircraft,
                point.squads,
                point.under_strength,
                point.active_production,
                yes_no(point.low_power),
                yes_no(point.defeated)
            ));
        }
    }

    out.push_str("\n## Notable events (sampled, includes match events)\n\n");
    if digest.notable_events.is_empty() {
        out.push_str("None.\n");
    } else {
        for event in &digest.notable_events {
            let subject = event.subject.as_deref().unwrap_or("-");
            out.push_str(&format!(
                "- tick {} `{}` {}::{}.{} [{}] subject={} a={} b={} c={}\n",
                event.tick,
                event.house,
                event.source,
                event.domain,
                event.code,
                if event.transition {
                    "transition"
                } else {
                    "event"
                },
                subject,
                event.a,
                event.b,
                event.c
            ));
        }
    }

    out.push_str("\n## Files\n\n");
    out.push_str("Full detail beside this digest: `meta.json`, `samples.jsonl` (every sample), `events.jsonl` (every reason event), `summary.json`.\n");
    if !digest.code_legend.is_empty() {
        out.push_str("\n## Code legend\n\n");
        for (code, text) in &digest.code_legend {
            out.push_str(&format!("- `{code}`: {text}\n"));
        }
    }
    out
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

#[cfg(all(test, tests_vera_ai))]
mod tests {
    use super::*;

    fn house_meta(name: &str, seat: u32) -> HouseMeta {
        HouseMeta {
            name: name.to_owned(),
            seat: Some(seat),
            house_name: name.to_owned(),
            ai_kind: "computer, VERA AI".to_owned(),
            is_human: false,
            passive: false,
            difficulty: "hard".to_owned(),
            side_index: 0,
        }
    }

    fn sample(tick: u64, name: &str, credits: i32, units: u32, defeated: bool) -> MatchSample {
        MatchSample {
            tick,
            time_s: tick as f64 * 0.066,
            entities_total: units,
            houses: vec![HouseSample {
                name: name.to_owned(),
                seat: Some(1),
                ai_kind: "computer, VERA AI".to_owned(),
                is_human: false,
                passive: false,
                defeated,
                credits,
                spent: 0,
                score: 0,
                power_output: 100,
                power_drain: 50,
                low_power: false,
                built: 1,
                units_lost: 0,
                buildings_lost: 0,
                counts: CategoryCountSample {
                    unit: units,
                    infantry: 0,
                    aircraft: 0,
                    structure: 1,
                },
                roster: Vec::new(),
                production: vec![ProductionSample {
                    category: "Vehicle".to_owned(),
                    active_type: None,
                    progress: 0,
                    on_hold: false,
                    suspended: false,
                    queue: Vec::new(),
                    ready_to_place: Vec::new(),
                }],
                squads: Vec::new(),
                base_plan: Vec::new(),
            }],
        }
    }

    #[test]
    fn recorder_writes_samples_events_summary_and_digest() {
        let dir = tempfile::tempdir().unwrap();
        let report_dir = dir.path().join("match");
        let meta = MatchMeta::new(
            "TestMap.mmx".to_owned(),
            7,
            "skirmish".to_owned(),
            66,
            100,
            15,
            vec![house_meta("Computer1", 1)],
            serde_json::json!({"difficulty": ["vera"]}),
        );
        let mut recorder = AiMatchRecorder::create(&report_dir, meta, 66, 15).unwrap();
        let house = InternedId::from_index(1);
        ai_observation::begin_tick(10);
        ai_observation::record(house, "team_creation", "roll_above_ratio", None, 90, 50, 0);
        assert!(ai_observation::is_active());
        {
            let no_sim_recorder = &mut recorder;
            // Exercise the same accumulation path without a full Simulation:
            // hook conversion is covered by the observer test; here we write
            // samples through the recorder's accumulation methods.
            no_sim_recorder
                .write_sample(sample(10, "Computer1", 100, 2, false), 10)
                .unwrap();
            no_sim_recorder
                .write_sample(sample(25, "Computer1", 300, 4, false), 25)
                .unwrap();
        }
        let end = ai_observation::stop_capture();
        assert_eq!(end.0.len(), 1);
        let summary = recorder.build_summary(None);
        assert_eq!(summary.reason_events.get("derived.factory_idle"), Some(&1));
        assert_eq!(summary.houses[0].peak_units, 4);
        assert!((summary.houses[0].avg_credits - 200.0).abs() < f64::EPSILON);
        let digest = recorder.build_digest(&summary);
        assert!(
            digest
                .reason_codes
                .iter()
                .any(|code| code.code == "derived.factory_idle")
        );
        let md = digest_markdown(&summary, &digest);
        assert!(md.contains("Final houses"));
        assert!(md.contains("Computer1"));
        assert!(md.contains("factory_idle"));
        let _ = recorder;
    }

    #[test]
    fn earlier_reports_survive_a_reused_directory() {
        for name in ["meta.json", "samples.jsonl", "events.jsonl", "summary.json", "digest.json", "digest.md"] {
            let dir = tempfile::tempdir().unwrap();
            let old = dir.path().join(name);
            fs::write(&old, "previous run").unwrap();
            let meta = MatchMeta::new("arena".into(), 7, "skirmish".into(), 66, 10, 1, vec![], serde_json::json!({}));
            assert!(AiMatchRecorder::create(dir.path(), meta, 66, 1).is_err());
            assert_eq!(fs::read_to_string(old).unwrap(), "previous run");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn digest_downsample_keeps_endpoints_and_limit() {
        let items: Vec<u32> = (0..100).collect();
        let out = downsample(&items, 10);
        assert_eq!(out.len(), 10);
        assert_eq!(out[0], 0);
        assert_eq!(*out.last().unwrap(), 99);
    }

    #[test]
    fn derived_no_structures_is_re_emitted_after_rebuilding() {
        let dir = tempfile::tempdir().unwrap();
        let meta = MatchMeta::new(
            "TestMap.mmx".to_owned(),
            7,
            "skirmish".to_owned(),
            66,
            100,
            15,
            vec![house_meta("Computer1", 1)],
            serde_json::json!({}),
        );
        let mut recorder = AiMatchRecorder::create(dir.path().join("match"), meta, 66, 15).unwrap();
        let _ = ai_observation::stop_capture();
        let mut base = sample(10, "Computer1", 100, 2, false);
        let mut empty = base.houses.remove(0);
        empty.counts.structure = 0;
        let mut built = empty.clone();
        built.counts.structure = 1;

        recorder.derive_house_transitions(10, &empty);
        recorder.derive_house_transitions(20, &built);
        recorder.derive_house_transitions(30, &empty);

        let summary = recorder.build_summary(None);
        assert_eq!(summary.reason_events.get("derived.no_structures"), Some(&2));
    }

    #[test]
    fn digest_keeps_match_events_after_notable_buffer_fills() {
        let dir = tempfile::tempdir().unwrap();
        let meta = MatchMeta::new(
            "TestMap.mmx".to_owned(),
            7,
            "skirmish".to_owned(),
            66,
            9000,
            15,
            vec![house_meta("Computer1", 1)],
            serde_json::json!({}),
        );
        let mut recorder = AiMatchRecorder::create(dir.path().join("match"), meta, 66, 15).unwrap();
        let _ = ai_observation::stop_capture();
        for tick in 0..500 {
            recorder.emit_event(ReportEvent {
                tick,
                house: "Computer1".to_owned(),
                seat: Some(1),
                domain: "production".to_owned(),
                code: "no_production_choice".to_owned(),
                subject: None,
                a: 0,
                b: 0,
                c: 0,
                source: "ai_hook".to_owned(),
                transition: true,
            });
        }
        for (house, seat, code) in [
            ("Computer1", Some(1), "house_defeated"),
            ("(match)", None, "match_decided"),
        ] {
            recorder.emit_event(ReportEvent {
                tick: 9000,
                house: house.to_owned(),
                seat,
                domain: "match".to_owned(),
                code: code.to_owned(),
                subject: None,
                a: 9000,
                b: 0,
                c: 0,
                source: "derived".to_owned(),
                transition: true,
            });
        }

        let summary = recorder.build_summary(None);
        let digest = recorder.build_digest(&summary);
        assert!(
            digest
                .notable_events
                .iter()
                .any(|event| event.code == "match_decided")
        );
        assert!(
            digest
                .notable_events
                .iter()
                .any(|event| event.code == "house_defeated")
        );
        assert!(digest.notable_events.iter().any(|event| event.tick == 499));
    }
}
