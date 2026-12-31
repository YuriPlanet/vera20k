// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Release-build simulation tick benchmark at scale.
//!
//! Loads a retail map headlessly (the same GPU-free funnel as `parity-digest`),
//! sets up one of three scenarios, then times each `SimRuntime` frame and prints
//! the distribution.
//!
//! `--scenario march` (the default) adds `--houses` hostile houses on a ring
//! around the map centre, spawns `--units` objects in formation around each
//! house's home cell, and orders every object to attack-move to the opposite
//! house's home. Its houses are human players' houses built by the launch's
//! house constructor, with the match scenario's countries; they own no
//! buildings and are passive, so objects march and jam but almost never
//! fight: it measures movement and path searches.
//! `--return-at T` also gives every object a second attack-move, back home,
//! from tick T, spread like the first orders, so movers already under way
//! take a new destination at scale.
//!
//! `--scenario match` plays the middle of a multiplayer match instead (see
//! `sim_bench_match`): the map loads as a Battle against `--computers`
//! computer houses (by default the most the lobby admits on the map, at most
//! 119 offline), the other start waypoints get human players' houses, and every house
//! has a finished base, harvesters, factories that keep building and a mixed
//! army. Their own AI plays the computer houses; a script plays the human
//! ones, sending their armies at the nearest bases in squads until those
//! fall. Objects fight, die, are rebuilt and harvest, so it measures a
//! battle. `--houses` counts both kinds and defaults to every start but the
//! local house's. An explicit `--houses` filling every start also plays the
//! local house, so `--houses 30` uses all 30 starts. `--ticks` defaults to 1800,
//! and `after_orders_mean_ms` skips the first 150. Every `PROGRESS_EVERY` ticks it prints what the
//! houses have and have done.
//!
//! `--scenario skirmish` plays a whole skirmish from its start: the map loads
//! as a Battle against `--computers` computer houses (by default, as in a
//! match, the most the lobby admits on the map) with the lobby's default
//! options, and their own AI plays each from its starting units: it deploys
//! its MCV, builds and harvests, produces, forms teams and attacks. The
//! launch's local house sits the match out, as in the match scenario, and no
//! command is issued. `--ticks` defaults to 9000, ten minutes of game time.
//!
//! `--scenario battle` is the scale benchmark's battle (docs/en/scale-benchmark.md):
//! the map itself makes the armies. It loads as a skirmish does, and the
//! launch's local house plays too, so every start fights. `tools.scale_map
//! --battle` writes its map, whose triggers give every start's house an army
//! in squads, send the squads to patrol the fronts between neighbouring
//! starts and replace a squad when its marker dies (`tools/scale_battle.py`).
//! No command is issued.
//! `--ticks` defaults to [`BATTLE_TICKS`], of which the first
//! [`BATTLE_WARMUP`] are left out of the measured window. Every
//! `PROGRESS_EVERY` ticks it prints how many mobile objects live, how many
//! were lost and made since the last line and how many objects of any kind
//! (shots and anims too) the frames made; the run fails when a window of the
//! measured part loses nothing or the battle falls under `--battle-units`
//! mobile objects ([`BATTLE_UNITS`] by default), so a timing never comes from
//! a battle that stopped. A smaller map of the same kind takes a smaller
//! floor. For a separate workload check, `--battle-audit` checks the floor
//! and all seated houses on every measured frame. It also reports how many
//! surviving units change position, how many have targets and how many shots
//! are in flight. Leave it off for timings since the scan warms the caches.
//!
//! `--watchers N` (skirmish only) plays the match VERA's room starts when
//! everyone in it watches while only AI play: the launch seats N watching
//! humans ahead of the computer houses and loads the map as a LAN game, so
//! the watchers' Houses are observers. The run reports each House's defeat
//! as it happens and stops once the match is decided.
//!
//! `--ai-report-dir <dir>` (skirmish only) writes a structured AI match record:
//! `meta.json`, `samples.jsonl` (economy, power, population, rosters, factories,
//! teams and base plans at `--ai-sample-every` ticks, default one simulated
//! second), `events.jsonl` (AI decision reason codes with tick and details),
//! `summary.json`, and model-readable `digest.json` / `digest.md`. The record
//! is observation only and leaves replay determinism and state hashes intact.
//!
//! `--difficulty hard,vera` seats Westwood Brutal and the adaptive VERA AI.
//! One difficulty applies to every computer in skirmish or battle. For
//! the scale battle, `--difficulty vera` also verifies each loaded AI
//! before timing. The default keeps the mixed roster.
//! In skirmish, use `--original-ai 2,4` to
//! force those computers to use Original AI at their selected difficulty.
//! `--legacy-commander 2` selects the former VERA Hard commander on a
//! Brutal seat for comparisons. Computer numbers start at 1.
//!
//! `--fix-original-bugs` (skirmish only) plays the match with the Game
//! Options' Fix Original Gameplay Bugs on (docs/en/original-bug-fixes.md), as
//! an offline game whose player ticked it does.
//!
//! `--hand-over 1=vera,3000=player` (skirmish only) has the launch's local
//! house play as well: it stands by until tick 1, when VERA AI takes its base
//! over, and gets the base back on tick 3000 (`easy`, `normal`, `hard`, `vera`
//! or `player`; `sim::stand_in`). A recording keeps the orders, so
//! `--verify-recording` and `--verify-replay-seeks` check a replay across them.
//!
//! `--bot 2=bots/rival.wasm` (skirmish, repeatable) has the bot module in
//! that file (RFC 0001 6j) play computer house 2, as a launch's bot seat
//! does; every bot file must be in one folder, which becomes the Bots
//! folder. The seat's difficulty and AI options choose the native AI that
//! takes over if the bot stops. With bots the run prints the modules' log
//! lines as `module_log tick=N` lines after each frame, and ends with a
//! `bot` line per seat (file, SHA-256, whether and when it stopped and
//! why, its `on_frame` operations' p50, p99 and largest, its house's
//! `ControlDomains` at the end and over the run) and a `bot_audit` line
//! (how often it gave its house money or switched `IgnorePrerequisites` or
//! `InstantProduction` on, and those controls at the end); see
//! `sim_bench_bots`. `--record-skirmish-replay` records a match with bots
//! too, but prints none of these lines. Add `--live-vrep` with a new .vrep
//! output to record player actions and seek points during play. The ordinary
//! JSON mode, including checkpoint support, retains the controllers instead.
//! For a watched skirmish use `--keep-vrep <new.vrep>` to retain the archive
//! together with the bot audits and optional AI report. Timings include
//! recording. This mode publishes the file without a second verification run.
//! `--standard-bot 2` (repeatable, with a matching `--bot 2=FILE`) makes that
//! bot seat a `StandardPlayer`: host-selected seat-vision reads, no
//! simulation writes, ordinary own-house orders, and only own-house
//! `ORDER_REFUSED`/`COMMANDED` event subscriptions.
//!
//! With an offline recording, `--save-checkpoint <new.json>` also writes a
//! standalone start at the last committed frame. Use `--load-checkpoint <file>`
//! with the same map and a new recording path to play another `--ticks` frames.
//! For bot seats, `--settings-dir <profile>` supplies the local Bots folder.
//!
//! `--teams 1,1,2,2` assigns the computers to two teams in seat order (0
//! means unteamed). Team, difficulty and country choices are part of the
//! replay roster. The benchmark-only AI overrides below cannot be recorded.
//!
//! Two test-only handicaps (skirmish only) serve VERA AI's head-to-head runs:
//! `--previous-vera 2` has computer house 2 play VERA AI without its
//! commander, as VERA AI played before the commander came (`Brain=0`), and
//! `--income-cut 1:10` takes 10 percent from computer house 1's starting
//! credits and from every load its harvesters bring in. A third,
//! `--seat-vera-ai-ini 2:old.ini`, has computer house 2 read VERA AI's
//! values from that file (a whole `vera_ai.ini`) while the others read the
//! built-in ones, so two settings of VERA AI play each other in one build.
//!
//! The run is deterministic for a given map, seed and arguments: the final
//! `Simulation::state_hash` (and the optional periodic hashes, taken outside
//! the timed region) identify the simulation result, so two builds can be
//! compared for identical behavior as well as for speed. `--client-timing` uses
//! the client's step duration (1000 / fixed_math::SIM_TICK_HZ, currently 22 ms)
//! instead of the headless default 66 ms; the chosen duration is printed.
//! Frame times and optional hash records stay in memory up to 32,768
//! rows per stream. Longer runs spill full blocks to anonymous temporary
//! files between frames. Reports read them back in bounded passes and
//! preserve exact percentile ranks. Allow 16 bytes per frame for timings,
//! another 16 for frame hashes, and 24 per periodic hash. On WASI,
//! grant write access to the guest directory `/out` for long runs.
//! The periodic hashes
//! are timed on their own, which measures what each hashing frame also takes.
//! The scenarios' own work (choosing each frame's commands) is not timed.
//!
//! `--state-isolation-report <new.json>` compares process lifetimes through
//! the production headless loader. Run once in a fresh process, then again
//! with `--prior-map <map>` (repeatable), and compare the reports' `target`
//! values. Use the same map, seed, `--isolation-mode lan|wol`,
//! `--isolation-humans 1|2`, computers and tick count. This exercises Rules,
//! world construction and ordinary frames; app input and transport need the
//! live LAN capture described in docs/en/Networking.md.
//! A frame that fails ends the run with its error, after the CSV, summary and
//! periodic hashes of the frames before it; `final_hash` is then left out.
//!
//! Frames hash their own state as normal play does, every
//! `sim::replay::PLAY_HASH_INTERVAL`th frame; `--frame-hash-every 1` hashes
//! every frame.
//!
//! `--map` also takes a loose map file; `python -m tools.scale_map` writes the
//! flat 500x500-cell map used for 20,000-unit, 30-house march runs, and with
//! `--starts 30` the match map with ore and trees. Add `--size 500` for a
//! literal `Size=0,0,500,500` map using the extended cell array.
//!
//! The standard battle benchmark is 1v29: a skirmish against 29 computer
//! houses on the 30-start match map, timed at the client's step:
//! `python -m tools.scale_map target/scale/match30.map --starts 30`, then
//! `sim-bench --map target/scale/match30.map --scenario skirmish
//! --client-timing --frame-profile`. The map's `MaxPlayers=30` lets the
//! lobby seat them all.
//!
//! `--presentation-frame` brings the copy of the world without its objects
//! up to date after every frame, as the client's simulation host does for
//! drawing (docs/en/sim-thread.md), and counts it in the frame's time. The
//! `presentation_copy_mean_ms` line reports the copy's own mean over the
//! measured window, so two builds' copies compare in one run.
//!
//! Idle objects sleep as in a real match (`sim::world::idle_sleep`), and
//! steady objects' AI visits are counted (`sim::world::steady_ai`):
//! `--no-sleep` runs every turn and visit, which must give the same hashes,
//! and `--sleep-check` runs every turn and visit either would skip and stops
//! if one changed anything. The summary prints how many were counted.
//!
//! The simulation batches its path searches and target scans as a real
//! match does, and with the scans spreads the patrol scans over their period
//! and updates each team on its own turns; `--serial-paths` searches in
//! native order instead, and `--serial-scans` scans in native order, has
//! every patrolling team scan on the same frame and updates every team every
//! frame. Each object's turn draws from its own random stream as in a real
//! match (`sim::world::turn_streams`); `--shared-stream` draws every turn
//! from the Scenario stream in Logic order, as gamemd does.
//! The `path_batch` line sums the batch's passes over the
//! measured frames ([`PathBatchStats`]): registrations waiting and answered,
//! the ones the cap, a re-path budget or the urgency-2 limit left for a later
//! pass (`capped` counts the limit's), and the cells the searches expanded,
//! with the most one pass and one search expanded (`peak_steps`,
//! `peak_search`) and the code-2 re-paths' share at each urgency.
//!
//! `--threads N` gives the worker pool N threads instead of one per CPU
//! thread; no result depends on it. The `measured` line gives the mean, p50,
//! p95, p99 and largest frame of the window after the warm-up, and the
//! process's CPU time per frame there over every thread (Unix only), whose
//! ratio to the wall time is how many cores the frame kept busy.
//!
//! Beside each frame's wall time, the CSV's `cpu_ms` column and the
//! `main_thread_cpu_*` line give the main thread's CPU time (Unix only). On a
//! machine other work keeps busy it moves far less than wall time, so it
//! compares two builds there; it leaves out the worker pool's share.
//!
//! `--frame-profile` also prints the simulation's own frame profile
//! (`sim::frame_profile`) over the measured frames: its four buckets, the
//! vision slice's share of the mean frame, and every phase's mean. The vision
//! slice is the frame's own refresh; objects move their sight at their own
//! cell arrivals, inside the objects bucket. It needs a build with
//! `--features telemetry` (`--features unit-ai-split` adds AI-visit, hash, and
//! per-cell arrival splits).
//!
//! `--lan` plays the frames as a LAN game: they take the multiplayer route,
//! which stores a multiplayer sync checksum every frame. `--frame-hashes
//! <path>` writes every frame's state hash and that checksum (`-` off the
//! multiplayer route), one `tick hash checksum` line per frame, untimed: two
//! hosts' files are equal exactly when their simulations stayed identical, so
//! comparing them checks cross-platform determinism frame by frame.
//!
//! Build with `cargo build --release -p vera20k-core --bin sim-bench`; timings from a debug
//! build are not meaningful.

mod sim_bench_audit;
mod sim_bench_bots;
mod sim_bench_isolation;
mod sim_bench_match;
mod sim_bench_samples;

use std::io::Write;
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use vera20k_core::assets::asset_manager::{AssetManager, MediaArchiveMode};
use vera20k_core::headless_scenario::{self, HeadlessScenario, SIM_TICK_MS, battle_session};
use vera20k_core::map::entities::EntityCategory;
use vera20k_core::map::source::load_map_ini_by_name_or_path_with_assets;
use vera20k_core::map::waypoints::skirmish_player_capacity;
use vera20k_core::rules::vera_ai::AiProfile;
use vera20k_core::sim::command::{Command, CommandEnvelope, HandOverRecord, HouseController};
use vera20k_core::sim::house_state::{BenchHandicap, HouseState};
use vera20k_core::sim::intern::InternedId;
use vera20k_core::sim::movement::PathBatchStats;
use vera20k_core::sim::replay::{LiveMinutes, ReplayLaunchInput, ReplayLog, ReplayNetworkBoundary};
use vera20k_core::sim::runtime::SimRuntime;
use vera20k_core::sim::scenario_bootstrap::MatchLaunchDescriptor;
use vera20k_core::sim::scenario_session::ScenarioGameMode;
use vera20k_core::sim::world::Simulation;
use vera20k_core::skirmish_launch::{
    AiDifficulty, LaunchCountry, LaunchTeam, NETWORK_PLAYER_SLOT_COUNT, SKIRMISH_TEAMS,
    SkirmishLaunchSession, computer_house_name,
};

use sim_bench_match::MatchScenario;
use sim_bench_samples::{Samples, nanos, percentile_rank};

/// The match scenario's progress line cadence, in ticks.
const PROGRESS_EVERY: u64 = 100;
/// The skirmish scenario's default run, ten minutes of game time.
const SKIRMISH_TICKS: u64 = 9000;
/// The battle scenario's default run: the warm-up, then a minute of game time
/// at the client's step.
const BATTLE_TICKS: u64 = BATTLE_WARMUP + 2700;
/// The battle's first contacts, before every front fights.
const BATTLE_WARMUP: u64 = 300;
/// The fewest mobile objects the benchmark's battle may hold in its measured
/// window.
const BATTLE_UNITS: usize = 20_000;
/// `--lan`'s MaxAhead: a LAN host's protocol-2 floor
/// (`net::lockstep::initial_multiplayer_max_ahead`).
const LAN_MAX_AHEAD: i32 = 10;

#[derive(Clone, Copy, PartialEq)]
enum ScenarioKind {
    March,
    Match,
    Skirmish,
    Battle,
}

struct Args {
    ra2_dir: PathBuf,
    map: String,
    scenario: ScenarioKind,
    seed: u32,
    units: usize,
    houses: Option<usize>,
    computers: Option<usize>,
    ticks: Option<NonZeroU64>,
    types: Vec<String>,
    order_spread: u64,
    return_at: Option<u64>,
    hash_every: u64,
    frame_hash_every: NonZeroU64,
    csv: Option<PathBuf>,
    serial_paths: bool,
    serial_scans: bool,
    shared_stream: bool,
    no_sleep: bool,
    sleep_check: bool,
    frame_profile: bool,
    lan: bool,
    watchers: usize,
    /// `--hand-over`: when the local house changes hands, and to whom.
    hand_overs: Vec<(u64, HouseController)>,
    /// `--original-ai`: the computer houses, from 1, that play Original AI.
    original_ai: Vec<usize>,
    /// `--fix-original-bugs`: the match plays Fix Original Gameplay Bugs.
    fix_original_bugs: bool,
    /// `--previous-vera`: the computer houses, from 1, that play VERA AI
    /// without its commander.
    previous_vera: Vec<usize>,
    /// Hard seats using the pre-split VERA commander for comparisons.
    legacy_commander: Vec<usize>,
    /// `--income-cut SEAT:PERCENT`: what each listed computer house loses of
    /// its starting credits and harvests.
    income_cut: Vec<(usize, u8)>,
    /// `--seat-vera-ai-ini SEAT:PATH`: the computer houses that read VERA AI
    /// values of their own, each with the file's text.
    seat_vera: Vec<(usize, String)>,
    /// `--bot N=FILE`: (computer seat from 1, bot file), each seat once.
    bots: Vec<(usize, PathBuf)>,
    /// `--standard-bot N`: listed bot seats use the host-selected
    /// `StandardPlayer` contract instead of the open bot contract.
    standard_bots: Vec<usize>,
    vera_tuning: Option<String>,
    /// One difficulty for all computers, or one per seat in order.
    difficulties: Vec<AiDifficulty>,
    /// `--country`: every computer house's country.
    country: Option<LaunchCountry>,
    /// `--countries`: each computer house's country, in seat order.
    countries: Vec<LaunchCountry>,
    teams: Vec<LaunchTeam>,
    frame_hashes: Option<PathBuf>,
    client_timing: bool,
    presentation_frame: bool,
    threads: Option<usize>,
    battle_units: usize,
    battle_audit: bool,
    skirmish_replay: Option<PathBuf>,
    save_checkpoint: Option<PathBuf>,
    load_checkpoint: Option<PathBuf>,
    verify_replay_seeks: Option<PathBuf>,
    settings_dir: Option<PathBuf>,
    verify_recording: bool,
    live_vrep: bool,
    keep_vrep: bool,
    /// `--ai-report-dir`: write AI analysis records and digest for a skirmish.
    ai_report_dir: Option<PathBuf>,
    /// `--ai-sample-every`: ticks between snapshot samples (default 1 second).
    ai_sample_every: Option<NonZeroU64>,
    isolation_report: Option<PathBuf>,
    prior_maps: Vec<String>,
    isolation_mode: Option<ScenarioGameMode>,
    isolation_humans: usize,
}

impl Args {
    fn tick_ms(&self) -> u32 {
        // The battle is the client's match, at the client's step.
        if self.client_timing || self.scenario == ScenarioKind::Battle {
            1000 / vera20k_core::util::fixed_math::SIM_TICK_HZ
        } else {
            SIM_TICK_MS
        }
    }
}

fn parse_args_from(mut argv: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut keep_path = None;
    let mut args = Args {
        ra2_dir: std::env::var_os("RA2_DIR")
            .map(PathBuf::from)
            .unwrap_or_default(),
        map: "Death.mmx".to_string(),
        scenario: ScenarioKind::March,
        seed: 0x5EED_0001,
        units: 20_000,
        houses: None,
        computers: None,
        ticks: None,
        types: ["E1", "E2", "MTNK", "HTNK"].map(String::from).to_vec(),
        order_spread: 30,
        return_at: None,
        hash_every: 0,
        frame_hash_every: vera20k_core::sim::replay::PLAY_HASH_INTERVAL,
        csv: None,
        serial_paths: false,
        serial_scans: false,
        shared_stream: false,
        no_sleep: false,
        sleep_check: false,
        frame_profile: false,
        lan: false,
        watchers: 0,
        hand_overs: Vec::new(),
        original_ai: Vec::new(),
        fix_original_bugs: false,
        previous_vera: Vec::new(),
        legacy_commander: Vec::new(),
        seat_vera: Vec::new(),
        bots: Vec::new(),
        standard_bots: Vec::new(),
        vera_tuning: None,
        income_cut: Vec::new(),
        difficulties: Vec::new(),
        countries: Vec::new(),
        teams: Vec::new(),
        country: None,
        frame_hashes: None,
        client_timing: false,
        presentation_frame: false,
        threads: None,
        battle_units: BATTLE_UNITS,
        battle_audit: false,
        skirmish_replay: None,
        save_checkpoint: None,
        load_checkpoint: None,
        verify_replay_seeks: None,
        settings_dir: None,
        verify_recording: false,
        live_vrep: false,
        keep_vrep: false,
        ai_report_dir: None,
        ai_sample_every: None,
        isolation_report: None,
        prior_maps: Vec::new(),
        isolation_mode: None,
        isolation_humans: 1,
    };
    let mut march_flag = None;
    while let Some(flag) = argv.next() {
        if ["--types", "--order-spread", "--return-at"].contains(&flag.as_str()) {
            march_flag.get_or_insert_with(|| flag.clone());
        }
        let mut value = || argv.next().ok_or(format!("{flag} needs a value"));
        let number = |raw: String| -> Result<u64, String> {
            raw.strip_prefix("0x")
                .map(|hex| u64::from_str_radix(hex, 16))
                .unwrap_or_else(|| raw.parse())
                .map_err(|_| format!("{flag} needs a number"))
        };
        match flag.as_str() {
            "--ra2-dir" => args.ra2_dir = PathBuf::from(value()?),
            "--map" => args.map = value()?,
            "--scenario" => {
                args.scenario = match value()?.as_str() {
                    "march" => ScenarioKind::March,
                    "match" => ScenarioKind::Match,
                    "skirmish" => ScenarioKind::Skirmish,
                    "battle" => ScenarioKind::Battle,
                    other => {
                        return Err(format!(
                            "unknown scenario {other}: march, match, skirmish or battle"
                        ));
                    }
                }
            }
            "--seed" => {
                args.seed = u32::try_from(number(value()?)?).map_err(|_| "--seed is 32-bit")?
            }
            "--units" => args.units = number(value()?)? as usize,
            "--houses" => args.houses = Some(number(value()?)? as usize),
            "--computers" => args.computers = Some(number(value()?)? as usize),
            "--ticks" => {
                args.ticks = Some(
                    NonZeroU64::new(number(value()?)?).ok_or("--ticks needs a positive number")?,
                )
            }
            "--types" => args.types = value()?.split(',').map(str::to_string).collect(),
            "--order-spread" => args.order_spread = number(value()?)?.max(1),
            "--return-at" => args.return_at = Some(number(value()?)?),
            "--hash-every" => args.hash_every = number(value()?)?,
            "--frame-hash-every" => {
                args.frame_hash_every = NonZeroU64::new(number(value()?)?)
                    .ok_or("--frame-hash-every needs a positive number")?
            }
            "--csv" => args.csv = Some(PathBuf::from(value()?)),
            "--serial-paths" => args.serial_paths = true,
            "--frame-profile" => args.frame_profile = true,
            "--lan" => args.lan = true,
            "--watchers" => args.watchers = number(value()?)? as usize,
            "--hand-over" => {
                for item in value()?.split(',') {
                    let (tick, player) = item
                        .split_once('=')
                        .ok_or("--hand-over needs TICK=PLAYER, such as 1=vera")?;
                    args.hand_overs
                        .push((number(tick.to_string())?, controller(player)?));
                }
            }
            "--fix-original-bugs" => args.fix_original_bugs = true,
            "--original-ai" => {
                for seat in value()?.split(',') {
                    match number(seat.to_string())? as usize {
                        0 => return Err("--original-ai counts computer houses from 1".into()),
                        seat => args.original_ai.push(seat),
                    }
                }
            }
            "--legacy-commander" => {
                for seat in value()?.split(',') {
                    match number(seat.to_string())? as usize {
                        0 => return Err("--legacy-commander counts computer houses from 1".into()),
                        seat => args.legacy_commander.push(seat),
                    }
                }
            }
            "--previous-vera" => {
                for seat in value()?.split(',') {
                    match number(seat.to_string())? as usize {
                        0 => return Err("--previous-vera counts computer houses from 1".into()),
                        seat => args.previous_vera.push(seat),
                    }
                }
            }
            "--income-cut" => {
                for pair in value()?.split(',') {
                    let (seat, percent) = pair
                        .split_once(':')
                        .ok_or("--income-cut needs SEAT:PERCENT, as 1:10")?;
                    let seat = number(seat.to_string())? as usize;
                    let percent = number(percent.to_string())?;
                    if seat == 0 || percent > 100 {
                        return Err("--income-cut counts seats from 1 and percents to 100".into());
                    }
                    args.income_cut.push((seat, percent as u8));
                }
            }
            // `--seat-vera-ai-ini SEAT:PATH`: that computer house reads VERA
            // AI's values from the file (a whole `vera_ai.ini`), the others
            // the built-in ones, or `--vera-ai-ini`'s.
            "--seat-vera-ai-ini" => {
                let pair = value()?;
                let (seat, path) = pair
                    .split_once(':')
                    .ok_or("--seat-vera-ai-ini needs SEAT:PATH, as 2:old.ini")?;
                let seat = number(seat.to_string())? as usize;
                if seat == 0 || args.seat_vera.iter().any(|(listed, _)| *listed == seat) {
                    return Err("--seat-vera-ai-ini counts seats from 1, each once".into());
                }
                let text = std::fs::read_to_string(path)
                    .map_err(|error| format!("--seat-vera-ai-ini {path}: {error}"))?;
                args.seat_vera.push((seat, text));
            }
            "--bot" => {
                let bot = sim_bench_bots::parse(&value()?, &args.bots)?;
                args.bots.push(bot);
            }
            "--standard-bot" => {
                let seat = number(value()?)? as usize;
                if seat == 0 {
                    return Err("--standard-bot counts computer seats from 1".into());
                }
                if args.standard_bots.contains(&seat) {
                    return Err(format!(
                        "--standard-bot {seat}: the seat already uses the standard policy"
                    ));
                }
                args.standard_bots.push(seat);
            }
            "--difficulty" => {
                args.difficulties.clear();
                for name in value()?.split(',') {
                    args.difficulties.push(match name.trim() {
                        "hard" => AiDifficulty::Hard,
                        "vera" => AiDifficulty::Vera,
                        "normal" => AiDifficulty::Normal,
                        "easy" => AiDifficulty::Easy,
                        _ => return Err("--difficulty needs hard, normal, easy or vera".into()),
                    });
                }
            }
            // A launch names its stock countries as a profile does.
            "--country" => {
                args.country = Some(
                    serde_json::from_value(serde_json::Value::String(value()?))
                        .map_err(|error| format!("--country: {error}"))?,
                )
            }
            // `--countries Russia,America`: one country per computer seat.
            "--countries" => {
                for name in value()?.split(',') {
                    args.countries.push(
                        serde_json::from_value(serde_json::Value::String(name.to_string()))
                            .map_err(|error| format!("--countries: {error}"))?,
                    );
                }
            }
            "--teams" => {
                for id in value()?.split(',') {
                    let team = id
                        .parse::<u8>()
                        .map_err(|_| "--teams needs numbers like 1,1,2,2")?;
                    args.teams.push(match team {
                        0 => LaunchTeam::None,
                        1..=SKIRMISH_TEAMS => LaunchTeam::Team(team - 1),
                        _ => return Err(format!("--teams values must be 0 to {SKIRMISH_TEAMS}")),
                    });
                }
            }
            // `--vera-ai-ini <path>`: VERA AI's values for this run, in place
            // of the built-in `vera_ai.ini` (tuning only).
            "--vera-ai-ini" => {
                let path = value()?;
                let text = std::fs::read_to_string(&path)
                    .map_err(|error| format!("--vera-ai-ini {path}: {error}"))?;
                args.vera_tuning = Some(text);
            }
            "--save-checkpoint" => args.save_checkpoint = Some(PathBuf::from(value()?)),
            "--settings-dir" => args.settings_dir = Some(PathBuf::from(value()?)),
            "--load-checkpoint" => args.load_checkpoint = Some(PathBuf::from(value()?)),
            "--verify-replay-seeks" => args.verify_replay_seeks = Some(PathBuf::from(value()?)),
            "--record-skirmish-replay" => args.skirmish_replay = Some(PathBuf::from(value()?)),
            "--verify-recording" => args.verify_recording = true,
            "--live-vrep" => args.live_vrep = true,
            "--keep-vrep" => keep_path = Some(PathBuf::from(value()?)),
            "--ai-report-dir" => args.ai_report_dir = Some(PathBuf::from(value()?)),
            "--ai-sample-every" => {
                args.ai_sample_every = Some(
                    NonZeroU64::new(number(value()?)?)
                        .ok_or("--ai-sample-every needs a positive number")?,
                )
            }
            "--frame-hashes" => args.frame_hashes = Some(PathBuf::from(value()?)),
            "--client-timing" => args.client_timing = true,
            "--serial-scans" => args.serial_scans = true,
            "--shared-stream" => args.shared_stream = true,
            "--no-sleep" => args.no_sleep = true,
            "--sleep-check" => args.sleep_check = true,
            "--presentation-frame" => args.presentation_frame = true,
            "--battle-audit" => args.battle_audit = true,
            "--battle-units" => args.battle_units = number(value()?)? as usize,
            "--threads" => {
                args.threads = Some(
                    usize::try_from(number(value()?)?)
                        .ok()
                        .filter(|&threads| threads > 0)
                        .ok_or("--threads needs a positive number")?,
                )
            }
            "--state-isolation-report" => args.isolation_report = Some(PathBuf::from(value()?)),
            "--prior-map" => args.prior_maps.push(value()?),
            "--isolation-mode" => {
                args.isolation_mode = Some(match value()?.as_str() {
                    "lan" => ScenarioGameMode::Lan,
                    "wol" => ScenarioGameMode::Wol,
                    _ => return Err("--isolation-mode needs lan or wol".into()),
                });
            }
            "--isolation-humans" => args.isolation_humans = number(value()?)? as usize,
            other => return Err(format!("unrecognised argument {other}")),
        }
    }
    if let Some(path) = keep_path {
        if args.skirmish_replay.is_some()
            || args.live_vrep
            || args.verify_recording
            || args.watchers == 0
            || args.serial_paths
            || args.serial_scans
            || args.shared_stream
            || args.no_sleep
            || args.sleep_check
            || args.client_timing
        {
            return Err(
                "--keep-vrep needs a standard watched match without other recording options".into(),
            );
        }
        if [
            args.csv.as_ref(),
            args.frame_hashes.as_ref(),
            args.ai_report_dir.as_ref(),
        ]
        .contains(&Some(&path))
        {
            return Err("--keep-vrep needs a separate file from benchmark reports".into());
        }
        args.keep_vrep = true;
        args.live_vrep = true;
        args.skirmish_replay = Some(path);
    }
    if args.frame_profile && !cfg!(feature = "telemetry") {
        return Err("--frame-profile needs a build with --features telemetry".to_string());
    }
    if args.ra2_dir.as_os_str().is_empty() {
        return Err("--ra2-dir (or RA2_DIR) must name the retail install".to_string());
    }
    if args.houses.is_some_and(|houses| houses < 2) || args.types.is_empty() {
        return Err("need at least two houses and one unit type".to_string());
    }
    if args.watchers > 0 {
        if args.scenario != ScenarioKind::Skirmish {
            return Err("--watchers is a skirmish option".to_string());
        }
        // Observers exist only in a network game.
        args.lan = true;
    }
    let overrides = !args.original_ai.is_empty()
        || !args.previous_vera.is_empty()
        || !args.legacy_commander.is_empty()
        || !args.income_cut.is_empty()
        || args.vera_tuning.is_some()
        || !args.seat_vera.is_empty();
    for &seat in &args.standard_bots {
        if !args.bots.iter().any(|(bot, _)| *bot == seat) {
            return Err(format!("--standard-bot {seat}: the seat has no --bot"));
        }
    }
    let seats_ai = overrides
        || !args.teams.is_empty()
        || (!args.difficulties.is_empty() && args.scenario != ScenarioKind::Battle)
        || args.country.is_some()
        || !args.countries.is_empty()
        || !args.bots.is_empty()
        || !args.standard_bots.is_empty()
        || args.fix_original_bugs;
    if seats_ai && args.scenario != ScenarioKind::Skirmish {
        return Err(
            "--original-ai, --previous-vera, --legacy-commander, --income-cut, --seat-vera-ai-ini, --country, --teams, --bot, --standard-bot and --fix-original-bugs are skirmish options. --difficulty needs skirmish or battle"
                .to_string(),
        );
    }
    if !args.hand_overs.is_empty()
        && (args.scenario != ScenarioKind::Skirmish
            || args.lan
            || args.watchers > 0
            || args.load_checkpoint.is_some())
    {
        return Err("--hand-over plays an unwatched offline skirmish from its start".to_string());
    }
    if args.fix_original_bugs && (args.watchers > 0 || args.skirmish_replay.is_some()) {
        return Err(
            "--fix-original-bugs plays only an unwatched skirmish without --record-skirmish-replay"
                .to_string(),
        );
    }
    let marched = args.scenario == ScenarioKind::March;
    if marched && args.computers.is_some() && args.isolation_report.is_none() {
        return Err("--computers is a match, skirmish and battle option".to_string());
    }
    if args.battle_audit && args.scenario != ScenarioKind::Battle {
        return Err("--battle-audit needs --scenario battle".into());
    }
    if args.scenario == ScenarioKind::Battle && args.houses.is_some() {
        return Err("the battle seats every start: --computers sets how many".to_string());
    }
    if !marched && let Some(flag) = march_flag {
        return Err(format!("{flag} is a march option"));
    }
    if args.isolation_report.is_none()
        && (!args.prior_maps.is_empty()
            || args.isolation_mode.is_some()
            || args.isolation_humans != 1)
    {
        return Err("state-isolation options need --state-isolation-report".into());
    }
    if args.isolation_report.is_some() && !args.bots.is_empty() {
        return Err("--state-isolation-report seats no --bot".into());
    }
    if args.verify_replay_seeks.is_some()
        && (args.skirmish_replay.is_some()
            || args.isolation_report.is_some()
            || seats_ai
            || args.lan
            || args.battle_audit)
    {
        return Err("verify seeks uses the source replay's recorded settings".into());
    }
    if (args.save_checkpoint.is_some() || args.load_checkpoint.is_some())
        && (args.skirmish_replay.is_none()
            || args.lan
            || args.watchers != 0
            || (args.load_checkpoint.is_some() && seats_ai))
    {
        return Err(
            "checkpoints require an offline --record-skirmish-replay and retain the recorded bots"
                .into(),
        );
    }
    let packed = args.skirmish_replay.as_deref().is_some_and(|path| {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("vrep"))
    });
    if packed && !args.live_vrep {
        return Err("a .vrep recording needs --live-vrep, or use a .json path".into());
    }
    if args.live_vrep
        && (!packed || args.save_checkpoint.is_some() || args.load_checkpoint.is_some())
    {
        return Err(
            "--live-vrep needs --record-skirmish-replay <new.vrep> without checkpoints".into(),
        );
    }
    if args.verify_recording && args.skirmish_replay.is_none() {
        return Err("--verify-recording needs --record-skirmish-replay".into());
    }
    if args.skirmish_replay.is_some()
        && (args.scenario != ScenarioKind::Skirmish
            || args.isolation_report.is_some()
            || (args.lan && args.watchers == 0)
            || args.ticks.is_none())
    {
        return Err(
            "--record-skirmish-replay needs --scenario skirmish and --ticks, offline or with --watchers".into(),
        );
    }
    // A replay records the roster's seats, not which of them play Original AI.
    if args.skirmish_replay.is_some() && overrides {
        return Err("--record-skirmish-replay records the roster's own computer seats".into());
    }
    if args.ai_report_dir.is_some() {
        if args.scenario != ScenarioKind::Skirmish {
            return Err("--ai-report-dir is a skirmish option".into());
        }
        if args.skirmish_replay.is_some() && !args.keep_vrep {
            return Err("--ai-report-dir cannot be combined with --record-skirmish-replay".into());
        }
        if args.isolation_report.is_some() {
            return Err("--ai-report-dir cannot be combined with --state-isolation-report".into());
        }
    } else if args.ai_sample_every.is_some() {
        return Err("--ai-sample-every needs --ai-report-dir".into());
    }
    Ok(args)
}

/// `--computers`, by default the most the offline Skirmish shell admits on the
/// map: it refuses more players than the map's capacity (`MapCapacityExceeded`,
/// `TXT_SCENARIO_TOO_SMALL`). More would seat houses the map has no start
/// for. A map's `[Basic] MaxPlayers` (9 to 120) raises it past the eight
/// retail starts, up to 119 computer houses beside the local one.
fn seated_computers(args: &Args) -> Result<usize, String> {
    let assets =
        AssetManager::new(&args.ra2_dir, MediaArchiveMode::STOCK_DIGITAL).map_err(|error| {
            format!(
                "open retail MIX archives in {}: {error}",
                args.ra2_dir.display()
            )
        })?;
    let map = load_map_ini_by_name_or_path_with_assets(&args.ra2_dir, &args.map, &assets)
        .map_err(|error| format!("read map {}: {error}", args.map))?;
    let cap = if args.lan {
        NETWORK_PLAYER_SLOT_COUNT.saturating_sub(args.watchers.max(1))
    } else {
        sim_bench_match::COMPUTERS
    };
    // A watcher shares a player's start (`native_assign_launch_starts`), so
    // with watchers every start seats a computer.
    let local_start = i32::from(args.watchers == 0);
    let most = usize::try_from(skirmish_player_capacity(&map.ini) - local_start)
        .unwrap_or(0)
        .min(cap);
    match args.computers {
        Some(computers) if computers > most => Err(format!(
            "{} admits at most {most} computer houses beside the local one",
            args.map
        )),
        computers => Ok(computers.unwrap_or(most)),
    }
}

/// Every map cell of the live terrain, in (rx, ry) order.
fn map_cells(runtime: &SimRuntime) -> Vec<(u16, u16)> {
    let mut cells: Vec<(u16, u16)> = runtime
        .simulation
        .resolved_terrain()
        .iter()
        .flat_map(|terrain| terrain.iter().map(|cell| (cell.rx, cell.ry)))
        .collect();
    cells.sort_unstable();
    cells
}

/// Home cells on a ring around the map centre, in screen-aligned (rx - ry,
/// rx + ry) space so the ring follows the isometric diamond.
fn home_cells(cells: &[(u16, u16)], houses: usize) -> Vec<(u16, u16)> {
    let (mut u_min, mut u_max, mut v_min, mut v_max) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    for &(rx, ry) in cells {
        let (u, v) = (i32::from(rx) - i32::from(ry), i32::from(rx) + i32::from(ry));
        u_min = u_min.min(u);
        u_max = u_max.max(u);
        v_min = v_min.min(v);
        v_max = v_max.max(v);
    }
    let (u_mid, v_mid) = (
        f64::from(u_min + u_max) / 2.0,
        f64::from(v_min + v_max) / 2.0,
    );
    let (u_radius, v_radius) = (
        f64::from(u_max - u_min) * 0.36,
        f64::from(v_max - v_min) * 0.36,
    );
    (0..houses)
        .map(|index| {
            // libm's trigonometry, so every platform rounds to the same homes.
            let angle = std::f64::consts::TAU * index as f64 / houses as f64;
            let u = u_mid + u_radius * libm::cos(angle);
            let v = v_mid + v_radius * libm::sin(angle);
            let rx = ((v + u) / 2.0).round().max(0.0) as u16;
            let ry = ((v - u) / 2.0).round().max(0.0) as u16;
            (rx, ry)
        })
        .collect()
}

struct Spawned {
    id: u64,
    house: usize,
    offset: (i32, i32),
}

fn spawn_armies(
    runtime: &mut SimRuntime,
    args: &Args,
    owners: &[String],
    homes: &[(u16, u16)],
) -> Vec<Spawned> {
    let cells = map_cells(runtime);
    let per_house = args.units / owners.len();
    let mut spawned = Vec::with_capacity(args.units);
    for (house, (owner, &home)) in owners.iter().zip(homes).enumerate() {
        let quota = per_house + usize::from(house < args.units % owners.len());
        // Nearest cells first; ties broken by cell so the order is total.
        let mut ring: Vec<(i32, (u16, u16))> = cells
            .iter()
            .map(|&(rx, ry)| {
                let (dx, dy) = (
                    i32::from(rx) - i32::from(home.0),
                    i32::from(ry) - i32::from(home.1),
                );
                (dx * dx + dy * dy, (rx, ry))
            })
            .collect();
        ring.sort_unstable();
        let mut placed = 0;
        for (_, (rx, ry)) in ring {
            if placed == quota {
                break;
            }
            let type_id = &args.types[placed % args.types.len()];
            let SimRuntime {
                simulation,
                resources,
            } = &mut *runtime;
            if let Some(id) = simulation.spawn_object_with_map_overlays(
                type_id,
                owner,
                rx,
                ry,
                0,
                &resources.rules,
            ) {
                spawned.push(Spawned {
                    id,
                    house,
                    offset: (
                        i32::from(rx) - i32::from(home.0),
                        i32::from(ry) - i32::from(home.1),
                    ),
                });
                placed += 1;
            }
        }
        if placed < quota {
            eprintln!("house {owner}: placed {placed} of {quota} (map full)");
        }
    }
    spawned
}

/// The march scenario's houses and armies, and every frame's commands.
fn march(
    scenario: &mut HeadlessScenario,
    args: &Args,
    houses: usize,
) -> (usize, Vec<Vec<CommandEnvelope>>) {
    // The local player owns no buildings either. Its defeat would stop the march.
    let simulation = &mut scenario.runtime.simulation;
    if let Some(local) = simulation.session().current_house() {
        simulation.make_house_multiplay_passive(local);
    }
    let owners: Vec<String> = (0..houses).map(|i| format!("Bench{i:02}")).collect();
    let owner_ids: Vec<InternedId> = owners
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let countries = &sim_bench_match::HUMAN_COUNTRIES;
            let id = scenario.add_human_house(name, countries[index % countries.len()]);
            // No house owns a building, so exempt every house from the defeat
            // scan; objects still fight because only same-house pairs are allied.
            scenario.runtime.simulation.make_house_multiplay_passive(id);
            id
        })
        .collect();
    let grid = scenario.map.header.cell_grid();
    let runtime = &mut scenario.runtime;
    let homes = home_cells(&map_cells(runtime), houses);
    let spawned = spawn_armies(runtime, args, &owners, &homes);
    runtime
        .simulation
        .resolve_type_handles(&runtime.resources.rules);

    // Each army marches in formation to the opposite house's home, and with
    // --return-at later marches back to its own.
    let first_tick = runtime.simulation.session().tick() + 1;
    let mut orders: Vec<Vec<CommandEnvelope>> = Vec::new();
    let waves = [(0, houses / 2)]
        .into_iter()
        .chain(args.return_at.map(|at| (at, 0)));
    for (start, house_shift) in waves {
        for (index, unit) in spawned.iter().enumerate() {
            let target_home = homes[(unit.house + house_shift) % houses];
            let slot = start + index as u64 % args.order_spread;
            if orders.len() <= slot as usize {
                orders.resize(slot as usize + 1, Vec::new());
            }
            let (x, y) = sim_bench_match::offset_cell(target_home, unit.offset, grid);
            orders[slot as usize].push(CommandEnvelope::new(
                owner_ids[unit.house],
                first_tick + slot,
                Command::AttackMove {
                    entity_id: unit.id,
                    target: None,
                    destination: Some(vera20k_core::sim::combat::TargetKind::Cell(x, y)),
                },
            ));
        }
    }
    (spawned.len(), orders)
}

enum Plan {
    March(Vec<Vec<CommandEnvelope>>),
    Match(MatchScenario),
    /// The local house's orders ([`hand_overs`]), sent on the first frame.
    Skirmish(Vec<CommandEnvelope>),
    Battle(Battle),
}

/// The battle scenario's watch over its own workload: the mobile objects
/// alive at the last progress line, and what the windows since the warm-up
/// held.
#[derive(Default)]
struct Battle {
    audit: Option<Box<sim_bench_audit::BattleAudit>>,
    /// The mobile objects' ids at the last progress line, ascending.
    mobile: Vec<u64>,
    /// `Simulation::next_stable_object_id` at the last progress line.
    next_id: u64,
    /// The fewest mobile objects a measured window ended with.
    fewest: Option<usize>,
    /// The measured windows' losses and objects made.
    lost: usize,
    made: u64,
    /// A measured window that lost no mobile object.
    quiet_window: Option<u64>,
    /// `--battle-units`: the fewest mobile objects a measured window may end
    /// with.
    floor: usize,
}

/// The ids of the mobile objects on the map, ascending.
fn mobile_ids(runtime: &SimRuntime) -> Vec<u64> {
    sim_bench_audit::live_mobile(runtime)
        .map(|(id, _, _)| id)
        .collect()
}

impl Battle {
    fn start(runtime: &SimRuntime, floor: usize) -> Self {
        Self {
            mobile: mobile_ids(runtime),
            next_id: runtime.simulation.next_stable_object_id(),
            floor,
            ..Self::default()
        }
    }

    /// One progress line's worth: what changed since the last one. `tick`
    /// counts the completed frames.
    fn progress(&mut self, runtime: &SimRuntime, tick: u64) -> String {
        let mobile = mobile_ids(runtime);
        // Both lists ascend, as the store does.
        let lost = self
            .mobile
            .iter()
            .filter(|id| mobile.binary_search(id).is_err())
            .count();
        let new = mobile
            .iter()
            .filter(|id| self.mobile.binary_search(id).is_err())
            .count();
        let next_id = runtime.simulation.next_stable_object_id();
        let made = next_id - self.next_id;
        if tick > BATTLE_WARMUP {
            self.fewest = Some(
                self.fewest
                    .map_or(mobile.len(), |few| few.min(mobile.len())),
            );
            self.lost += lost;
            self.made += made;
            if lost == 0 {
                self.quiet_window.get_or_insert(tick);
            }
        }
        let line = format!(
            "mobile={} lost={lost} new={new} objects_made={made} shots_live={} live_objects={}",
            mobile.len(),
            runtime.simulation.projectiles().len(),
            runtime.simulation.entities().len(),
        );
        self.mobile = mobile;
        self.next_id = next_id;
        line
    }

    /// Whether the measured windows were the battle the benchmark names.
    fn verdict(&self) -> Result<(), String> {
        if let Some(tick) = self.quiet_window {
            return Err(format!(
                "the battle stopped: no mobile object was lost in the {PROGRESS_EVERY} ticks before tick {tick}"
            ));
        }
        match self.fewest {
            Some(fewest) if fewest < self.floor => Err(format!(
                "the battle shrank to {fewest} mobile objects, under {}",
                self.floor
            )),
            _ => Ok(()),
        }
    }
}

/// Measurements through the last completed frame. Timing columns use
/// nanoseconds. A missing CPU time or multiplayer checksum uses u64::MAX.
#[derive(Default)]
struct Measured {
    /// Wall time and main thread CPU time.
    times: Samples<2>,
    /// Tick, periodic state hash and time spent hashing.
    hashes: Samples<3>,
    /// Optional state hash and multiplayer checksum, one per tick.
    frame_records: Samples<2>,
    /// The process's CPU time inside the frames after the warm-up, over
    /// every thread.
    window_cpu: Option<Duration>,
}

impl Measured {
    fn prepare(&mut self, periodic: bool, every_frame: bool) -> std::io::Result<()> {
        self.times.prepare()?;
        if periodic {
            self.hashes.prepare()?;
        }
        if every_frame {
            self.frame_records.prepare()?;
        }
        Ok(())
    }
}

/// The benchmark's frames: each frame's commands and progress are untimed,
/// its advance is timed.
trait Frames {
    fn commands(&mut self, tick: u64) -> Vec<CommandEnvelope>;
    /// The frame's multiplayer sync checksum, on the multiplayer route.
    fn advance(&mut self, commands: &[CommandEnvelope]) -> Result<Option<u32>, String>;
    fn state_hash(&self) -> u64;
    /// After each completed frame, with elapsed time in this progress window.
    fn completed(&mut self, tick: u64, recent: Duration);
    /// Whether the run ends before its last tick.
    fn finished(&self) -> bool {
        false
    }
}

/// A watched match has the same network boundary as an authored recording.
struct LiveCapture {
    log: ReplayLog,
    map: Vec<u8>,
    minutes: LiveMinutes,
    network: ReplayNetworkBoundary,
    finalized: bool,
}

impl LiveCapture {
    fn start(
        args: &Args,
        scene: &mut HeadlessScenario,
        input: ReplayLaunchInput<'_>,
    ) -> Result<Self, String> {
        if let Some(output) = &args.skirmish_replay
            && output.exists()
        {
            return Err(format!("{} already exists", output.display()));
        }
        let assets = AssetManager::new(&args.ra2_dir, MediaArchiveMode::STOCK_DIGITAL)
            .map_err(|e| e.to_string())?;
        let map = vera20k_core::map::source::map_bytes(&scene.source, &assets)
            .map_err(|e| e.to_string())?;
        scene
            .runtime
            .simulation
            .begin_action_recording()
            .map_err(|e| e.to_string())?;
        let log =
            headless_scenario::begin_authored_match(scene, input).map_err(|e| e.to_string())?;
        log.check_packs(&map).map_err(|e| e.to_string())?;
        Ok(Self {
            log,
            map,
            minutes: LiveMinutes::start().map_err(|e| e.to_string())?,
            network: ReplayNetworkBoundary {
                checksum: Default::default(),
                every_frame_network: true,
            },
            finalized: false,
        })
    }

    fn advance(
        &mut self,
        runtime: &mut SimRuntime,
        commands: &[CommandEnvelope],
    ) -> Result<Option<u32>, String> {
        use vera20k_core::sim::world::{FrameEffects, TickLane};
        self.minutes
            .before_frame(&self.log, &mut runtime.simulation, &self.network.checksum);
        let mut frame = runtime
            .advance_frame(
                commands,
                SIM_TICK_MS,
                TickLane::Ordinary,
                &mut FrameEffects::empty().with_network_commands(&mut self.network),
            )
            .map_err(|e| e.to_string())?;
        self.finalized = self
            .log
            .record_completed_frame(&mut frame)
            .map_err(|e| e.to_string())?;
        Ok(frame
            .multiplayer_checksum
            .and_then(|sync| sync.checksum.ok())
            .map(|frame| frame.value))
    }
}

fn save_archive(
    log: &ReplayLog,
    map: &[u8],
    minutes: LiveMinutes,
    output: &std::path::Path,
) -> Result<(), String> {
    let start = Instant::now();
    log.write_match(map, Some(minutes), output)
        .map_err(|e| format!("write replay {}: {e:#}", output.display()))?;
    println!(
        "live_vrep {} records packed in {:?}",
        log.ticks.len(),
        start.elapsed()
    );
    Ok(())
}

struct Bench<'a> {
    capture: Option<&'a mut LiveCapture>,
    runtime: &'a mut SimRuntime,
    plan: &'a mut Plan,
    tick_ms: u32,
    /// `--presentation-frame`: whether each frame keeps a copy of the world.
    keep_frame: bool,
    frame: Option<SimRuntime>,
    /// Total presentation copy time after the warm-up.
    copy_total: Duration,
    copy_warmup: u64,
    paths: PathTotals,
    /// `--watchers`: the match's defeats and decision, reported as they happen.
    watch: Option<Watch>,
    /// `--bot`: the bot seats, watched after every frame.
    bots: Option<sim_bench_bots::BotWatch>,
    /// `--ai-report-dir`: structured AI match record and digest.
    ai_recorder: Option<vera20k_core::headless_scenario::ai_report::AiMatchRecorder>,
}

/// The Houses already reported defeated, and whether the match is decided.
#[derive(Default)]
struct Watch {
    defeated: Vec<InternedId>,
    decided: bool,
}

impl Watch {
    fn report(&mut self, runtime: &SimRuntime, tick: u64) {
        let sim = &runtime.simulation;
        for &owner in sim.houses().order() {
            let Some(house) = sim.houses().get(&owner) else {
                continue;
            };
            if house.is_defeated() && !self.defeated.contains(&owner) {
                self.defeated.push(owner);
                println!(
                    "tick={tick} defeated {} ({})",
                    sim.house_display_name(owner),
                    house_kind(sim, owner, house)
                );
            }
        }
        if !self.decided && sim.network_match_winners().is_some() {
            self.decided = true;
            let left: Vec<_> = sim
                .houses()
                .order()
                .iter()
                .filter(|owner| {
                    sim.houses()
                        .get(owner)
                        .is_some_and(|house| !house.is_defeated() && !house.multiplay_passive())
                })
                .filter_map(|owner| {
                    let house = sim.houses().get(owner)?;
                    Some(format!(
                        "{} ({})",
                        sim.house_display_name(*owner),
                        house_kind(sim, *owner, house)
                    ))
                })
                .collect();
            println!("tick={tick} match decided, left: {}", left.join(", "));
        }
    }
}

/// `--watchers`' launch: `watchers` observing humans in the first rows, then
/// the computer houses, as VERA's room seats a match where only AI play.
fn watched_session(
    map: &str,
    computers: usize,
    watchers: usize,
) -> Result<SkirmishLaunchSession, String> {
    if watchers + computers > NETWORK_PLAYER_SLOT_COUNT || computers < 2 {
        return Err(format!(
            "--watchers needs two computer houses or more and at most {NETWORK_PLAYER_SLOT_COUNT} rows in all"
        ));
    }
    let mut session = battle_session(map, &sim_bench_match::COMPUTER_ROSTER[..computers]);
    let template = session.humans[0].clone();
    session.humans = (0..watchers)
        .map(|row| {
            let mut human = template.clone();
            human.name = format!("Watcher{row}");
            human.raw_slot_index = Some(row as u8);
            human.set_observer(true);
            human.slot.color_index = 8;
            human
        })
        .collect();
    for computer in &mut session.opponents {
        computer.raw_slot_index += watchers as u8 - 1;
    }
    Ok(session)
}

/// A House in the watch lines: a watcher, or a computer and the AI it plays.
/// A bot's house (`--bot`) is "computer, bot" while the bot holds any of its
/// domains, then its native AI's kind with ", bot seat".
fn house_kind(sim: &Simulation, owner: InternedId, house: &HouseState) -> String {
    let native = native_house_kind(house);
    let claims = sim.ext_modules().claims();
    match sim.houses().index_of(owner) {
        Some(index) if claims.is_bot_house(index) && claims.mask(index) != 0 => {
            "computer, bot".to_owned()
        }
        Some(index) if claims.is_bot_house(index) => format!("{native}, bot seat"),
        _ => native.to_owned(),
    }
}

/// A House's kind by its own AI: a watcher, or a computer and its AI.
fn native_house_kind(house: &HouseState) -> &'static str {
    match (house.is_human(), house.ai_profile()) {
        (true, _) => "watcher",
        (false, AiProfile::Vera | AiProfile::Adaptive) if house.bench_handicap().no_commander => {
            "computer, previous VERA AI"
        }
        (false, AiProfile::Vera | AiProfile::Adaptive) if house.bench_handicap().vera_seat > 0 => {
            "computer, seat VERA AI"
        }
        (false, AiProfile::Vera) if house.plays_commander() => "computer, legacy VERA commander",
        (false, AiProfile::Vera) => "computer, standard",
        (false, AiProfile::Adaptive) => "computer, VERA AI",
        (false, AiProfile::Original) => "computer, Original AI",
    }
}

/// A seat-specific tuning file must reach a VERA controller. Check the
/// actual house after map and mod rules have selected its AI.
fn seat_tuning_index(args: &Args, seat: usize, profile: AiProfile) -> Result<u8, String> {
    let Some(index) = args
        .seat_vera
        .iter()
        .position(|(number, _)| *number == seat)
    else {
        return Ok(0);
    };
    if profile == AiProfile::Original {
        return Err(format!(
            "--seat-vera-ai-ini cannot tune Original AI on seat {seat}. Choose vera or use --legacy-commander {seat} with hard, and check the map's VeraAI setting."
        ));
    }
    // Installed seat overrides are numbered from one.
    Ok((index + 1) as u8)
}

/// `--previous-vera`, `--income-cut` and `--seat-vera-ai-ini` put on the
/// computer houses, counted from 1 in `Computer<n>` order.
fn handicap_computers(
    simulation: &mut Simulation,
    args: &Args,
    rules: &vera20k_core::rules::ruleset::RuleSet,
) -> Result<(), String> {
    let texts: Vec<String> = args
        .seat_vera
        .iter()
        .map(|(_, text)| text.clone())
        .collect();
    vera20k_core::rules::vera_ai::set_seat_overrides(&texts);
    let seats = args
        .previous_vera
        .iter()
        .chain(args.income_cut.iter().map(|(seat, _)| seat))
        .chain(args.seat_vera.iter().map(|(seat, _)| seat))
        .copied()
        .collect::<std::collections::BTreeSet<usize>>();
    for seat in seats {
        let name = computer_house_name(seat - 1);
        let owner = simulation
            .houses()
            .order()
            .iter()
            .copied()
            .find(|&owner| simulation.resolve(owner) == name)
            .ok_or(format!("seat {seat}: the match seats no {name}"))?;
        let handicap = BenchHandicap {
            no_commander: args.previous_vera.contains(&seat),
            income_cut: args
                .income_cut
                .iter()
                .find(|(cut_seat, _)| *cut_seat == seat)
                .map_or(0, |(_, percent)| *percent),
            vera_seat: seat_tuning_index(args, seat, simulation.houses()[&owner].ai_profile())?,
        };
        simulation.handicap_house_for_bench(owner, handicap, rules);
    }
    Ok(())
}

/// Who `--hand-over` names: a computer at one of the lobby's levels, or the
/// house's player.
fn controller(name: &str) -> Result<HouseController, String> {
    let level = match name {
        "player" => return Ok(HouseController::Player),
        "easy" => AiDifficulty::Easy,
        "normal" => AiDifficulty::Normal,
        "hard" => AiDifficulty::Hard,
        "vera" => AiDifficulty::Vera,
        _ => {
            return Err(format!(
                "--hand-over: {name} is no easy, normal, hard, vera or player"
            ));
        }
    };
    Ok(HouseController::Computer {
        level: level.seat_code() as u8,
    })
}

/// The orders `--hand-over` has the launch's local house give, in the bytes the
/// game sends, each due on its tick.
fn hand_overs(
    simulation: &Simulation,
    changes: &[(u64, HouseController)],
) -> Result<Vec<CommandEnvelope>, String> {
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let session = simulation.session();
    let index = session
        .current_house()
        .and_then(|house| simulation.houses().index_of(house))
        .ok_or("--hand-over: the match has no local house")?;
    let order = |&(tick, controller): &(u64, HouseController)| {
        let wait = tick.saturating_sub(session.tick() + 1);
        let record = HandOverRecord {
            house_id: index as i8,
            frame: session.binary_frame().wrapping_add(wait as u32) as i32,
            house_index: index as i32,
            controller,
        };
        let record = record.encode().ok_or("--hand-over: no such order")?;
        Ok(CommandEnvelope::synchronized(record, tick))
    };
    changes.iter().map(order).collect()
}

/// `--original-ai`, `--difficulty` and `--country` applied to the launch's
/// computer seats, in `Computer<n>` order.
fn seat_computers(
    mut session: SkirmishLaunchSession,
    args: &Args,
) -> Result<SkirmishLaunchSession, String> {
    if args.difficulties.len() > 1 && args.difficulties.len() != session.opponents.len() {
        return Err("--difficulty needs one entry for all computers or one per computer".into());
    }
    if !args.teams.is_empty() && args.teams.len() != session.opponents.len() {
        return Err("--teams needs one entry per computer".into());
    }
    for &seat in &args.original_ai {
        let computer = session.opponents.get(seat - 1).ok_or(format!(
            "--original-ai {seat}: the match seats {} computer houses",
            session.opponents.len()
        ))?;
        session.original_ai_slots.push(computer.raw_slot_index);
    }
    for &seat in &args.previous_vera {
        let computer = session
            .opponents
            .get(seat - 1)
            .ok_or_else(|| format!("--previous-vera: no computer seat {seat}"))?;
        session.previous_vera_slots.push(computer.raw_slot_index);
    }
    for (seat, computer) in session.opponents.iter_mut().enumerate() {
        if let Some(&team) = args.teams.get(seat) {
            computer.team = team;
        }
        match args.difficulties.as_slice() {
            [] => {}
            [all] => computer.difficulty = *all,
            seats => computer.difficulty = seats[seat],
        }
        if let Some(country) = args.countries.get(seat).copied().or(args.country) {
            computer.country = country;
            computer.country_random = false;
        }
    }
    for &seat in &args.legacy_commander {
        let computer = session
            .opponents
            .get(seat - 1)
            .ok_or_else(|| format!("--legacy-commander: no computer seat {seat}"))?;
        if computer.difficulty != AiDifficulty::Hard
            || args.original_ai.contains(&seat)
            || args.previous_vera.contains(&seat)
        {
            return Err("--legacy-commander needs a Hard seat without another AI override".into());
        }
        session.legacy_commander_slots.push(computer.raw_slot_index);
    }
    Ok(session)
}

fn skirmish_session(args: &Args, computers: usize) -> Result<SkirmishLaunchSession, String> {
    let session = if args.watchers > 0 {
        watched_session(&args.map, computers, args.watchers)?
    } else {
        battle_session(&args.map, &sim_bench_match::COMPUTER_ROSTER[..computers])
    };
    let mut session = seat_computers(session, args)?;
    sim_bench_bots::seat(&mut session, &args.bots, &args.standard_bots)?;
    Ok(session)
}

fn load_skirmish(args: &Args, session: SkirmishLaunchSession) -> Result<HeadlessScenario, String> {
    let mut launch = MatchLaunchDescriptor::from_resolved(session)
        .map_err(|error| format!("resolve Battle launch: {error}"))?;
    if args.watchers > 0 {
        let mut scenario = headless_scenario::load_with_launch_and_ini(
            &args.ra2_dir,
            &args.map,
            args.seed,
            launch,
            &Default::default(),
            ScenarioGameMode::Lan,
            None,
            None,
        )?;
        // Record the same admitted timing as the watched match. A house
        // that wins during the recording needs it for the result timer.
        scenario
            .runtime
            .simulation
            .install_network_timing(LAN_MAX_AHEAD);
        return Ok(scenario);
    }
    if args.fix_original_bugs {
        let mut rules = vera20k_core::rules::personal_rules::PersonalRules::default();
        rules.set_fix_original_bugs(true);
        launch.set_personal_rules(rules);
    }
    headless_scenario::load_with_launch(&args.ra2_dir, &args.map, args.seed, launch)
}

/// One line per computer house at the end of a skirmish: its AI, whether it
/// was defeated, what it has on the map and what it built and lost.
fn print_computer_houses(runtime: &SimRuntime, computers: usize) {
    let sim = &runtime.simulation;
    let names: Vec<String> = (0..computers).map(computer_house_name).collect();
    let houses: Vec<InternedId> = sim
        .houses()
        .in_order()
        .filter(|house| {
            house.stand_in().is_some() || names.iter().any(|name| name == sim.resolve(house.name()))
        })
        .map(|house| house.name())
        .collect();
    // Buildings, then other objects, on the map for each house, and where
    // its buildings stand.
    let mut counts = vec![(0usize, 0usize); houses.len()];
    let mut standing: Vec<Vec<String>> = vec![Vec::new(); houses.len()];
    for (_, entity, hot) in sim.entities().iter_with_hot() {
        let Some(index) = houses.iter().position(|&owner| owner == entity.owner()) else {
            continue;
        };
        if hot.is_alive() && !hot.status().in_limbo() {
            match entity.category() {
                EntityCategory::Structure => {
                    counts[index].0 += 1;
                    standing[index].push(format!(
                        "{}@{},{}",
                        sim.resolve(entity.type_ref()),
                        entity.position.rx(),
                        entity.position.ry()
                    ));
                }
                _ => counts[index].1 += 1,
            }
        }
    }
    for ((&owner, (buildings, objects)), standing) in houses.iter().zip(counts).zip(standing) {
        let Some(house) = sim.houses().get(&owner) else {
            continue;
        };
        let stats = house.stats();
        println!(
            "computer {} ({}) defeated={} buildings={buildings} objects={objects} credits={} spent={} built={} units_lost={} buildings_lost={}",
            sim.house_display_name(owner),
            house_kind(sim, owner, house),
            house.is_defeated(),
            house.economy().credits(),
            house.economy().spent_credits(),
            stats.built(),
            stats.units_lost(),
            stats.buildings_lost(),
        );
        // The last few buildings, for a match that is not decided.
        if (1..=6).contains(&buildings) {
            println!(
                "computer {} buildings left: {}",
                sim.house_display_name(owner),
                standing.join(" ")
            );
        }
    }
}

/// The path batch's passes summed over the completed frames; no passes while
/// the simulation searches serially.
#[derive(Clone, Copy, Default)]
struct PathTotals {
    passes: u64,
    waiting: u64,
    answered: u64,
    left_out: u64,
    /// Passes that left any registration for a later one.
    left_out_passes: u64,
    peak_left_out: u32,
    /// Re-paths stopped at their limit with no route.
    capped: u64,
    /// Bounded searches that answered with a partial corridor route.
    partial: u64,
    /// Fresh searches stopped with no route and handed back to the Foot.
    handed_back: u64,
    steps: u64,
    /// The most cells one pass's searches expanded, and one search.
    peak_steps: u64,
    peak_search: u64,
    urgency2_steps: u64,
    urgency1_steps: u64,
    peak_pass_ms: f64,
}

impl PathTotals {
    fn add(&mut self, pass: PathBatchStats) {
        self.passes += 1;
        self.waiting += u64::from(pass.waiting);
        self.answered += u64::from(pass.answered);
        self.left_out += u64::from(pass.left_out);
        self.left_out_passes += u64::from(pass.left_out > 0);
        self.peak_left_out = self.peak_left_out.max(pass.left_out);
        self.capped += u64::from(pass.capped);
        self.partial += u64::from(pass.partial);
        self.handed_back += u64::from(pass.handed_back);
        self.steps += pass.steps;
        self.peak_steps = self.peak_steps.max(pass.steps);
        self.peak_search = self.peak_search.max(pass.largest_search);
        self.urgency2_steps += pass.urgency2_steps;
        self.urgency1_steps += pass.urgency1_steps;
        self.peak_pass_ms = self.peak_pass_ms.max(pass.last_ms);
    }
}

impl Frames for Bench<'_> {
    fn commands(&mut self, tick: u64) -> Vec<CommandEnvelope> {
        if let Some(recorder) = self.ai_recorder.as_mut() {
            recorder.begin_tick(tick + 1);
        }
        match &mut *self.plan {
            Plan::March(orders) => orders.get(tick as usize).cloned().unwrap_or_default(),
            Plan::Match(script) => script.orders(self.runtime, tick),
            Plan::Skirmish(orders) => std::mem::take(orders),
            Plan::Battle(_) => Vec::new(),
        }
    }

    fn advance(&mut self, commands: &[CommandEnvelope]) -> Result<Option<u32>, String> {
        let checksum = if let Some(capture) = self.capture.as_mut() {
            capture.advance(self.runtime, commands)?
        } else {
            self.runtime
                .advance_frame_for_tooling(commands, self.tick_ms)
                .map_err(|error| error.to_string())?
        };
        if self.keep_frame {
            // As the client's simulation host does when it lends a tick: the
            // world without its objects, with the local player's fog, replaces
            // the previous tick's copy, inside the frame's time. The objects'
            // draw records are the client's and are not counted here.
            let started = Instant::now();
            let viewer = self.runtime.simulation.session().current_house();
            let reuse = self.frame.take().map(|frame| frame.simulation);
            self.frame = Some(self.runtime.presentation_copy(viewer, reuse));
            if self.copy_warmup == 0 {
                self.copy_total += started.elapsed();
            } else {
                self.copy_warmup -= 1;
            }
        }
        Ok(checksum)
    }

    fn state_hash(&self) -> u64 {
        self.runtime.simulation.state_hash()
    }

    fn finished(&self) -> bool {
        if let Some(capture) = &self.capture {
            // The score transaction may finish after the winner is known.
            return capture.finalized;
        }
        self.watch.as_ref().is_some_and(|watch| watch.decided)
    }

    fn completed(&mut self, tick: u64, recent: Duration) {
        if let Some(bots) = &mut self.bots {
            // A closed standard output fails the run's own report later.
            let _ = bots.observe(
                &mut self.runtime.simulation,
                tick + 1,
                &mut std::io::stdout().lock(),
            );
        }
        if let Plan::Battle(battle) = &mut *self.plan
            && let Some(audit) = &mut battle.audit
        {
            audit.observe(self.runtime, tick + 1);
        }
        if let Some(pass) = self.runtime.simulation.path_batch_stats() {
            self.paths.add(pass);
        }
        if let Some(watch) = &mut self.watch {
            watch.report(self.runtime, tick + 1);
        }
        if let Some(recorder) = self.ai_recorder.as_mut() {
            recorder.end_tick(
                &self.runtime.simulation,
                &self.runtime.resources.rules,
                tick + 1,
            );
        }
        if matches!(self.plan, Plan::March(_)) || (tick + 1) % PROGRESS_EVERY != 0 {
            return;
        }
        let mean = recent / PROGRESS_EVERY as u32;
        let progress = match &mut *self.plan {
            Plan::Match(script) => script.progress(self.runtime),
            Plan::Battle(battle) => battle.progress(self.runtime, tick + 1),
            _ => format!("live_objects={}", self.runtime.simulation.entities().len()),
        };
        println!(
            "progress tick={} mean_ms={:.1} {progress}",
            tick + 1,
            mean.as_secs_f64() * 1000.0,
        );
    }
}

/// Run `ticks` frames, stopping at the first that fails. The frames before it
/// keep their times and hashes, so the report still covers them. With
/// `every_frame`, each frame's record is kept as well.
fn run_frames(
    frames: &mut impl Frames,
    ticks: u64,
    warmup: u64,
    hash_every: u64,
    every_frame: bool,
) -> (Measured, Result<(), String>) {
    let mut measured = Measured::default();
    let mut recent = Duration::ZERO;
    for tick in 0..ticks {
        let periodic = hash_every > 0 && (tick + 1) % hash_every == 0;
        // Finish any I/O before starting a new frame. A full disk leaves
        // the same partial report as a failure at the start of this frame.
        if let Err(error) = measured.prepare(periodic, every_frame) {
            return (
                measured,
                Err(format!("tick {tick}: storing benchmark samples: {error}")),
            );
        }
        let commands = frames.commands(tick);
        let process_started = (tick >= warmup).then(process_cpu_time).flatten();
        let cpu_started = thread_cpu_time();
        let started = Instant::now();
        let checksum = match frames.advance(&commands) {
            Ok(checksum) => checksum,
            Err(error) => return (measured, Err(format!("tick {tick}: {error}"))),
        };
        let wall = started.elapsed();
        if let Some((started, ended)) = process_started.zip(process_cpu_time()) {
            *measured.window_cpu.get_or_insert_default() += ended.saturating_sub(started);
        }
        let cpu = cpu_started
            .zip(thread_cpu_time())
            .map(|(started, ended)| ended.saturating_sub(started));
        measured
            .times
            .push([nanos(wall), cpu.map_or(u64::MAX, nanos)]);
        if periodic {
            let started = Instant::now();
            let hash = frames.state_hash();
            measured
                .hashes
                .push([tick + 1, hash, nanos(started.elapsed())]);
        }
        if every_frame {
            measured
                .frame_records
                .push([frames.state_hash(), checksum.map_or(u64::MAX, u64::from)]);
        }
        recent += wall;
        frames.completed(tick, recent);
        if (tick + 1) % PROGRESS_EVERY == 0 {
            recent = Duration::ZERO;
        }
        if frames.finished() {
            break;
        }
    }
    (measured, Ok(()))
}

/// The `--frame-hashes` file: one `tick hash checksum` line per completed
/// frame, `-` for a frame off the multiplayer route.
fn frame_hashes(measured: &Measured, out: &mut impl Write) -> std::io::Result<()> {
    measured.frame_records.visit(|index, [hash, checksum]| {
        let tick = index + 1;
        if checksum == u64::MAX {
            writeln!(out, "{tick} {hash:016x} -")
        } else {
            writeln!(out, "{tick} {hash:016x} {checksum:08x}")
        }
    })
}

/// The `--csv` file: one row per completed frame.
fn csv(measured: &Measured, out: &mut impl Write) -> std::io::Result<()> {
    writeln!(out, "tick,ms,cpu_ms")?;
    let ms = |ns| Duration::from_nanos(ns).as_secs_f64() * 1000.0;
    measured.times.visit(|index, [wall, cpu]| {
        write!(out, "{},{:.3},", index + 1, ms(wall))?;
        if cpu != u64::MAX {
            write!(out, "{:.3}", ms(cpu))?;
        }
        writeln!(out)
    })
}

fn write_report_file(
    path: &std::path::Path,
    write: impl FnOnce(&mut std::io::BufWriter<std::fs::File>) -> std::io::Result<()>,
) -> Result<(), String> {
    std::fs::File::create(path)
        .and_then(|file| {
            let mut out = std::io::BufWriter::new(file);
            write(&mut out)?;
            out.flush()
        })
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// The timing summary and periodic hashes of the completed frames.
fn report(out: &mut impl Write, measured: &Measured, warmup: u64) -> std::io::Result<()> {
    let times = measured.times.stats(0, 0, [0.5, 0.95])?;
    let total = times.total.as_secs_f64();
    let [p50, p95] = times.percentiles_ms;
    writeln!(
        out,
        "ticks={} total_s={total:.2} mean_ms={:.2} p50_ms={p50:.2} p95_ms={p95:.2} max_ms={:.2}",
        times.count, times.mean_ms, times.max_ms,
    )?;
    let cpu = measured.times.stats(1, 0, [0.5, 0.95])?;
    if cpu.count == times.count && cpu.count != 0 {
        let [p50, p95] = cpu.percentiles_ms;
        writeln!(
            out,
            "main_thread_cpu_mean_ms={:.2} p50_ms={p50:.2} p95_ms={p95:.2} max_ms={:.2}",
            cpu.mean_ms, cpu.max_ms,
        )?;
    }
    let steady = measured.times.stats(0, warmup, [0.5, 0.95, 0.99])?;
    if steady.count != 0 {
        writeln!(
            out,
            "after_orders_mean_ms={:.2} (ticks {}..={})",
            steady.mean_ms,
            warmup + 1,
            times.count,
        )?;
        let [p50, p95, p99] = steady.percentiles_ms;
        write!(
            out,
            "measured ticks={} mean_ms={:.2} p50_ms={p50:.2} p95_ms={p95:.2} p99_ms={p99:.2} max_ms={:.2}",
            steady.count, steady.mean_ms, steady.max_ms,
        )?;
        if let Some(cpu) = measured.window_cpu {
            let cpu_ms = cpu.as_secs_f64() * 1000.0 / steady.count as f64;
            write!(
                out,
                " process_cpu_ms={cpu_ms:.2} cores={:.2}",
                cpu_ms / steady.mean_ms.max(f64::MIN_POSITIVE)
            )?;
        }
        writeln!(out)?;
    }
    if measured.hashes.len() != 0 {
        measured
            .hashes
            .visit(|_, [tick, hash, _]| writeln!(out, "hash tick={tick} {hash:016x}"))?;
        let hashes = measured.hashes.stats(2, 0, [0.5])?;
        writeln!(
            out,
            "periodic_hash_mean_ms={:.3} p50_ms={:.3}",
            hashes.mean_ms, hashes.percentiles_ms[0],
        )?;
    }
    Ok(())
}

/// Exercise the same player as the client. After a linear verification,
/// resume every cached interval, checking its entire suffix up to the
/// following interval. Include the repeated-tick final scoring transaction.
fn verify_replay_seeks(args: &Args, input: &std::path::Path) -> anyhow::Result<()> {
    use vera20k_core::sim::replay::{ReplayLog, ReplayPlayback, prepare_authored_replay_world};
    use vera20k_core::sim::world::FrameEffects;
    let log = std::sync::Arc::new(ReplayLog::load(input)?);
    let start = log.standalone_startup()?;
    let previous = vera20k_core::bot_files::bots_dir();
    vera20k_core::bot_files::set_bots_dir(args.settings_dir.as_ref().map(|p| p.join("Bots")));
    let map_path = log.embedded_map().unwrap_or(&args.map).to_owned();
    let loaded = headless_scenario::load_replay_start(&args.ra2_dir, &map_path, start);
    vera20k_core::bot_files::set_bots_dir(previous);
    let scene = loaded?;
    let mut runtime = scene.runtime;
    prepare_authored_replay_world(&mut runtime.simulation);
    let mut player = ReplayPlayback::prepare(
        &mut runtime,
        log,
        &scene.source,
        scene.map.ini.content_hash(),
    )?;
    let origin = runtime.simulation.state_hash();
    player.enable_seeking(&mut runtime)?;
    let interval = player.cache_stats().unwrap().interval;
    let len = player.duration_frames();
    let seek = |player: &mut ReplayPlayback,
                runtime: &mut SimRuntime,
                target: usize|
     -> anyhow::Result<()> {
        let started = std::time::Instant::now();
        let before = player.cache_stats().unwrap();
        player.request_seek(target)?;
        while player.seek_progress().is_some() {
            if let Some(next) = player.pump_seek(runtime, 19)? {
                *runtime = next;
            }
        }
        let stats = player.cache_stats().unwrap();
        println!(
            "seek {target} {} {} {} {}",
            started.elapsed().as_micros(),
            stats.steps - before.steps,
            stats.rejected - before.rejected,
            stats.storage
        );
        anyhow::ensure!(player.position() == target, "seek missed target {target}");
        Ok(())
    };
    let indexed = player.cache_stats().unwrap().indexed;
    if indexed > 0 {
        let minute = indexed.min(13);
        let target = minute * interval;
        seek(&mut player, &mut runtime, target)?;
        let cold = player.cache_stats().unwrap();
        anyhow::ensure!(
            cold.steps == 0 && cold.disk_restores == 1 && cold.rejected == 0,
            "cold seek at minute {minute} replayed intervening frames"
        );
        println!(
            "cold {minute} {target} {} {}",
            runtime.simulation.session().tick(),
            runtime.simulation.state_hash()
        );
        if target + 1 < len {
            player.advance(&mut runtime, &mut FrameEffects::empty())?;
            seek(
                &mut player,
                &mut runtime,
                (target + interval / 3).min(len - 1),
            )?;
        }
        seek(&mut player, &mut runtime, 0)?;
        anyhow::ensure!(
            runtime.simulation.state_hash() == origin,
            "cold seek lost opening"
        );
    }
    let started = std::time::Instant::now();
    let mut linear = Vec::new();
    while player.can_advance() {
        player.advance(&mut runtime, &mut FrameEffects::empty())?;
        if player.position().is_multiple_of(interval) || player.is_finished() {
            linear.push(runtime.simulation.state_hash());
        }
    }
    let expected = player.verification(&runtime)?;
    println!(
        "linear {} records {} hashes {:?} {:?}",
        len,
        expected.checked_hashes,
        started.elapsed(),
        player.cache_stats()
    );
    if len > 3 {
        // More than one step from a minute, so that one step cannot finish it.
        let middle = len / 2;
        let middle = middle - if middle % interval < 2 { 2 } else { 0 };
        player.request_seek(middle)?;
        anyhow::ensure!(
            player.pump_seek(&runtime, 1)?.is_none(),
            "the seek to cancel had already finished"
        );
        player.cancel_seek();
        anyhow::ensure!(
            player.position() == len
                && runtime.simulation.state_hash() == expected.final_state_hash,
            "cancelled seek changed the displayed game"
        );
    }
    seek(&mut player, &mut runtime, 0)?;
    anyhow::ensure!(
        runtime.simulation.state_hash() == origin,
        "seek lost the opening"
    );
    for (n, hash) in linear.into_iter().enumerate() {
        let boundary = ((n + 1) * interval).min(len);
        seek(&mut player, &mut runtime, boundary - 1)?;
        player.advance(&mut runtime, &mut FrameEffects::empty())?;
        anyhow::ensure!(
            runtime.simulation.state_hash() == hash,
            "diverged at record {boundary}"
        );
    }
    let actual = player.verification(&runtime)?;
    anyhow::ensure!(
        expected.final_state_hash == actual.final_state_hash
            && expected.terminal_score_snapshot == actual.terminal_score_snapshot,
        "different endpoint"
    );
    let stats = player.cache_stats().unwrap();
    println!(
        "verified {} hashes through {} {:?} {:?}",
        actual.checked_hashes,
        actual.final_tick,
        stats,
        started.elapsed()
    );
    anyhow::ensure!(
        stats.rejected == 0 && stats.skipped == 0,
        "viewer cache needed fallback"
    );
    Ok(())
}

#[cfg(not(vera20k_pgo_train))]
fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1).peekable();
    #[cfg(not(target_arch = "wasm32"))]
    if args.peek().is_some_and(|s| s == "--ai-batch") {
        args.next();
        return run_batch(args).map_err(|error| format!("{error:#}"));
    }
    run(args)
}

#[cfg(all(not(vera20k_pgo_train), not(target_arch = "wasm32")))]
fn run_batch(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    use std::process::{Command as Process, Stdio};

    let config = args.next().context(
        "usage: sim-bench --ai-batch CONFIG --out DIR [--jobs N] [--seeds N,M] [--dry-run]",
    )?;
    let mut output = None;
    let mut jobs = None;
    let mut seeds = None;
    let mut dry_run = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => {
                output = Some(PathBuf::from(
                    args.next().context("missing output directory")?,
                ))
            }
            "--jobs" => jobs = Some(args.next().context("missing worker count")?.parse()?),
            "--seeds" => {
                seeds = Some(
                    args.next()
                        .context("missing seeds")?
                        .split(',')
                        .map(|s| s.trim().parse::<u32>())
                        .collect::<Result<Vec<_>, _>>()?,
                );
            }
            "--dry-run" => dry_run = true,
            _ => anyhow::bail!("unknown AI batch option {arg}"),
        }
    }
    let out = output.context("--ai-batch requires --out with a new directory")?;
    let program = std::env::current_exe()?;
    headless_scenario::ai_batch::run(
        std::path::Path::new(&config),
        &out,
        dry_run,
        jobs,
        seeds,
        |args, dir| {
            let log = std::fs::File::create_new(dir.join("sim-bench.log"))?;
            let status = Process::new(&program)
                .args(args)
                .stdin(Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log)
                .status()?;
            ensure!(
                status.success(),
                "sim-bench failed ({status}), see sim-bench.log"
            );
            Ok(())
        },
    )?;
    println!("Wrote {}", out.join("batch_report.md").display());
    Ok(())
}

pub fn run(argv: impl Iterator<Item = String>) -> Result<(), String> {
    // `RUST_LOG=vera_ai=debug` prints VERA AI's decisions, among others.
    if std::env::var_os("RUST_LOG").is_some() {
        let _ = vera20k_core::util::logging::init_stderr_logger("warn");
    }
    let mut args = match parse_args_from(argv) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}");
            eprintln!(
                "usage: sim-bench [--ra2-dir <retail path>] [--map Death.mmx] \
                 [--scenario march|match|skirmish|battle] [--seed S] [--units 20000] [--houses N] \
                 [--computers N (match, skirmish, battle; default the map's most, at most 119)] \
                 [--ticks 300 (match: 1800, skirmish: 9000, battle: 3000)] \
                 [--types E1,E2,MTNK,HTNK] [--order-spread 30] [--return-at T] (march) \
                 [--hash-every N] [--frame-hash-every 15] [--csv <path>] [--serial-paths] [--serial-scans] \
                 [--shared-stream] [--frame-profile] [--lan] [--watchers N (skirmish)] \
                 [--original-ai 1,2 (skirmish)] [--previous-vera 2 (skirmish)] [--legacy-commander 2 (skirmish)] \
                 [--income-cut 1:10 (skirmish)] [--seat-vera-ai-ini 2:<path> (skirmish)] \
                 [--difficulty hard|normal|easy|vera or list (skirmish or battle)] [--teams 1,1,2,2 (skirmish)] \
                 [--country Russia (skirmish)] [--countries Russia,America (skirmish)] \
                 [--fix-original-bugs (skirmish)] [--bot N=FILE (skirmish, repeatable)] \
                 [--standard-bot N (with --bot N, repeatable)] \
                 [--vera-ai-ini <path>] [--frame-hashes <path>] \
                 [--client-timing] [--threads N] [--battle-units 20000 (battle)] [--battle-audit] \
                 [--record-skirmish-replay <new.json | new.vrep --live-vrep> (skirmish, --ticks) [--verify-recording] [--save-checkpoint <new.json>] [--load-checkpoint <file.json>]] \
                 [--keep-vrep <new.vrep> (watched skirmish)] [--verify-replay-seeks <replay>] \
                 [--ai-report-dir <dir> (skirmish) [--ai-sample-every N]] \
                 [--state-isolation-report <new.json> --prior-map <map> \
                 --isolation-mode lan|wol --isolation-humans 1|2]"
            );
            std::process::exit(2);
        }
    };
    match args.threads {
        Some(threads) => use_worker_threads(threads)?,
        #[cfg(not(target_arch = "wasm32"))]
        None => vera20k_core::sim::parallel::start_worker_pool(),
        #[cfg(target_arch = "wasm32")]
        None => {}
    }
    if let Some(input) = &args.verify_replay_seeks {
        return verify_replay_seeks(&args, input).map_err(|e| format!("{e:#}"));
    }
    if args.isolation_report.is_some() {
        return sim_bench_isolation::run(&args);
    }
    let computers = match args.scenario {
        ScenarioKind::Skirmish if args.load_checkpoint.is_some() => 0,
        ScenarioKind::March => 0,
        ScenarioKind::Match | ScenarioKind::Skirmish | ScenarioKind::Battle => {
            seated_computers(&args)?
        }
    };
    if let Some(text) = args.vera_tuning.take() {
        vera20k_core::rules::vera_ai::set_tuning_override(text);
    }
    if let Some(output) = &args.skirmish_replay
        && !args.keep_vrep
    {
        // Record before applying any benchmark-only settings.
        let frames = args
            .ticks
            .and_then(|n| u32::try_from(n.get()).ok())
            .ok_or("replay frame count is out of range")?;
        let mut archive = None;
        let (mut runtime, replay) = if let Some(path) = &args.load_checkpoint {
            if let Some(profile) = &args.settings_dir {
                vera20k_core::bot_files::set_bots_dir(Some(profile.join("Bots")));
            }
            let log =
                vera20k_core::sim::replay::ReplayLog::load(path).map_err(|e| e.to_string())?;
            let startup = log.standalone_startup().map_err(|e| e.to_string())?;
            let scene = headless_scenario::load_replay_start(&args.ra2_dir, &args.map, startup)
                .map_err(|e| e.to_string())?;
            let checkpoint = vera20k_core::sim::replay::SkirmishCheckpoint::bind(
                scene.runtime,
                log,
                &scene.source,
                scene.map.ini.content_hash(),
            )
            .map_err(|e| e.to_string())?;
            headless_scenario::record_checkpoint(&checkpoint, frames).map_err(|e| e.to_string())?
        } else {
            let launch = skirmish_session(&args, computers)?;
            let mut scene = load_skirmish(&args, launch.clone())?;
            let input = vera20k_core::sim::replay::ReplayLaunchInput::Slots(&launch);
            let replay = if args.live_vrep {
                let LiveCapture {
                    log,
                    map,
                    mut minutes,
                    ..
                } = LiveCapture::start(&args, &mut scene, input)?;
                let orders = hand_overs(&scene.runtime.simulation, &args.hand_overs)?;
                let log = headless_scenario::record_match(
                    &mut scene.runtime,
                    log,
                    frames,
                    &orders,
                    |log, sim, checksum| minutes.before_frame(log, sim, checksum),
                )
                .map_err(|e| e.to_string())?;
                archive = Some((map, minutes));
                log
            } else {
                let orders = hand_overs(&scene.runtime.simulation, &args.hand_overs)?;
                headless_scenario::begin_authored_match(&mut scene, input)
                    .and_then(|log| {
                        headless_scenario::record_frames(&mut scene.runtime, log, frames, &orders)
                    })
                    .map_err(|e| e.to_string())?
            };
            (scene.runtime, replay)
        };
        if let Some(path) = &args.save_checkpoint {
            let log = replay
                .checkpoint(&mut runtime.simulation)
                .map_err(|e| e.to_string())?;
            let mut bytes = Vec::new();
            log.write_json(&mut bytes).map_err(|e| e.to_string())?;
            vera20k_core::util::file_system::write_new(path, &bytes)
                .map_err(|error| format!("write checkpoint {}: {error}", path.display()))?;
        }
        if let Some((map, minutes)) = archive {
            save_archive(&replay, &map, minutes, output)?;
        } else {
            let mut bytes = Vec::new();
            replay
                .write_json(&mut bytes)
                .map_err(|error| error.to_string())?;
            vera20k_core::util::file_system::write_new(output, &bytes)
                .map_err(|error| format!("write replay {}: {error}", output.display()))?;
        }
        if args.verify_recording {
            drop(runtime);
            let recorded = vera20k_core::sim::replay::ReplayLog::load(output)
                .map_err(|error| error.to_string())?;
            let checked = headless_scenario::verify_replay(
                &args.ra2_dir,
                &recorded,
                Some(recorded.embedded_map().unwrap_or(&args.map)),
            )
            .map_err(|error| error.to_string())?;
            if args.live_vrep {
                println!(
                    "vrep_verified {}",
                    serde_json::to_string(&checked).map_err(|e| e.to_string())?
                );
            }
            println!(
                "verified {} hashes through tick {}: {:016x}",
                checked.checked_hashes, checked.final_tick, checked.final_state_hash
            );
        }
        return Ok(());
    }
    let load_started = Instant::now();
    let mut bots = None;
    let mut recording_launch = None;
    let mut scenario = match args.scenario {
        ScenarioKind::March => headless_scenario::load(&args.ra2_dir, &args.map, args.seed)?,
        ScenarioKind::Match => {
            let computers = computers.min(args.houses.unwrap_or(usize::MAX));
            headless_scenario::load_session(
                &args.ra2_dir,
                &args.map,
                args.seed,
                sim_bench_match::session(&args.map, computers),
            )?
        }
        ScenarioKind::Skirmish | ScenarioKind::Battle => {
            let session = skirmish_session(&args, computers)?;
            bots = sim_bench_bots::BotWatch::new(&session);
            if args.keep_vrep {
                recording_launch = Some(session.clone());
            }
            load_skirmish(&args, session).map_err(|error| match &bots {
                // The loader names a bot by the game's seat number.
                Some(bots) if error.contains("bot module") => {
                    format!("{error} ({})", bots.seat_names())
                }
                _ => error,
            })?
        }
    };
    if !args.serial_paths {
        scenario.runtime.simulation.batch_path_searches();
    }
    if !args.serial_scans {
        scenario.runtime.simulation.batch_target_scans();
    }
    // As a real match's handoff does (`app::loading::transitions`).
    scenario.runtime.simulation.present_effect_anims();
    scenario
        .runtime
        .simulation
        .separate_turn_streams(!args.shared_stream);
    scenario
        .runtime
        .simulation
        .sleep_idle_objects(!args.no_sleep);
    scenario
        .runtime
        .simulation
        .check_idle_sleep(args.sleep_check);
    scenario
        .runtime
        .simulation
        .hash_state_every(args.frame_hash_every);

    let (houses, spawned, mut plan, ticks) = match args.scenario {
        ScenarioKind::March => {
            let houses = args.houses.unwrap_or(8);
            let (spawned, orders) = march(&mut scenario, &args, houses);
            let ticks = args.ticks.map_or(300, NonZeroU64::get);
            (houses, spawned, Plan::March(orders), ticks)
        }
        ScenarioKind::Match => {
            let script = MatchScenario::setup(&mut scenario, args.houses, args.units)?;
            let ticks = args.ticks.map_or(sim_bench_match::TICKS, NonZeroU64::get);
            (script.houses(), script.spawned, Plan::Match(script), ticks)
        }
        ScenarioKind::Skirmish => {
            let simulation = &mut scenario.runtime.simulation;
            let orders = hand_overs(simulation, &args.hand_overs)?;
            // A watcher's House is an observer, which its first defeat check
            // defeats; one that changes hands plays.
            if args.watchers == 0
                && orders.is_empty()
                && let Some(local) = simulation.session().current_house()
            {
                simulation.make_house_multiplay_passive(local);
            }
            handicap_computers(simulation, &args, &scenario.runtime.resources.rules)?;
            let ticks = args.ticks.map_or(SKIRMISH_TICKS, NonZeroU64::get);
            let houses = simulation.houses().order().len();
            (houses, 0, Plan::Skirmish(orders), ticks)
        }
        ScenarioKind::Battle => {
            // The local house plays: its start's army fights as the others do.
            let houses = scenario.runtime.simulation.houses().order().len();
            let ticks = args.ticks.map_or(BATTLE_TICKS, NonZeroU64::get);
            let mut battle = Battle::start(&scenario.runtime, args.battle_units);
            let players =
                sim_bench_audit::roster(&scenario.runtime, computers, &args.difficulties)?;
            if args.battle_audit {
                battle.audit = Some(Box::new(sim_bench_audit::BattleAudit::new(players)));
            }
            (houses, 0, Plan::Battle(battle), ticks)
        }
    };
    if args.lan && args.watchers == 0 {
        // A LAN GameMode selects `Queue_AI_Multiplayer @ 0x006475F0`, whose
        // frames store the sync checksum; the admitted session has timing.
        let simulation = &mut scenario.runtime.simulation;
        simulation.install_session_mode(ScenarioGameMode::Lan);
        simulation.install_network_timing(LAN_MAX_AHEAD);
    }
    // The steady window leaves out the march's spread first orders and the
    // match's launch and first contacts.
    let warmup = match plan {
        Plan::March(_) => args.order_spread,
        Plan::Match(_) => sim_bench_match::WARMUP,
        Plan::Skirmish(_) => 0,
        Plan::Battle(_) => BATTLE_WARMUP,
    };
    let computers = match &plan {
        Plan::March(_) => 0,
        Plan::Match(script) => script.computers(),
        Plan::Skirmish(_) | Plan::Battle(_) => computers,
    };
    let mut capture = recording_launch
        .as_ref()
        .map(|launch| LiveCapture::start(&args, &mut scenario, ReplayLaunchInput::Slots(launch)))
        .transpose()?;
    let tick_ms = args.tick_ms();
    let runtime = &mut scenario.runtime;
    let ai_recorder = if let Some(dir) = &args.ai_report_dir {
        use vera20k_core::headless_scenario::ai_report::{AiMatchRecorder, HouseMeta, MatchMeta};
        let sample_every = args.ai_sample_every.map_or_else(
            || u64::from((1000 / tick_ms.max(1)).max(1)),
            NonZeroU64::get,
        );
        let mut houses = Vec::new();
        for seat in 1..=computers {
            let name = computer_house_name(seat - 1);
            let owner = runtime
                .simulation
                .houses()
                .order()
                .iter()
                .copied()
                .find(|&owner| runtime.simulation.resolve(owner) == name);
            if let Some(owner) = owner
                && let Some(house) = runtime.simulation.houses().get(&owner)
            {
                let kind = house_kind(&runtime.simulation, owner, house);
                if let Some(meta) =
                    HouseMeta::from_sim(&runtime.simulation, owner, u32::try_from(seat).ok(), kind)
                {
                    houses.push(meta);
                }
            }
        }
        let difficulties: Vec<&str> = args
            .difficulties
            .iter()
            .map(|difficulty| match difficulty {
                AiDifficulty::Easy => "easy",
                AiDifficulty::Normal => "normal",
                AiDifficulty::Hard => "hard",
                AiDifficulty::Vera => "vera",
            })
            .collect();
        let teams: Vec<i32> = args
            .teams
            .iter()
            .map(|team| match team {
                LaunchTeam::None => 0,
                LaunchTeam::Team(index) => i32::from(*index) + 1,
            })
            .collect();
        let bots: Vec<serde_json::Value> = args
            .bots
            .iter()
            .map(|(seat, path)| {
                serde_json::json!({"seat": seat, "file": path.display().to_string()})
            })
            .collect();
        let options = serde_json::json!({
            "computers": computers,
            "watchers": args.watchers,
            "difficulties": difficulties,
            "original_ai": args.original_ai,
            "previous_vera": args.previous_vera,
            "legacy_commander": args.legacy_commander,
            "income_cut": args.income_cut,
            "seat_vera_ai_ini_seats": args.seat_vera.iter().map(|(seat, _)| *seat).collect::<Vec<_>>(),
            "teams": teams,
            "fix_original_bugs": args.fix_original_bugs,
            "client_timing": args.client_timing,
            "bots": bots,
        });
        let meta = MatchMeta::new(
            args.map.clone(),
            args.seed,
            "skirmish".to_owned(),
            tick_ms,
            ticks,
            sample_every,
            houses,
            options,
        );
        let mut recorder = AiMatchRecorder::create(dir, meta, tick_ms, sample_every)
            .map_err(|error| format!("ai report {}: {error}", dir.display()))?;
        recorder
            .initial_snapshot(&runtime.simulation, &runtime.resources.rules)
            .map_err(|error| format!("ai report {}: {error}", dir.display()))?;
        Some(recorder)
    } else {
        None
    };
    let live_at_start = runtime.simulation.entities().len();
    println!(
        "loaded {} seed 0x{:08X} in {:.1}s: {} houses ({} computer), {} spawned, {} live objects",
        args.map,
        args.seed,
        load_started.elapsed().as_secs_f64(),
        houses,
        computers,
        spawned,
        live_at_start
    );
    println!("simulation_tick_ms={tick_ms}");
    if let Some(threads) = worker_threads() {
        println!("worker_threads={threads}");
    }
    if let Plan::Match(script) = &plan {
        println!("progress tick=0 {}", script.progress(runtime));
    }

    #[cfg(feature = "telemetry")]
    runtime.simulation.set_frame_profiling(args.frame_profile);
    // A failed frame still reports the frames before it, then fails the run.
    if let Some(bots) = &mut bots {
        bots.observe(&mut runtime.simulation, 0, &mut std::io::stdout().lock())
            .map_err(|error| error.to_string())?;
    }
    let (measured, frames, paths, copy, bots, ai_recorder) = {
        let mut bench = Bench {
            capture: capture.as_mut(),
            runtime: &mut *runtime,
            plan: &mut plan,
            tick_ms,
            keep_frame: args.presentation_frame,
            frame: None,
            copy_total: Duration::ZERO,
            copy_warmup: warmup,
            paths: PathTotals::default(),
            watch: (args.watchers > 0).then(Watch::default),
            bots,
            ai_recorder,
        };
        let (measured, frames) = run_frames(
            &mut bench,
            ticks,
            warmup,
            args.hash_every,
            args.frame_hashes.is_some(),
        );
        (
            measured,
            frames,
            bench.paths,
            bench.copy_total,
            bench.bots,
            bench.ai_recorder,
        )
    };
    if let Some(recorder) = ai_recorder {
        let final_hash = frames.is_ok().then(|| runtime.simulation.state_hash());
        let ticks_completed = measured.times.len();
        match recorder.finalize(
            &runtime.simulation,
            &runtime.resources.rules,
            final_hash,
            ticks_completed,
            frames.as_ref().err().map(String::as_str),
        ) {
            Ok(dir) => println!("ai_report_dir={}", dir.display()),
            Err(error) => {
                eprintln!("ai report: {error}");
                return Err(error);
            }
        }
    }
    // The failed frame's log lines, which may tell why it failed.
    if let Some(bots) = &bots
        && frames.is_err()
    {
        bots.drain_log(
            &mut runtime.simulation,
            measured.times.len() + 1,
            &mut std::io::stdout().lock(),
        )
        .map_err(|error| error.to_string())?;
    }
    let live_at_end = runtime.simulation.entities().len();
    let csv_written = args.csv.as_ref().map_or(Ok(()), |path| {
        write_report_file(path, |out| csv(&measured, out))
    });
    let frame_hashes_written = args.frame_hashes.as_ref().map_or(Ok(()), |path| {
        write_report_file(path, |out| frame_hashes(&measured, out))
    });
    report(&mut std::io::stdout().lock(), &measured, warmup).map_err(|error| error.to_string())?;
    let copies = measured.times.len().saturating_sub(warmup);
    if args.presentation_frame && copies != 0 {
        println!(
            "presentation_copy_mean_ms={:.3} frames={copies}",
            copy.as_secs_f64() * 1000.0 / copies as f64,
        );
    }
    if paths.passes > 0 {
        println!(
            "path_batch passes={} waiting={} answered={} left_out={} left_out_passes={} \
             peak_left_out={} capped={} partial={} handed_back={} steps={} peak_steps={} \
             peak_search={} urgency2_steps={} urgency1_steps={} peak_pass_ms={:.2}",
            paths.passes,
            paths.waiting,
            paths.answered,
            paths.left_out,
            paths.left_out_passes,
            paths.peak_left_out,
            paths.capped,
            paths.partial,
            paths.handed_back,
            paths.steps,
            paths.peak_steps,
            paths.peak_search,
            paths.urgency2_steps,
            paths.urgency1_steps,
            paths.peak_pass_ms,
        );
    }
    #[cfg(feature = "telemetry")]
    if args.frame_profile {
        print_frame_profile(runtime);
    }
    println!("live_objects start={live_at_start} end={live_at_end}");
    // Whether the game's data turned Ares on (`RuleSet::ares`).
    let ares = runtime.resources.rules.ares();
    println!("ares={}", if ares { "on" } else { "off" });
    // A bot's run is reported also when a frame failed.
    if let Some(bots) = &bots {
        bots.report(&runtime.simulation, &mut std::io::stdout().lock())
            .map_err(|error| error.to_string())?;
    }
    frames?;
    // Publish last. Report writers can truncate their output, whereas the
    // archive writer refuses to replace a file, even through a path alias.
    if let (Some(mut capture), Some(output)) = (capture, &args.skirmish_replay) {
        capture.log.finish(&runtime.simulation);
        save_archive(&capture.log, &capture.map, capture.minutes, output)?;
    }
    csv_written?;
    frame_hashes_written?;
    let final_hash = runtime.simulation.state_hash();
    println!("final_hash={final_hash:016x}");
    let (asleep, counted) = runtime.simulation.idle_sleep_counts();
    let steady = runtime.simulation.steady_ai_visits();
    let locomotor_rests = runtime.simulation.locomotor_rest_visits();
    let move_handlers = runtime.simulation.steady_move_handlers();
    let recovers = runtime.simulation.steady_recovers();
    let target_checks = runtime.simulation.steady_target_checks();
    let scans = runtime.simulation.steady_scans();
    println!(
        "idle_sleep asleep_now={asleep} visits_counted={counted} steady_ai_visits={steady} locomotor_rests={locomotor_rests} steady_move_handlers={move_handlers} steady_scans={scans} steady_recovers={recovers} steady_target_checks={target_checks}"
    );
    let (offered, reused) = runtime.simulation.fire_answer_counts();
    println!("fire_answers offered={offered} reused={reused}");
    println!(
        "finished_loops planned={}",
        runtime.simulation.finished_loops_planned()
    );
    println!(
        "blocked_men planned={}",
        runtime.simulation.blocked_men_planned()
    );
    println!(
        "disguisers planned={}",
        runtime.simulation.disguisers_planned()
    );
    if matches!(plan, Plan::Skirmish(_)) {
        print_computer_houses(runtime, computers);
    }
    let (tails, charging) = runtime.simulation.gattling_tails_planned();
    println!("gattling_tails planned={tails} charging={charging}");
    if let Plan::Battle(battle) = &plan {
        println!(
            "battle fewest_mobile={} lost={} objects_made={}",
            battle.fewest.unwrap_or(0),
            battle.lost,
            battle.made
        );
        if let Some(audit) = &battle.audit {
            audit.report(battle.floor, computers + 1)?;
        }
        battle.verdict()?;
    }
    Ok(())
}

/// Give the game's worker pool `threads` threads. It must run before anything
/// uses the pool.
#[cfg(not(target_arch = "wasm32"))]
fn use_worker_threads(threads: usize) -> Result<(), String> {
    vera20k_core::sim::parallel::worker_pool()
        .num_threads(threads)
        .build_global()
        .map_err(|error| format!("--threads: {error}"))
}

/// A build without the pool runs every item on the calling thread.
#[cfg(target_arch = "wasm32")]
fn use_worker_threads(_threads: usize) -> Result<(), String> {
    Err("--threads: this build has no worker pool".to_string())
}

/// The worker pool's threads, where the build has a pool.
fn worker_threads() -> Option<usize> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Some(rayon::current_num_threads())
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

/// The process's CPU time over every thread, where the platform reports it.
fn process_cpu_time() -> Option<Duration> {
    #[cfg(unix)]
    {
        let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
        // SAFETY: clock_gettime only writes the timespec it is given, and
        // that timespec is read only when the call reports success.
        if unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, time.as_mut_ptr()) } == 0 {
            // SAFETY: clock_gettime succeeded, so it initialized `time`.
            let time = unsafe { time.assume_init() };
            return Some(Duration::new(time.tv_sec as u64, time.tv_nsec as u32));
        }
    }
    None
}

/// The simulation's frame profile over the measured frames: the buckets, the
/// vision slice's share of the mean frame, then every phase's mean.
#[cfg(feature = "telemetry")]
fn print_frame_profile(runtime: &SimRuntime) {
    use vera20k_core::sim::frame_profile::PHASE_KEYS;
    let Some(profile) = runtime.simulation.frame_profile().report() else {
        return;
    };
    println!(
        "frame_profile frames={} mean_ms={:.2} peak_ms={:.2} logic_ms={:.2} objects_ms={:.2} \
         vision_ms={:.3} vision_share={:.1}% tail_ms={:.2} unmarked_ms={:.3}",
        profile.frames,
        profile.mean_frame_ms,
        profile.peak_frame_ms,
        profile.logic_ms,
        profile.objects_ms,
        profile.vision_ms,
        100.0 * profile.vision_ms / profile.mean_frame_ms.max(f64::MIN_POSITIVE),
        profile.tail_ms,
        profile.unmarked_ms,
    );
    let phases: Vec<String> = PHASE_KEYS
        .iter()
        .zip(profile.phases_ms)
        .map(|(key, ms)| format!("{key}={ms:.3}"))
        .collect();
    println!("frame_profile_phases_ms {}", phases.join(" "));
    #[cfg(feature = "unit-ai-split")]
    {
        use vera20k_core::sim::world::hash_profile::{NAMES as HASH_NAMES, read as read_hash};
        use vera20k_core::sim::world::per_cell_profile::{
            NAMES as PER_CELL_NAMES, counters, read as read_per_cell,
        };
        use vera20k_core::sim::world::unit_ai_profile::{NAMES as AI_NAMES, read as read_ai};
        let frames = profile.frames.max(1) as f64;
        let line = |label: &str, names: &[&str], nanos: &[u64]| {
            let parts: Vec<String> = names
                .iter()
                .zip(nanos.iter())
                .map(|(name, nanos)| format!("{name}={:.3}", *nanos as f64 / 1e6 / frames))
                .collect();
            println!("{label} {}", parts.join(" "));
        };
        line("unit_ai_split", &AI_NAMES, &read_ai());
        line("hash_split", &HASH_NAMES, &read_hash());
        line("per_cell_split", &PER_CELL_NAMES, &read_per_cell());
        let (arrivals, crush_tests) = counters();
        println!(
            "per_cell_calls arrivals_per_frame={:.1} crush_tests_per_frame={:.1}",
            arrivals as f64 / frames,
            crush_tests as f64 / frames
        );
    }
}

/// The calling thread's CPU time, where the platform reports it.
fn thread_cpu_time() -> Option<Duration> {
    #[cfg(unix)]
    {
        let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
        // SAFETY: clock_gettime only writes the timespec it is given, and
        // that timespec is read only when the call reports success.
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, time.as_mut_ptr()) } == 0 {
            // SAFETY: clock_gettime succeeded, so it initialized `time`.
            let time = unsafe { time.assume_init() };
            return Some(Duration::new(time.tv_sec as u64, time.tv_nsec as u32));
        }
    }
    None
}

#[cfg(test)]
#[test]
#[ignore = "requires RA2_DIR"]
fn march_advances_past_the_local_defeat_timer() {
    vera20k_core::util::test_fixture::on_game_stack(|| {
        let map = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/maps/flat.map");
        let args = parse_args_from(
            ["--map", map, "--units", "32", "--houses", "2"]
                .into_iter()
                .map(str::to_owned),
        )
        .unwrap();
        let mut scene = headless_scenario::load(&args.ra2_dir, map, args.seed).unwrap();
        let (spawned, orders) = march(&mut scene, &args, 2);
        assert_eq!(spawned, 32);
        let runtime = &mut scene.runtime;
        let start = runtime.simulation.session().tick();
        for i in 0..300 {
            let commands = orders.get(i).map(Vec::as_slice).unwrap_or_default();
            runtime
                .advance_frame_for_tooling(commands, args.tick_ms())
                .unwrap();
            assert_eq!(runtime.simulation.session().tick(), start + i as u64 + 1);
        }
    });
}

#[cfg(test)]
mod skirmish_roster_tests {
    use super::*;

    fn recording(flags: &[&str]) -> Result<Args, String> {
        parse_args_from(
            [
                "--ra2-dir",
                ".",
                "--scenario",
                "skirmish",
                "--ticks",
                "90",
                "--record-skirmish-replay",
                "test.json",
            ]
            .into_iter()
            .chain(flags.iter().copied())
            .map(str::to_owned),
        )
    }

    #[test]
    fn live_vrep_requires_a_vrep_path_and_no_checkpoints() {
        let packed = ["--record-skirmish-replay", "match.vrep", "--live-vrep"];
        assert!(recording(&packed).unwrap().live_vrep);
        assert!(recording(&packed[..2]).is_err());
        assert!(recording(&["--record-skirmish-replay", "match.VREP", "--live-vrep"]).is_ok());
        assert!(recording(&["--live-vrep"]).is_err());
        assert!(recording(&[]).is_ok_and(|args| !args.live_vrep));
        for option in ["--load-checkpoint", "--save-checkpoint"] {
            let mut args = packed.to_vec();
            args.extend([option, "state.json"]);
            assert!(recording(&args).is_err());
        }
    }

    #[test]
    fn watched_archive_allows_reports_and_requires_a_replayable_match() {
        let run = |extra: &[&str]| {
            parse_args_from(
                [
                    "--ra2-dir",
                    ".",
                    "--scenario",
                    "skirmish",
                    "--ticks",
                    "90",
                    "--keep-vrep",
                    "match.vrep",
                ]
                .into_iter()
                .chain(extra.iter().copied())
                .map(str::to_owned),
            )
        };
        assert!(
            run(&["--watchers", "1", "--ai-report-dir", "report"])
                .unwrap()
                .keep_vrep
        );
        assert!(run(&[]).is_err());
        for option in [
            "--verify-recording",
            "--live-vrep",
            "--serial-paths",
            "--serial-scans",
            "--no-sleep",
        ] {
            assert!(run(&["--watchers", "1", option]).is_err(), "{option}");
        }
        for option in ["--csv", "--frame-hashes", "--ai-report-dir"] {
            assert!(
                run(&["--watchers", "1", option, "match.vrep"]).is_err(),
                "{option}"
            );
        }
        assert!(run(&["--watchers", "1", "--record-skirmish-replay", "legacy.json"]).is_err());
    }

    #[test]
    #[ignore = "requires RA2_DIR"]
    fn watched_archive_replays_the_reported_run() {
        vera20k_core::util::test_fixture::on_game_stack(check_watched_archive);
    }

    fn check_watched_archive() {
        let dir = std::env::temp_dir().join(format!("sim-bench-live-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let archive = dir.join("match.vrep");
        let report = dir.join("report");
        let args = [
            "--scenario",
            "skirmish",
            "--map",
            "XMP32S8.MAP",
            "--watchers",
            "1",
            "--computers",
            "2",
            "--ticks",
            "90",
            "--keep-vrep",
            archive.to_str().unwrap(),
            "--ai-report-dir",
            report.to_str().unwrap(),
        ];
        super::run(args.into_iter().map(str::to_owned)).unwrap();
        let log = ReplayLog::load(&archive).unwrap();
        assert_eq!(log.ticks.len(), 90);
        assert!(report.join("digest.json").is_file());
        let verified = headless_scenario::verify_replay(
            &std::env::var_os("RA2_DIR").map(PathBuf::from).unwrap(),
            &log,
            log.embedded_map(),
        )
        .unwrap();
        assert_eq!(verified.checked_hashes, 90);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn watched_team_recordings_use_the_selected_roster() {
        let args = recording(&[
            "--watchers",
            "1",
            "--difficulty",
            "hard",
            "--teams",
            "1,1,2,2",
            "--countries",
            "Russia,America,Yuri,Iraq",
        ])
        .unwrap();
        let roster = skirmish_session(&args, 4).unwrap();
        assert_eq!(roster.opponents[0].team, LaunchTeam::Team(0));
        assert_eq!(roster.opponents[1].team, LaunchTeam::Team(0));
        assert_eq!(roster.opponents[2].team, LaunchTeam::Team(1));
        assert_eq!(roster.opponents[3].team, LaunchTeam::Team(1));
        assert_eq!(roster.opponents[1].country, LaunchCountry::America);
        assert!(
            roster
                .opponents
                .iter()
                .all(|ai| ai.difficulty == AiDifficulty::Hard)
        );
        assert!(skirmish_session(&args, 3).is_err());
    }

    #[test]
    fn scale_battle_seats_adaptive_computers_only_on_request() {
        let battle = |flags: &[&str]| {
            let args = parse_args_from(
                ["--ra2-dir", ".", "--scenario", "battle"]
                    .into_iter()
                    .chain(flags.iter().copied())
                    .map(str::to_owned),
            )?;
            skirmish_session(&args, 29)
        };
        let mixed = battle(&[]).unwrap();
        let adaptive = battle(&["--difficulty", "vera"]).unwrap();
        assert_eq!(adaptive.opponents.len(), 29);
        for (seat, opponent) in adaptive.opponents.iter().enumerate() {
            let previous = &mixed.opponents[seat];
            assert_eq!(
                previous.difficulty,
                sim_bench_match::COMPUTER_ROSTER[seat].1
            );
            assert_eq!(opponent.country, previous.country);
            assert_eq!(opponent.raw_slot_index, previous.raw_slot_index);
            assert_eq!(adaptive.computer_profile(opponent), AiProfile::Adaptive);
        }
        assert!(battle(&["--difficulty", "vera,vera"]).is_err());
        assert!(battle(&["--difficulty", "vera", "--original-ai", "1"]).is_err());
    }

    #[test]
    fn mixed_commanders_are_real_replay_seats() {
        let args = recording(&["--difficulty", "hard,vera"]).unwrap();
        let roster = skirmish_session(&args, 2).unwrap();
        assert_eq!(roster.opponents[0].difficulty, AiDifficulty::Hard);
        assert_eq!(roster.opponents[1].difficulty, AiDifficulty::Vera);
        assert!(skirmish_session(&args, 3).is_err());
        assert!(recording(&["--difficulty", "hard,unknown"]).is_err());
    }

    #[test]
    fn westwood_brutal_bench_keeps_the_old_commander_available_by_explicit_override() {
        let mut args = parse_args_from(
            [
                "--ra2-dir",
                ".",
                "--scenario",
                "skirmish",
                "--difficulty",
                "hard,hard,vera",
                "--legacy-commander",
                "2",
            ]
            .into_iter()
            .map(str::to_owned),
        )
        .unwrap();
        let roster = skirmish_session(&args, 3).unwrap();
        let profiles: Vec<_> = roster
            .opponents
            .iter()
            .map(|ai| roster.computer_profile(ai))
            .collect();
        assert_eq!(
            profiles,
            [AiProfile::Original, AiProfile::Vera, AiProfile::Adaptive]
        );

        assert_eq!(seat_tuning_index(&args, 1, profiles[0]).unwrap(), 0);
        args.seat_vera = vec![(1, String::new()), (2, String::new()), (3, String::new())];
        assert!(
            seat_tuning_index(&args, 1, profiles[0])
                .unwrap_err()
                .contains("Original AI")
        );
        assert_eq!(seat_tuning_index(&args, 2, profiles[1]).unwrap(), 2);
        assert_eq!(seat_tuning_index(&args, 3, profiles[2]).unwrap(), 3);
    }

    #[test]
    fn recording_refuses_non_replayable_overrides() {
        for flag in [
            "--income-cut",
            "--original-ai",
            "--previous-vera",
            "--legacy-commander",
        ] {
            let value = if flag == "--income-cut" { "1:5" } else { "1" };
            assert!(recording(&[flag, value]).is_err());
        }
        assert!(recording(&["--teams", "1,A"]).is_err());
        assert!(recording(&["--teams", "1,255"]).is_err());
    }
}

#[cfg(test)]
mod partial_report_tests {
    use super::*;

    /// Frames that fail at `fail_at`; the state hash counts completed frames.
    struct Scripted {
        fail_at: u64,
        done: u64,
    }

    impl Frames for Scripted {
        fn commands(&mut self, _tick: u64) -> Vec<CommandEnvelope> {
            Vec::new()
        }

        fn advance(&mut self, _commands: &[CommandEnvelope]) -> Result<Option<u32>, String> {
            if self.done == self.fail_at {
                return Err("boom".to_string());
            }
            self.done += 1;
            Ok((self.done % 2 == 0).then_some(self.done as u32))
        }

        fn state_hash(&self) -> u64 {
            self.done
        }

        fn completed(&mut self, _tick: u64, _recent: Duration) {}
    }

    fn run(fail_at: u64) -> (Measured, Result<(), String>, String) {
        let mut frames = Scripted { fail_at, done: 0 };
        let (measured, result) = run_frames(&mut frames, 5, 1, 1, true);
        let mut out = Vec::new();
        report(&mut out, &measured, 1).unwrap();
        (measured, result, String::from_utf8(out).unwrap())
    }

    #[test]
    fn failed_frame_keeps_the_frames_before_it() {
        let (measured, result, out) = run(2);
        assert_eq!(result, Err("tick 2: boom".to_string()));
        assert_eq!(measured.hashes.len(), 2);
        let mut rows = Vec::new();
        csv(&measured, &mut rows).unwrap();
        assert_eq!(String::from_utf8(rows).unwrap().lines().count(), 3);
        let mut hashes = Vec::new();
        frame_hashes(&measured, &mut hashes).unwrap();
        assert_eq!(
            String::from_utf8(hashes).unwrap(),
            "1 0000000000000001 -\n2 0000000000000002 00000002\n"
        );
        assert!(out.starts_with("ticks=2 "), "{out}");
        assert!(out.contains("hash tick=2 0000000000000002\n"), "{out}");
    }

    #[test]
    fn a_huge_requested_run_can_fail_early_with_a_complete_partial_report() {
        let mut frames = Scripted {
            fail_at: 2,
            done: 0,
        };
        let (measured, result) = run_frames(&mut frames, u64::MAX, 1, 2, true);
        assert_eq!(result, Err("tick 2: boom".to_owned()));
        assert_eq!(measured.times.len(), 2);
        assert_eq!(measured.hashes.len(), 1);
        let mut out = Vec::new();
        report(&mut out, &measured, 1).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("measured ticks=1 "));
        assert!(!text.contains("hash tick=1 "));
        assert!(text.contains("hash tick=2 0000000000000002"));
    }

    #[test]
    fn csv_and_hashes_keep_precision_and_missing_values() {
        let mut measured = Measured::default();
        measured.times.push([1_234_567, u64::MAX]);
        measured.times.push([10_000_000, 1_000_000]);
        measured.frame_records.push([0, u64::MAX]);
        measured.frame_records.push([u64::MAX, u32::MAX.into()]);
        let mut rows = Vec::new();
        csv(&measured, &mut rows).unwrap();
        assert_eq!(rows, b"tick,ms,cpu_ms\n1,1.235,\n2,10.000,1.000\n");
        let mut hashes = Vec::new();
        frame_hashes(&measured, &mut hashes).unwrap();
        assert_eq!(
            hashes,
            b"1 0000000000000000 -\n2 ffffffffffffffff ffffffff\n"
        );
        let mut out = Vec::new();
        report(&mut out, &measured, 1).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains("main_thread_cpu_mean_ms"));
        assert!(text.contains("after_orders_mean_ms=10.00 (ticks 2..=2)"));
    }

    #[test]
    fn first_frame_failure_reports_no_frames() {
        let (measured, result, out) = run(0);
        assert_eq!(result, Err("tick 0: boom".to_string()));
        let mut rows = Vec::new();
        csv(&measured, &mut rows).unwrap();
        assert_eq!(rows, b"tick,ms,cpu_ms\n");
        assert!(
            out.starts_with("ticks=0 total_s=0.00 mean_ms=0.00 p50_ms=0.00 "),
            "{out}"
        );
    }
}

#[cfg(test)]
mod bot_seat_tests {
    use std::path::Path;

    use super::*;
    use vera20k_core::util::sha256::sha256_hex;

    /// Holds the process's Bots folder (`bot_files::set_bots_dir`) for one
    /// test at a time.
    static BOTS_FOLDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// `on_frame` of a bot traps on this call; never for -1.
    const NEVER: i32 = -1;
    /// What [`bot`] gives its house once, with `AddMoney`.
    const BONUS: i64 = 500;

    fn parse(flags: &[&str]) -> Result<Args, String> {
        parse_args_from(
            ["--ra2-dir", ".", "--scenario", "skirmish"]
                .into_iter()
                .chain(flags.iter().copied())
                .map(str::to_owned),
        )
    }

    /// A bot. `on_scenario_start` reads its house (`SeatHouse`, property
    /// 240) into 0 and logs a line; its second `on_frame` gives the house
    /// [`BONUS`] credits (`AddMoney`, action 1015) and sets its
    /// `InstantProduction` (property 233) to 1; every `on_frame` spends
    /// some operations in a loop and traps on call `trap_at`.
    fn bot(trap_at: i32) -> Vec<u8> {
        let global = 4i64 << 48;
        wat::parse_str(format!(
            r#"(module
  (import "vera:sim@1.0" "get" (func $get (param i64 i32 i32) (result i32)))
  (import "vera:sim@1.0" "set" (func $set (param i64 i32 i64) (result i32)))
  (import "vera:sim@1.0" "action" (func $action (param i32 i64 i32 i32 i32) (result i32)))
  (import "vera:sim@1.0" "log" (func $log (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 512) "bench bot ready")
  (func (export "on_scenario_start")
    (drop (call $get (i64.const {global}) (i32.const 240) (i32.const 0)))
    (call $log (i32.const 512) (i32.const 15)))
  (func (export "on_frame") (local $i i32)
    (i32.store (i32.const 52) (i32.add (i32.load (i32.const 52)) (i32.const 1)))
    (if (i32.eq (i32.load (i32.const 52)) (i32.const 2))
      (then
        (i64.store (i32.const 144) (i64.const {BONUS}))
        (drop (call $action (i32.const 1015) (i64.load (i32.const 0)) (i32.const 128) (i32.const 72) (i32.const 256)))
        (drop (call $set (i64.load (i32.const 0)) (i32.const 233) (i64.const 1)))))
    (if (i32.eq (i32.load (i32.const 52)) (i32.const {trap_at})) (then unreachable))
    (loop $spend
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $spend (i32.lt_u (local.get $i) (i32.const 200))))))"#
        ))
        .expect("test bot parses")
    }

    /// A folder of its own holding `files`.
    fn bots_folder(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sim-bench-bots-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("bots folder");
        for (file, bytes) in files {
            std::fs::write(dir.join(file), bytes).expect("bot file");
        }
        dir
    }

    fn flag(seat: usize, dir: &Path, file: &str) -> String {
        format!("{seat}={}", dir.join(file).display())
    }

    #[test]
    fn bot_flags_name_seats_and_files() {
        let args = parse(&["--bot", "1=bots/a.wasm", "--bot", "3=b.wasm"]).unwrap();
        assert_eq!(
            args.bots,
            [
                (1, PathBuf::from("bots/a.wasm")),
                (3, PathBuf::from("b.wasm"))
            ]
        );
        assert!(parse(&[]).unwrap().bots.is_empty());
    }

    #[test]
    fn standard_bot_flag_names_an_existing_bot_seat() {
        let args = parse(&["--bot", "2=b.wasm", "--standard-bot", "2"]).unwrap();
        assert_eq!(args.standard_bots, [2]);
        assert_eq!(args.bots, [(2, PathBuf::from("b.wasm"))]);
        assert_eq!(
            parse(&["--standard-bot", "2"]).err().as_deref(),
            Some("--standard-bot 2: the seat has no --bot")
        );
        assert_eq!(
            parse(&["--bot", "2=b.wasm", "--standard-bot", "1"])
                .err()
                .as_deref(),
            Some("--standard-bot 1: the seat has no --bot")
        );
        assert_eq!(
            parse(&["--bot", "2=b.wasm", "--standard-bot", "2", "--standard-bot", "2"])
                .err()
                .as_deref(),
            Some("--standard-bot 2: the seat already uses the standard policy")
        );
        assert_eq!(
            parse(&["--standard-bot", "0"]).err().as_deref(),
            Some("--standard-bot counts computer seats from 1")
        );
    }

    #[test]
    fn bot_flags_refuse_bad_values() {
        let wrong = "--bot must be N=FILE with N a computer seat from 1";
        for value in ["1", "=a.wasm", "0=a.wasm", "x=a.wasm", "-1=a.wasm", "1="] {
            assert_eq!(
                parse(&["--bot", value]).err().as_deref(),
                Some(wrong),
                "{value}"
            );
        }
        assert_eq!(
            parse(&["--bot", "2=a.wasm", "--bot", "2=b.wasm"])
                .err()
                .as_deref(),
            Some("--bot 2: the seat already has a bot")
        );
        assert_eq!(
            parse(&["--bot"]).err().as_deref(),
            Some("--bot needs a value")
        );
        let other = parse_args_from(
            [
                "--ra2-dir",
                ".",
                "--scenario",
                "battle",
                "--bot",
                "1=a.wasm",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        assert!(other.err().is_some_and(|error| error.contains("--bot")));
    }

    /// The launch names each seat's file and digest; files that cannot be
    /// seated are refused with the seat and the reason.
    #[test]
    fn bot_seats_name_their_files_and_digests() {
        let _folder = BOTS_FOLDER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (alpha, beta) = (bot(NEVER), bot(3));
        let dir = bots_folder(
            "seats",
            &[("alpha.wasm", &alpha), ("beta.wasm", &beta), ("x.txt", b"")],
        );
        let seat = |flags: &[String]| {
            let flags: Vec<&str> = flags.iter().map(String::as_str).collect();
            skirmish_session(&parse(&flags).unwrap(), 3)
        };
        let session = seat(&[
            "--bot".into(),
            flag(3, &dir, "alpha.wasm"),
            "--bot".into(),
            flag(1, &dir, "beta.wasm"),
        ])
        .unwrap();
        let seats: Vec<_> = session
            .bot_houses()
            .into_iter()
            .map(|(seat, house)| (house, seat.file.clone(), seat.sha256.clone()))
            .collect();
        assert_eq!(
            seats,
            [
                (
                    "Computer1".to_owned(),
                    "beta.wasm".to_owned(),
                    sha256_hex(&beta)
                ),
                (
                    "Computer3".to_owned(),
                    "alpha.wasm".to_owned(),
                    sha256_hex(&alpha)
                ),
            ]
        );
        let refused = |flags: &[String]| seat(flags).unwrap_err();
        assert_eq!(
            refused(&["--bot".into(), flag(4, &dir, "alpha.wasm")]),
            "--bot 4: the match seats 3 computer houses"
        );
        assert!(
            refused(&["--bot".into(), flag(1, &dir, "gone.wasm")])
                .starts_with("--bot 1: gone.wasm in "),
        );
        assert!(refused(&["--bot".into(), flag(1, &dir, "gone.wasm")]).ends_with(": not found"));
        assert!(
            refused(&["--bot".into(), flag(2, &dir, "x.txt")])
                .contains("a bot file name ends in .wasm")
        );
        let other = bots_folder("other", &[("gamma.wasm", &alpha)]);
        assert_eq!(
            refused(&[
                "--bot".into(),
                flag(1, &dir, "alpha.wasm"),
                "--bot".into(),
                flag(2, &other, "gamma.wasm"),
            ]),
            "every --bot file must be in one folder"
        );
        vera20k_core::bot_files::set_bots_dir(None);
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(other);
    }

    /// The skirmish `args` seat, loaded, with its bots watched; `None`
    /// without the retail files.
    fn load(args: &Args) -> Option<(HeadlessScenario, Option<sim_bench_bots::BotWatch>)> {
        if std::env::var_os("RA2_DIR").is_none() {
            eprintln!("SKIPPED: needs RA2_DIR");
            return None;
        }
        let session = skirmish_session(args, 2).expect("the seats");
        let bots = sim_bench_bots::BotWatch::new(&session);
        let scene = load_skirmish(args, session).expect("the skirmish loads");
        Some((scene, bots))
    }

    fn skirmish(dir: &Path, bots: &[(usize, &str)]) -> Args {
        let mut flags = vec![
            "--ra2-dir".to_owned(),
            std::env::var("RA2_DIR").unwrap_or_default(),
            "--map".into(),
            "XMP03T4.MAP".into(),
            "--scenario".into(),
            "skirmish".into(),
            "--computers".into(),
            "2".into(),
        ];
        for (seat, file) in bots {
            flags.push("--bot".into());
            flags.push(flag(*seat, dir, file));
        }
        parse_args_from(flags.into_iter()).unwrap()
    }

    /// Two bots play a short skirmish; one traps on its fifth frame. Their
    /// lines name the seats, files and digests, the running bot's
    /// operations, the trap and its frame, the house's domains and what
    /// the bot gave its house; its log line comes out.
    #[test]
    #[ignore = "requires RA2_DIR"]
    fn bots_play_and_report_their_seats() {
        vera20k_core::util::test_fixture::on_game_stack(check_seat_reports);
    }

    fn check_seat_reports() {
        const FRAMES: u64 = 12;
        let _folder = BOTS_FOLDER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (alpha, beta) = (bot(NEVER), bot(5));
        let dir = bots_folder("play", &[("alpha.wasm", &alpha), ("beta.wasm", &beta)]);
        let args = skirmish(&dir, &[(1, "alpha.wasm"), (2, "beta.wasm")]);
        let Some((mut scene, bots)) = load(&args) else {
            return;
        };
        let mut bots = bots.expect("--bot seats bots");
        let mut out = Vec::new();
        bots.observe(&mut scene.runtime.simulation, 0, &mut out)
            .unwrap();
        for frame in 1..=FRAMES {
            scene
                .runtime
                .advance_frame_for_tooling(&[], SIM_TICK_MS)
                .expect("the frame");
            bots.observe(&mut scene.runtime.simulation, frame, &mut out)
                .unwrap();
        }
        bots.report(&scene.runtime.simulation, &mut out).unwrap();
        vera20k_core::bot_files::set_bots_dir(None);
        let _ = std::fs::remove_dir_all(dir);
        let out = String::from_utf8(out).unwrap();
        assert!(
            out.contains("module_log tick=1 alpha.wasm (seat 2): bench bot ready\n"),
            "{out}"
        );
        assert!(
            out.contains("module_log tick=1 beta.wasm (seat 3): bench bot ready\n"),
            "{out}"
        );
        let line = |prefix: &str| -> Vec<(String, String)> {
            let line = out
                .lines()
                .find(|line| line.starts_with(prefix))
                .unwrap_or_else(|| panic!("no {prefix:?} in {out}"));
            let (fields, reason) = line.split_once(" reason=").unwrap_or((line, ""));
            let mut fields: Vec<(String, String)> = fields
                .split(' ')
                .skip(1)
                .map(|field| {
                    let (key, value) = field.split_once('=').expect("key=value");
                    (key.to_owned(), value.to_owned())
                })
                .collect();
            if !reason.is_empty() {
                fields.push(("reason".into(), reason.into()));
            }
            fields
        };
        let field = |fields: &[(String, String)], key: &str| -> String {
            fields
                .iter()
                .find(|(listed, _)| listed == key)
                .unwrap_or_else(|| panic!("no {key} in {fields:?}"))
                .1
                .clone()
        };
        let alpha_line = line("bot seat=1 ");
        let keys: Vec<&str> = alpha_line.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "seat",
                "house",
                "launch_seat",
                "file",
                "sha256",
                "stopped",
                "stop_tick",
                "frames",
                "ops_p50",
                "ops_p99",
                "ops_max",
                "domains",
                "domains_seen",
                "reason"
            ]
        );
        assert_eq!(field(&alpha_line, "house"), "Computer1");
        assert_eq!(field(&alpha_line, "launch_seat"), "2");
        assert_eq!(field(&alpha_line, "file"), "alpha.wasm");
        assert_eq!(field(&alpha_line, "sha256"), sha256_hex(&alpha));
        assert_eq!(field(&alpha_line, "stopped"), "no");
        assert_eq!(field(&alpha_line, "stop_tick"), "-");
        assert_eq!(field(&alpha_line, "reason"), "-");
        assert_eq!(field(&alpha_line, "frames"), FRAMES.to_string());
        let ops: Vec<u64> = ["ops_p50", "ops_p99", "ops_max"]
            .map(|key| field(&alpha_line, key).parse().unwrap())
            .to_vec();
        assert!(
            ops[0] > 200 && ops[0] <= ops[1] && ops[1] <= ops[2],
            "{ops:?}"
        );
        assert_eq!(field(&alpha_line, "domains"), "0xf");
        assert_eq!(field(&alpha_line, "domains_seen"), "0xf");

        let beta_line = line("bot seat=2 ");
        assert_eq!(field(&beta_line, "house"), "Computer2");
        assert_eq!(field(&beta_line, "stopped"), "yes");
        assert_eq!(field(&beta_line, "stop_tick"), "5");
        assert_eq!(field(&beta_line, "frames"), "4");
        // Its claims went with it; it held them before.
        assert_eq!(field(&beta_line, "domains"), "0x0");
        assert_eq!(field(&beta_line, "domains_seen"), "0xf");
        let reason: String = serde_json::from_str(&field(&beta_line, "reason")).unwrap();
        assert!(
            reason.starts_with("the bot beta.wasm on seat 3 stopped in on_frame: "),
            "{reason}"
        );

        for seat in [1, 2] {
            assert_eq!(
                line(&format!("bot_audit seat={seat} ")),
                [
                    ("seat", seat.to_string()),
                    ("add_money", "1".into()),
                    ("add_money_credits", BONUS.to_string()),
                    ("ignore_prerequisites", "0".into()),
                    ("instant_production", "1".into()),
                    ("ignore_prerequisites_end", "0".into()),
                    ("instant_production_end", "0x1".into()),
                ]
                .map(|(key, value)| (key.to_owned(), value))
            );
        }
    }

    /// `--bot` plays the match a launch with the same bot seats plays, and
    /// two runs of it are the same; the run's frames watch the bot.
    #[test]
    #[ignore = "requires RA2_DIR"]
    fn bot_runs_repeat_and_match_the_launch() {
        vera20k_core::util::test_fixture::on_game_stack(check_repeatability);
    }

    fn check_repeatability() {
        const FRAMES: u64 = 30;
        let _folder = BOTS_FOLDER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let alpha = bot(NEVER);
        let dir = bots_folder("repeat", &[("alpha.wasm", &alpha)]);
        let args = skirmish(&dir, &[(2, "alpha.wasm")]);
        // Played as the run plays its frames, its bots watched after each.
        let hash = |scene: Option<(HeadlessScenario, Option<sim_bench_bots::BotWatch>)>| {
            let (mut scene, bots) = scene?;
            let seated = bots.is_some();
            let mut bench = Bench {
                capture: None,
                runtime: &mut scene.runtime,
                plan: &mut Plan::Skirmish(Vec::new()),
                tick_ms: SIM_TICK_MS,
                keep_frame: false,
                frame: None,
                copy_total: Duration::ZERO,
                copy_warmup: 0,
                paths: PathTotals::default(),
                watch: None,
                bots,
                ai_recorder: None,
            };
            let (_, frames) = run_frames(&mut bench, FRAMES, 0, 0, false);
            frames.expect("the frames");
            let bots = bench.bots.take();
            if seated {
                let mut out = Vec::new();
                let bots = bots.expect("the bots stay watched");
                bots.report(&scene.runtime.simulation, &mut out).unwrap();
                let out = String::from_utf8(out).unwrap();
                assert!(
                    out.contains(&format!(" stopped=no stop_tick=- frames={FRAMES} ")),
                    "{out}"
                );
            }
            Some(scene.runtime.simulation.state_hash())
        };
        let Some(first) = hash(load(&args)) else {
            return;
        };
        assert_eq!(hash(load(&args)), Some(first));
        // The launch seats the bot itself, from the same folder.
        let mut launch = battle_session(&args.map, &sim_bench_match::COMPUTER_ROSTER[..2]);
        launch
            .set_bot_seats(vec![vera20k_core::skirmish_launch::BotSeat {
                raw_slot_index: launch.opponents[1].raw_slot_index,
                file: "alpha.wasm".into(),
                sha256: sha256_hex(&alpha),
                policy: Default::default(),
            }])
            .unwrap();
        let plain = skirmish(&dir, &[]);
        let launched = load_skirmish(&plain, launch).expect("the launch loads");
        assert_eq!(hash(Some((launched, None))), Some(first));
        // Without the bot the match differs.
        assert_ne!(hash(load(&plain)), Some(first));
        vera20k_core::bot_files::set_bots_dir(None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
