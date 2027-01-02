//! Source-level guards for current engine ownership and dependency boundaries.
//!
//! LAYER_RULES forbids reverse production dependencies and the exception list is
//! empty. The scanner excludes tests.rs, *_tests.rs and #[cfg(test)] items;
//! cfg(any(test, feature = "test-support")) items are test-only too, since only
//! the client crate's dev-dependency enables vera20k-core's test-support feature.
//! cfg(any(test, debug_assertions)) remains production because debug builds use it.
//! A separate guard checks the entire sim tree, including tests, for upper-layer
//! references. Other guards pin frame API and raw INI walk callers and
//! AppState owner boundaries, and keep test fixtures out of `include_str!` and
//! `include_bytes!`. Determinism guards pin the engine files that read
//! platform- or process-dependent values (libm math, clocks, environment,
//! directory order, thread count) and the engine's per-client reads.
//! File size and aggregate world access counts are maintenance warnings.
//! An ownership guard keeps object-pass functions on the owners they use: one
//! that takes the world must justify that access or belong to the re-entrant core.
//!
//! The app pseudo-root matches crate::app paths and retired root app_* modules.
//! The ui rule also forbids the retired skirmish_scenarios root. These checks
//! preserve the current layout rather than describing future migration work.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Libtest captures eprintln! from passing tests. Keep maintenance feedback
/// visible in local and CI logs without making it a test failure.
fn advisory(message: std::fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stderr().lock(), "warning: architecture: {message}");
}

/// Workspace root (`CARGO_MANIFEST_DIR` is `src/architecture_guards`).
fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src/architecture_guards sits inside src/")
        .parent()
        .expect("src/ sits inside the workspace root")
}

/// Workspace `src/` directory.
fn src_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src/architecture_guards sits inside src/")
}

/// Directory under `src/` -> reference roots its production code must not
/// name. The simulation direction contract is in AGENTS.md; the remaining
/// rules preserve the established lower-layer boundaries.
const LAYER_RULES: &[(&str, &[&str])] = &[
    ("assets", &["sim", "rules", "map", "render", "ui", "app"]),
    ("util", &["sim", "rules", "map", "render", "ui", "app"]),
    ("rules", &["sim", "map"]),
    ("map", &["sim", "render", "app", "net", "ui"]),
    ("render", &["app"]),
    // render draws ui view models; ui stays render-agnostic.
    ("ui", &["app", "render", "skirmish_scenarios"]),
    ("sim", &["render", "ui", "audio", "net"]),
];

/// No production exceptions remain. Keep this inventory empty; new reverse
/// edges must be fixed at their owner rather than exempted from the guard.
const FROZEN_EXCEPTIONS: &[(&str, &str)] = &[];

#[test]
fn production_dependency_edges_match_frozen_ledger_inventory() {
    let src_root = src_root();
    let found = scan_forbidden_edges(&src_root);
    let expected: BTreeSet<(String, String)> = FROZEN_EXCEPTIONS
        .iter()
        .map(|(file, root)| (file.to_string(), root.to_string()))
        .collect();

    let unexpected: Vec<_> = found.difference(&expected).collect();
    let stale: Vec<_> = expected.difference(&found).collect();
    assert!(
        unexpected.is_empty(),
        "new forbidden production dependency edge(s): {unexpected:?}\n\
         The layer contract (AGENTS.md, architecture boundaries) forbids these \
         directions. Move the type/function to its owning layer instead of \
         importing upward; FROZEN_EXCEPTIONS only ever shrinks."
    );
    assert!(
        stale.is_empty(),
        "stale FROZEN_EXCEPTIONS entr(ies): {stale:?}\n\
         The edge no longer exists in production source. Delete the entry so \
         the ratchet tightens."
    );

    // The #1 invariant (AGENTS.md): sim never depends on presentation, audio,
    // or net in production. Zero exceptions, frozen or otherwise.
    assert!(
        !FROZEN_EXCEPTIONS.iter().any(|(f, _)| f.starts_with("sim/")),
        "sim/ may never appear in FROZEN_EXCEPTIONS"
    );
}

/// The Phase 1 chains and construction layers read admitted rules and topology.
/// Freeze the remaining raw simulation reads until their compatibility callers
/// can move to the corresponding owner. The budget must fall with removals.
#[test]
fn production_scenario_mode_reads_stay_behind_admission() {
    const COMPLETED_CHAINS: &[&str] = &[
        "sim/ai_base_building.rs",
        "sim/ai_base_site.rs",
        "sim/ares_tiberium_storage.rs",
        "sim/base_plan.rs",
        "sim/combat/base_defense_response/admission.rs",
        "sim/combat/base_defense_response.rs",
        "sim/combat/greatest_threat.rs",
        "sim/combat/world_fire.rs",
        "sim/combat/world_fire/admission_phases.rs",
        "sim/combat/world_fire/shot_phases.rs",
        "sim/crates/pickup.rs",
        "sim/crates/runtime.rs",
        "sim/house_strategy.rs",
        "sim/hunter_seeker.rs",
        "sim/light_sources.rs",
        "sim/mcv_deploy.rs",
        "sim/miner/miner_system.rs",
        "sim/miner/ore_scan.rs",
        "sim/ore_growth.rs",
        "sim/production/can_build.rs",
        "sim/production/production_repair.rs",
        "sim/production/production_sell.rs",
        "sim/team_script_vm/actions.rs",
        "sim/team_script_vm/ai_team_creation.rs",
        "sim/team_script_vm/membership.rs",
        "sim/team_script_vm/reinforcements.rs",
        "sim/world/aircraft_fire_location.rs",
        "sim/world/house_defeat.rs",
        "sim/world/idle_sleep.rs",
        "sim/world/lifecycle.rs",
        "sim/world/object_entry.rs",
        "sim/world/shroud_refresh.rs",
        "sim/world/world_spawn.rs",
    ];
    const LEGACY_READ_COUNT: usize = 15;

    let src_root = src_root();
    let mut forbidden = Vec::new();
    let mut remaining = Vec::new();
    for file in source_files(&src_root) {
        let Some(production) = &file.production else {
            continue;
        };
        let no_raw_reads = file.rel.starts_with("rules/")
            || file.rel.starts_with("map/")
            || COMPLETED_CHAINS.contains(&file.rel.as_str());
        let output = if no_raw_reads {
            &mut forbidden
        } else if file.rel.starts_with("sim/") {
            &mut remaining
        } else {
            continue;
        };
        for (line, method) in raw_scenario_mode_reads(production) {
            output.push(format!("{}:{line}: {method}", file.rel));
        }
    }
    let fix = "Use ScenarioSession::rule_policy() for gameplay, \
               execution_topology() for lockstep and the session's local-view owner for PlayerPtr. \
               Keep exact legacy mode reads at compatibility boundaries.";
    assert!(forbidden.is_empty(), "{fix}\n{}", forbidden.join("\n"));
    assert_eq!(
        remaining.len(),
        LEGACY_READ_COUNT,
        "{fix}\nReduce the raw-mode budget when removing a legacy read.\n{}",
        remaining.join("\n"),
    );
}

fn raw_scenario_mode_reads(production: &str) -> impl Iterator<Item = (usize, &'static str)> {
    ["game_mode", "game_mode_nonzero"]
        .into_iter()
        .flat_map(move |method| {
            production.match_indices(method).filter_map(move |(at, _)| {
                let before = production[..at].trim_end();
                let after = production[at + method.len()..].trim_start();
                if !(before.ends_with('.') || before.ends_with("::")) || !after.starts_with('(') {
                    return None;
                }
                let line = production.as_bytes()[..at]
                    .iter()
                    .filter(|&&byte| byte == b'\n')
                    .count();
                Some((line + 1, method))
            })
        })
}

/// Production and tooling advance through `SimRuntime`, which supplies the
/// match rules to the app frame. The rules supply its overlay types. Only
/// fixture adapters drive a frame with explicitly substituted inputs. Pin the
/// production call sites so new callers go through the bound runtime.
#[test]
fn master_frame_adapters_have_pinned_production_callers() {
    let src_root = src_root();
    let allowed: &[(&str, &[&str])] = &[
        ("advance_master_frame", &["sim/world/master_frame.rs"]),
        (
            "advance_app_frame",
            &["sim/world/master_frame.rs", "sim/runtime.rs"],
        ),
    ];
    let mut violations: Vec<String> = Vec::new();
    for file in source_files(&src_root) {
        let Some(production) = &file.production else {
            continue;
        };
        for (symbol, files) in allowed {
            if production.contains(symbol) && !files.contains(&file.rel.as_str()) {
                violations.push(format!("{}: {symbol}", file.rel));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "swappable-resource frame adapters referenced outside their pinned \
         production sites: {violations:?}\n\
         Production advances only through SimRuntime::advance_frame (F09); \
         gate new fixture callers with #[cfg(test)]."
    );
}

/// Stored INI text leaves `IniSection` through the `ini_value` readers and
/// two walks: `raw_entries` (copying or showing entries) and `registry_ids`
/// (registries `native_processing` rewrote). Their production call sites are
/// pinned by file and count; a new caller reads through a reader instead.
#[test]
fn raw_ini_walks_have_pinned_production_callers() {
    let src_root = src_root();
    let pinned: &[(&str, &[(&str, usize)])] = &[
        (
            "raw_entries",
            &[
                ("rules/ini_parser.rs", 1), // the definition
                // Copy Hotkey entries into the separate writable profile.
                ("app/persistence/keyboard.rs", 1),
                ("app/persistence/profile_file.rs", 1),
                // `ini-get --reader raw` and the presence report.
                ("asset_tools/verb_ini.rs", 1),
                // A random map export copies its sections as stored.
                ("map/map_export.rs", 1),
                // `[Colors]` entries copied into the processed registry.
                ("rules/native_processing/pass_processor.rs", 1),
                // Phobos `[AITargetTypes]`: each key is a type name whose
                // comma-separated list keeps INI order, so no named reader
                // can walk it.
                ("rules/ruleset/loading.rs", 1),
            ],
        ),
        (
            "registry_ids",
            &[
                ("rules/ini_parser.rs", 1), // the definition
                ("rules/ruleset/general/from_ini.rs", 1),
                // Includes parse_registry copying already resolved stored IDs.
                ("rules/ruleset/loading.rs", 2),
                // Finds registered SuperWeaponType sections for NPatch Action=.
                ("rules/npatch_switch.rs", 1),
                ("rules/smudge_type.rs", 1),
            ],
        ),
    ];
    let expected: BTreeSet<(String, &str, usize)> = pinned
        .iter()
        .flat_map(|&(symbol, files)| {
            files
                .iter()
                .map(move |&(file, count)| (file.to_string(), symbol, count))
        })
        .collect();
    let mut found = BTreeSet::new();
    for file in source_files(&src_root) {
        let Some(production) = &file.production else {
            continue;
        };
        for &(symbol, _) in pinned {
            let count = count_identifier(production, symbol);
            if count > 0 {
                found.insert((file.rel.clone(), symbol, count));
            }
        }
    }
    // Removing a caller is safe. Adding one, including an extra read at a
    // known site, still requires a review of the caller.
    let extra: Vec<_> = found
        .iter()
        .filter(|site| !reviewed_ini_site(site, &expected))
        .collect();
    assert!(
        extra.is_empty(),
        "unreviewed raw INI walks: {extra:?}. Read values through the `ini_value` readers."
    );
    if found != expected {
        let stale: Vec<_> = expected.difference(&found).collect();
        advisory(format_args!(
            "retire or reduce unused raw INI allowances: {stale:?}"
        ));
    }
}

fn reviewed_ini_site(
    (file, symbol, count): &(String, &str, usize),
    expected: &BTreeSet<(String, &str, usize)>,
) -> bool {
    expected
        .iter()
        .any(|(path, name, limit)| path == file && name == symbol && count <= limit)
}

#[test]
fn raw_ini_allowances_only_cover_reviewed_sites_and_counts() {
    let reviewed = BTreeSet::from([("reader.rs".to_owned(), "raw_entries", 2)]);
    let allowed = |path: &str, name: &str, count| {
        reviewed_ini_site(&(path.to_owned(), name, count), &reviewed)
    };
    assert!(allowed("reader.rs", "raw_entries", 2));
    assert!(allowed("reader.rs", "raw_entries", 1));
    assert!(!allowed("reader.rs", "raw_entries", 3));
    assert!(!allowed("other.rs", "raw_entries", 1));
    assert!(!allowed("reader.rs", "registry_ids", 1));
}

/// Command producers use the read-only authority projection. Native
/// House identity remains inside the engine and cannot authorize input.
#[test]
fn command_input_and_radar_do_not_read_raw_house_permissions() {
    let src_root = src_root();
    let files = source_files(&src_root);
    let tests = test_gated_files(files);
    let input_and_radar = [
        "app/input/",
        "render/radar/",
        "app/presentation/render/build_instances.rs",
        "sim/world/move_cell_input.rs",
    ];
    let raw = [
        "house_controls_selection",
        "house_is_human_player",
        "is_human_player_on",
        "native_player_identity",
        "NativePlayerIdentity",
        "local_shared_house_source",
        "control_scope_for_source",
        "entity_owned_by_id",
        "player_control",
    ];
    let mut violations = Vec::new();
    for file in files {
        if tests.contains(&file.rel)
            || !input_and_radar
                .iter()
                .any(|root| file.rel.starts_with(root))
        {
            continue;
        }
        let Some(production) = &file.production else {
            continue;
        };
        for symbol in raw {
            if count_identifier(production, symbol) != 0 {
                violations.push((file.rel.as_str(), symbol));
            }
        }
        if file.rel.starts_with("app/input/") {
            for symbol in ["techno_player_controllable", "techno_is_active"] {
                if count_identifier(production, symbol) != 0 {
                    violations.push((file.rel.as_str(), symbol));
                }
            }
        }
        if file.rel.starts_with("app/input/") || file.rel == "sim/world/move_cell_input.rs" {
            let compact: String = production.chars().filter(|c| !c.is_whitespace()).collect();
            for comparison in [
                "entity.owner()==",
                "entity.owner()!=",
                "==entity.owner()",
                "!=entity.owner()",
                "actor.owner()==issuing_house",
                "actor.owner()!=issuing_house",
            ] {
                if compact.contains(comparison) {
                    violations.push((file.rel.as_str(), comparison));
                }
            }
        }
        if file.rel.starts_with("render/radar/")
            || file.rel == "app/presentation/render/build_instances.rs"
        {
            for symbol in [
                "can_select",
                "can_order",
                "can_order_from",
                "can_manage",
                "can_manage_from",
                "local_command_house",
            ] {
                if count_identifier(production, symbol) != 0 {
                    violations.push((file.rel.as_str(), symbol));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "use projected command permission for input and native viewer identity for radar: {violations:?}"
    );
}

/// The engine's modules (vera20k-core and the crates split from it: util,
/// values, assets, rules and map), whose results every peer and platform must
/// share.
const ENGINE: &[&str] = &[
    "assets/",
    "headless_scenario/",
    "map/",
    "net/",
    "rules/",
    "sim/",
    "skirmish_launch/",
    "util/",
    "values/",
    "core_lib.rs",
    "rng_continuation.rs",
    "skirmish_modes.rs",
];

/// (path from `src/`, production text) of the engine's production files,
/// without the modules declared under a test gate.
fn engine_production_files() -> Vec<(&'static str, &'static str)> {
    production_files_in(ENGINE)
}

fn production_files_in(roots: &[&str]) -> Vec<(&'static str, &'static str)> {
    let src_root = src_root();
    let files = source_files(&src_root);
    let gated = test_gated_files(files);
    files
        .iter()
        .filter(|file| roots.iter().any(|root| file.rel.starts_with(root)))
        .filter(|file| !gated.contains(&file.rel))
        .filter_map(|file| Some((file.rel.as_str(), file.production.as_deref()?)))
        .collect()
}

/// Float functions whose last bits differ by platform, since Rust calls the
/// host's libm for them. Arithmetic and `sqrt` round exactly everywhere, and
/// the `libm` crate is the portable replacement.
const PLATFORM_MATH: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh", "asinh", "acosh",
    "atanh", "sin_cos", "exp", "exp2", "exp_m1", "ln", "ln_1p", "log", "log2", "log10", "powf",
    "powi", "cbrt", "hypot",
];

/// Engine reads whose answers can differ by platform, process or run, and
/// the files that make them. Each pinned use was reviewed: none reaches
/// simulation state, a state hash or the multiplayer checksum. A needle that
/// starts with `.` is a method call; any other is a whole identifier or path.
#[test]
fn engine_platform_and_process_reads_have_pinned_files() {
    let math: Vec<String> = PLATFORM_MATH
        .iter()
        .flat_map(|name| {
            [
                format!(".{name}("),
                format!("f32::{name}"),
                format!("f64::{name}"),
            ]
        })
        .collect();
    let groups: Vec<(&str, Vec<&str>)> = vec![
        ("platform math", math.iter().map(String::as_str).collect()),
        ("clock", vec!["Instant", "SystemTime", "UNIX_EPOCH"]),
        (
            "OS randomness",
            vec![
                "thread_rng",
                "OsRng",
                "getrandom",
                "fastrand",
                "rand::random",
            ],
        ),
        (
            "unseeded or unspecified hasher",
            vec![
                "DefaultHasher",
                "RandomState",
                "SipHasher",
                "FxHasher",
                "ahash",
            ],
        ),
        (
            "environment",
            vec![
                "env::var",
                "env::var_os",
                "env::vars",
                "env::vars_os",
                "env::args",
                "env::args_os",
            ],
        ),
        ("directory order", vec!["read_dir", "WalkDir"]),
        (
            "thread count or identity",
            vec![
                "available_parallelism",
                "current_num_threads",
                "current_thread_index",
                "thread::current",
                "ThreadId",
            ],
        ),
    ];
    let pinned: &[(&str, &[&str])] = &[
        (
            "platform math",
            &[
                // Bink audio decoding and team-color ramps are presentation.
                "assets/bink_audio.rs",
                "rules/house_colors.rs",
                // The retail sine table's own methods. AcosTable's asin build
                // clears every truncation boundary by 37,325 ulps or more.
                "util/retail_trig.rs",
            ],
        ),
        (
            "clock",
            &[
                // Saved-seed names, map cache ages, network transport and
                // logs. Crash reports, event queries, diagnostic exports
                // and the watchdog's stall clock never feed simulation state.
                "map/rmg/saved_seeds.rs",
                "map/source/cache.rs",
                "net/live_commands/sequenced.rs",
                "net/relay_probes.rs",
                "net/udp.rs",
                "net/web_socket.rs",
                "util/crash/mod.rs",
                "util/crash/breadcrumbs.rs",
                "util/crash/unix.rs",
                "util/diagnostics/events.rs",
                "util/diagnostics/export.rs",
                // The desktop Discord worker uses a deadline for IPC replies.
                // Only the local worker waits. Game ticks never read this clock.
                "util/discord_ipc.rs",
                "util/logging.rs",
                "util/logging_telemetry.rs",
"util/observability.rs",
                // The age of a note on an online match a game went away from.
                "util/match_exit.rs",
                // Only the local launcher's reconnect offer uses this file's
                // heartbeat and expiry. Neither enters simulation or checksums.
                "util/match_rejoin.rs",
                // The browser file system's modification times.
                "util/file_system.rs",
                // A mod append checks directory modification times to detect
                // an edit while it stages the new files, and a download clears
                // what an install left a day ago.
                "util/mod_package.rs",
                // Opt-in frame timing that no hash reads; path budgets count
                // search steps, not time.
                "sim/frame_profile.rs",
                "sim/movement/path_batch.rs",
                "sim/world/hash_profile.rs",
                "sim/world/per_cell_profile.rs",
                "sim/world/unit_ai_profile.rs",
                // Player save-file timestamps and conversion backup ids; never
                // read by simulation state, hashes or multiplayer checksums.
                "sim/snapshot/repository.rs",
                // An off-thread guest's timings for its log line, and how long
                // the bridge waits on its program. An answer reaches the
                // match only as an order the game thread checks and queues.
                "sim/ext_modules/offline_async.rs",
                "sim/ext_modules/offline_async/external_bridge.rs",
            ],
        ),
        (
            "environment",
            &[
                // Tool and settings paths, and the log filter.
                "assets/xcc_database.rs",
                "sim/parity_digest.rs",
                "util/config.rs",
                // One-shot startup launcher sign-in ticket for the online lobby.
                "util/launch_ticket.rs",
                // Crash/event metadata, diagnostic export metadata and the
                // diagnostic-mode switch; none reaches simulation state.
                "util/crash/mod.rs",
                "util/crash/windows.rs",
                "util/diagnostics/events.rs",
                "util/diagnostics/export.rs",
                "util/diagnostics/mode.rs",
                // Runtime and temporary directories locate the user's Discord
                // socket. They do not supply any game or simulation settings.
                "util/discord_ipc.rs",
                "util/logging.rs",
                // Switches that only remove debug assertions.
                "util/debug_checks.rs",
                "sim/world/master_frame.rs",
                // The idle-sleep switch for fault reports: sleeping leaves
                // results unchanged, and the hash and saves read a sleeper as
                // settled.
                "sim/world/idle_sleep.rs",
            ],
        ),
        (
            "directory order",
            &[
                // The listing owner. Archives and loose files register in NTFS
                // or byte order.
                "util/file_system.rs",
                "assets/asset_manager/loose.rs",
                "assets/asset_manager/mounting.rs",
                "util/case_insensitive_path.rs",
                // DLL filenames merge by resource slot in any order. Conflicts
                // cancel the slot and exceeding the read budget rejects the scan.
                "assets/mod_filenames.rs",
                // Menu lists and map cache eviction.
                "map/rmg/saved_seeds.rs",
                "map/scenario_sources.rs",
                "map/source/cache.rs",
                // Old log archives are pruned by sorted name; crash reports and
                // diagnostic exports also sort their own directory listings.
                "util/crash/mod.rs",
                "util/crash/analysis.rs",
                "util/crash/history.rs",
                "util/diagnostics/export.rs",
                "util/logging.rs",
                // Notes on online matches games went away from, told to the
                // lobby newest first.
                "util/match_exit.rs",
                // Mod package staging: the game-root check asks whether any
                // entry is an asset, parts are sorted by name before they
                // merge, and copies land at their own names.
                "util/mod_package.rs",
                // Play Profiles menu listing (`PlayProfiles/`), sorted by name
                // and id; never read by simulation state, hashes or checksums.
                "util/play_profiles.rs",
                // Player save browser listing (`SaveRepository`); never read by
                // simulation state, hashes or multiplayer checksums.
                "sim/snapshot/repository.rs",
                // The Bots folder's listing for Skirmish and the probe, sorted
                // by name; a launch names its bots by file and digest.
                "skirmish_launch/bot_files.rs",
            ],
        ),
        (
            "thread count or identity",
            &[
                // Results keep item order whatever the thread count.
                "sim/parallel.rs",
                // Log lines include the emitting thread's name; panic logs
                // detect the main thread for fatal-dialog routing only.
                "util/logging.rs",
            ],
        ),
    ];
    let expected: BTreeSet<(&str, &str)> = pinned
        .iter()
        .flat_map(|&(group, files)| files.iter().map(move |&file| (group, file)))
        .collect();
    let mut found = BTreeSet::new();
    for (file, production) in engine_production_files() {
        for (group, needles) in &groups {
            let mentions = |needle: &&str| {
                if needle.starts_with('.') {
                    production.contains(*needle)
                } else {
                    count_identifier(production, needle) > 0
                }
            };
            if needles.iter().any(mentions) {
                found.insert((*group, file));
            }
        }
    }
    assert_eq!(
        found, expected,
        "engine code reads a platform- or process-dependent value outside its \
         pinned files, or a pin is stale. Simulation inputs are SimFixed, the \
         retail tables, the `libm` crate, the seeded scenario RNG and the frame \
         count; pin a file only when its use reaches no simulation state, hash \
         or multiplayer checksum."
    );
}

/// Engine reads of what differs per client: PlayerPtr (`current_house`), the
/// observer Houses, IsHumanPlayer (`0x0050B6F0`, `is_human_player` and its
/// `house_is_human_player` wrapper), Techno+0x41A and +0x41B
/// (`owned_by_current_house`, `discovered_by_current_house`), the local
/// player's name and defeat, and what that player has selected. In a network
/// game no decision every peer shares may depend on them;
/// `shared_owned_by_current_house` and HasOccurred53 show the adaptation.
/// Each read pinned here, by file and count, was reviewed: it feeds drawing,
/// sound, EVA, input or the selection itself, runs in campaigns only, is
/// network-adapted, or is unreachable.
#[test]
fn engine_per_client_reads_have_pinned_callers() {
    let pinned: &[(&str, &[(&str, usize)])] = &[
        (
            "current_house",
            &[
                ("sim/anim_class/spawn.rs", 1),
                // Campaign clock and Engineer cursor only. Network games
                // always read the requested house's own last sight sample.
                ("sim/bomb.rs", 1),
                ("sim/campaign_carry_over.rs", 2),
                ("sim/cheats.rs", 1),
                ("sim/cloak_disguise.rs", 2),
                ("sim/combat/aircraft_release.rs", 1),
                ("sim/combat/world_fire.rs", 1),
                // Campaign Money crates pay PlayerPtr (0x004824B0): mode 0 only.
                ("sim/crates/pickup.rs", 1),
                ("sim/flashing.rs", 1),
                ("sim/house_diplomacy.rs", 1),
                ("sim/miner/ore_scan.rs", 1),
                ("sim/production/factory_lifecycle.rs", 4),
                // The per-factory QUEUE's local begin notice, as the stock
                // PRODUCE's (`enqueue_selected`): sidebar feedback only.
                ("sim/production/per_factory.rs", 1),
                ("sim/production/production_placement.rs", 4),
                ("sim/production/production_tech.rs", 1),
                // Local player house for sprite-atlas IsVeins palette key
                // selection (presentation only).
                ("sim/render_view.rs", 1),
                ("sim/scenario_bootstrap.rs", 3),
                ("sim/scenario_bootstrap/launch_houses.rs", 2),
                // Local identity owner, legacy restoration, accessor, and
                // observer-view presentation helpers (`is_observer_view`,
                // `active_player_view_house`).
                ("sim/scenario_session.rs", 6),
                // Cheat input reads the local player only in offline skirmish.
                ("sim/skirmish_cheats.rs", 1),
                ("sim/snapshot/simulation_restore.rs", 2),
                // A base its player takes back answers to their keys on their
                // machine alone: `player_control`, outside the shared hash.
                // And whose signs this machine's game sends: the shared rules
                // read them once they come back as orders. And whether the
                // match has let this machine's player go, so its game closes.
                ("sim/stand_in.rs", 5),
                // Ares IsTimerVisible (10032E80): whether the local player
                // sees a Super's timer line; only the timer drawing asks.
                ("sim/superweapon/ares_presentation.rs", 1),
                ("sim/superweapon/lightning_storm.rs", 1),
                // building_super_charges: whose providers draw the countdown
                // labels, and which lines an enemy's building may show; only
                // the label capture (HudFacts) asks, which feeds drawing.
                ("sim/superweapon/mod.rs", 1),
                // The stock and Ares launches name the local player as the
                // reveal's notification viewer; `reveal_notifies_viewer`
                // reads it only outside a network game.
                ("sim/superweapon/psychic_reveal.rs", 2),
                ("sim/team_script_vm/actions.rs", 1),
                ("sim/team_script_vm/reinforcements.rs", 2),
                // A Temporal erase deselects its victim only with a current
                // House (0x0071B167). Every game client has one; only
                // headless runs skip it, and the selection is per client.
                ("sim/temporal.rs", 1),
                ("sim/trigger_runtime/events.rs", 1),
                ("sim/world/aircraft_fire_location.rs", 1),
                // AtlasWorld adapter exposing the local player house for
                // presentation-only IsVeins palette key selection.
                ("sim/world/atlas_world.rs", 2),
                ("sim/world/camera_home.rs", 2),
                ("sim/world/command_schedule.rs", 2),
                ("sim/world/fog_objects.rs", 1),
                ("sim/world/gap_generator.rs", 1),
                ("sim/world/house_defeat.rs", 8),
                ("sim/world/house_sight.rs", 3),
                ("sim/world/jumpjet_cruise.rs", 1),
                ("sim/world/lifecycle/discovery.rs", 5),
                ("sim/world/lifecycle/limbo.rs", 1),
                ("sim/world/lifecycle/reveal.rs", 1),
                ("sim/world/object_sight.rs", 4),
                ("sim/world/object_turn.rs", 1),
                ("sim/world/planning.rs", 2),
                // Phobos warhead CreateGap and Reveal (Detonate.cpp:51..80,
                // 156..199) select the local player's shroud map: per-client
                // shroud state, outside the shared simulation hash.
                ("sim/world/shroud_refresh.rs", 15),
                ("sim/world/sim_combat_commit.rs", 1),
                ("sim/world/sim_frame_upkeep.rs", 1),
                ("sim/world/sim_house_ownership.rs", 3),
                ("sim/world/sim_map_services.rs", 1),
                ("sim/world/sim_state_access.rs", 1),
                ("sim/world/techno_ai/common_body.rs", 1),
                ("sim/world/techno_ai/mission_handlers.rs", 1),
                ("sim/world/techno_ai_cloak.rs", 3),
                ("sim/world/world_commands.rs", 2),
                // Includes the Ares Guard key's own-actor check (1005CAF0)
                // in the input producer `area_guard_key_command`.
                ("sim/world/world_commands/records.rs", 1),
                ("sim/world/world_commands/selection.rs", 1),
                ("sim/world/world_orders.rs", 1),
                ("sim/world/world_spawn.rs", 1),
                ("sim/world/world_spawn/construction.rs", 1),
                ("sim/world/world_spawn/wall_unlimbo.rs", 1),
            ],
        ),
        (
            "observer_houses",
            &[
                ("sim/scenario_session.rs", 1),
                ("sim/snapshot/simulation_restore.rs", 1),
                // `only_ai_play` asks offline whether the match seats an
                // observer at all; a single-player match has no peers.
                ("sim/world/house_defeat.rs", 1),
            ],
        ),
        (
            "is_observer_house",
            &[
                // Offline trainer refuses a local observer, as skirmish_cheats does.
                ("sim/cheats.rs", 1),
                // An observer's House never chooses a dropship loadout; each
                // peer holds the same observer list from the room.
                ("sim/dropship_loadout.rs", 1),
                // A client module's message from an observer is dropped;
                // each peer holds the same observer list from the room.
                ("sim/ext_modules/messages.rs", 1),
                // Accessor plus observer-view presentation helpers
                // (`is_observer_view`, `active_player_view_house`).
                ("sim/scenario_session.rs", 3),
                ("sim/score.rs", 1),
                // The same offline command refuses a local observer.
                ("sim/skirmish_cheats.rs", 1),
                // An observer has no base to hand over or to lose while they
                // are away, or to come back to, and is nobody's teammate; each
                // peer holds the same observer list from the room.
                ("sim/stand_in.rs", 5),
                // IsTimerVisible's observer case, as for `current_house`.
                ("sim/superweapon/ares_presentation.rs", 1),
                // Phobos ApplyLinkedSW skips the current observer before rolls;
                // each peer holds the same observer list from the room.
                ("sim/superweapon/phobos_launch.rs", 1),
                ("sim/superweapon/mod.rs", 1),
                // Telemetry reports mark seated observers passive so dashboard
                // tables exclude them from combatant party rows.
                ("sim/telemetry.rs", 1),
                // Phobos action 506's random player is never an observer's
                // House; each peer holds the same observer list from the room.
                ("sim/trigger_runtime/actions.rs", 1),
                // The third is `only_ai_play`: it asks of every House,
                // and each peer holds the same observer list from the room.
                ("sim/world/house_defeat.rs", 3),
                // LAN AI-only observer matches keep their seated observer host
                // eligible as network timing publisher after frame-1 defeat;
                // every peer shares the same observer list from room launch.
                ("sim/world/network_commands.rs", 1),
                // An observer who leaves has no base to lose, by that same
                // list.
                ("sim/world/world_commands.rs", 1),
            ],
        ),
        (
            "is_human_player",
            &[
                ("sim/world/crash.rs", 1),
                ("sim/world/sim_house_ownership.rs", 1),
                ("sim/world/world_orders.rs", 2),
            ],
        ),
        (
            "house_is_human_player",
            &[
                ("sim/building_art.rs", 3),
                ("sim/building_entry.rs", 2),
                ("sim/building_power.rs", 3),
                ("sim/capture_manager.rs", 2),
                ("sim/combat/destruction_effects.rs", 2),
                ("sim/combat/parasite.rs", 3),
                ("sim/combat/receiver_death.rs", 1),
                ("sim/combat/techno_death.rs", 2),
                ("sim/combat/world_receiver.rs", 1),
                // The yellow VoiceFeedback line (sound, on the unhashed Main
                // RNG), and the selection a dying selected unit (0x00737C98)
                // hands its escapees: this client's own; the Selected event
                // that follows is raised offline only (`object_select`).
                ("sim/combat/world_receiver/entity_phases.rs", 2),
                // Campaign Money crates (0x004824A7): mode 0 only, where it
                // reads the House's own control flags.
                ("sim/crates/pickup.rs", 2),
                ("sim/docking/hospital.rs", 2),
                ("sim/flashing.rs", 1),
                ("sim/infantry.rs", 2),
                ("sim/movement/per_cell.rs", 2),
                // Process's deselect over the player's shroud (0x007290F6).
                ("sim/movement/tunnel_process.rs", 2),
                ("sim/passenger.rs", 2),
                ("sim/production/can_build.rs", 2),
                ("sim/production/production_repair.rs", 2),
                ("sim/production/production_sell.rs", 2),
                ("sim/reverse_engineering.rs", 2),
                ("sim/world/camera_home.rs", 2),
                ("sim/world/fly_process.rs", 2),
                // The client boundaries' view (`ClientWorld`).
                ("sim/world/frame_effects.rs", 2),
                ("sim/world/house_sight.rs", 1),
                ("sim/world/lifecycle/detach.rs", 2),
                // The re-export of the converted function.
                ("sim/world/mod.rs", 1),
                ("sim/world/planning.rs", 2),
                ("sim/world/shroud_refresh.rs", 2),
                ("sim/world/techno_ai/common_body.rs", 2),
                // Native Techno control/active checks and the infiltrate cue.
                ("sim/world/world_orders.rs", 5),
            ],
        ),
        (
            "owned_by_current_house",
            &[
                ("sim/cloak_disguise_state.rs", 13),
                ("sim/combat/greatest_threat.rs", 1),
                ("sim/game_entity_state.rs", 3),
                ("sim/miner/ore_scan.rs", 1),
                // Whether the local player sees a Techno's glow: Ares'
                // ShouldDraw hooks (100477D0, 10047470) ask VisualCharacter,
                // which reads +0x41A. Only the A-plane draw list
                // (`alpha_shape_draws`) asks.
                ("sim/world/alpha_shape.rs", 1),
                ("sim/world/camera_home.rs", 1),
                ("sim/world/lifecycle/discovery.rs", 2),
                ("sim/world/lifecycle_state.rs", 7),
                ("sim/world/object_entry.rs", 1),
            ],
        ),
        (
            "discovered_by_current_house",
            &[
                ("sim/combat/greatest_threat.rs", 1),
                ("sim/combat/world_fire.rs", 1),
                ("sim/house_state.rs", 5),
                ("sim/power_system.rs", 2),
                ("sim/production/production_tech.rs", 1),
                ("sim/trigger_runtime/events.rs", 1),
                ("sim/world/lifecycle/discovery.rs", 3),
                ("sim/world/lifecycle/reveal.rs", 1),
                ("sim/world/lifecycle_state.rs", 6),
                ("sim/world/shroud_refresh.rs", 1),
                ("sim/world/sim_frame_upkeep.rs", 1),
                ("sim/world/world_commands/selection.rs", 1),
                ("sim/world/world_hash.rs", 1),
            ],
        ),
        // What this player has selected. Every other machine has nothing
        // selected for that player, so an order that depends on it is made
        // where the player gives it (the key handlers in `app/input`), never
        // while the simulation carries one out.
        (
            "is_selected",
            &[
                // Units a collapsing building throws out stay selected.
                ("sim/ares_rubble.rs", 2),
                // Mind-control lines, drawn only.
                ("sim/capture_manager.rs", 2),
                // Whether to select a parasite again when it comes out; the
                // hash leaves that memo out.
                ("sim/combat/parasite.rs", 1),
                // Survivors of a selected unit are selected in its place.
                ("sim/combat/receiver_death.rs", 1),
                // Phobos UnlimboDetonate.KeepSelected records whether the
                // limbo launcher was selected on this client; the selection
                // memo is per-client and outside the shared hash.
                ("sim/combat/world_fire.rs", 1),
                ("sim/combat/world_receiver/entity_phases.rs", 1),
                // The column's own readers and its save record.
                ("sim/entity_store/components.rs", 2),
                ("sim/game_entity/wire.rs", 1),
                // The idle comment (sound, on the unhashed Main RNG).
                ("sim/infantry.rs", 1),
                // A selected host's Kratos gifts are selected too.
                ("sim/kratos_attach_effect.rs", 1),
                // Losing power or an EMP doesn't deselect its victim.
                ("sim/powered_unit.rs", 1),
                // Planning mode: partners are selected together, routes drawn.
                ("sim/world/follow_ups.rs", 1),
                ("sim/world/planning.rs", 2),
                // Deselects what the player's shroud covers.
                ("sim/world/shroud_refresh.rs", 1),
                ("sim/world/world_commands/selection.rs", 5),
                // A unit stays selected when it deploys or packs up.
                ("sim/world/world_spawn.rs", 2),
            ],
        ),
        (
            "selected_ids",
            &[
                // The offline trainer's promotion, and the debug event log.
                ("sim/cheats.rs", 2),
                ("sim/entity_store/components.rs", 1),
                // A path search's own list of peers, not the player's.
                ("sim/movement/path_markers.rs", 2),
            ],
        ),
        (
            "first_selected_id",
            &[
                ("sim/entity_store/components.rs", 1),
                ("sim/world/world_commands/selection.rs", 3),
            ],
        ),
        (
            "selected_or_on_mission_ids",
            &[
                ("sim/entity_store/components.rs", 1),
                // Which planned routes to draw.
                ("sim/world/planning.rs", 1),
            ],
        ),
        (
            "local_view_identity",
            &[
                ("sim/scenario_session.rs", 1),
                ("sim/world/command_schedule.rs", 1),
            ],
        ),
        (
            "local_player_name",
            &[("sim/snapshot/scenario_resources.rs", 6)],
        ),
        (
            "local_player_defeated",
            &[
                ("sim/house_diplomacy.rs", 2),
                ("sim/superweapon/lightning_storm.rs", 3),
                // The client boundaries' view (`ClientWorld`).
                ("sim/world/frame_effects.rs", 2),
                ("sim/world/house_defeat.rs", 3),
                // The re-export of the converted function.
                ("sim/world/mod.rs", 1),
                ("sim/world/sim_house_ownership.rs", 2),
            ],
        ),
    ];
    let expected: BTreeSet<(&str, &str, usize)> = pinned
        .iter()
        .flat_map(|&(symbol, files)| {
            files
                .iter()
                .map(move |&(file, count)| (file, symbol, count))
        })
        .collect();
    let mut found = BTreeSet::new();
    for (file, production) in engine_production_files() {
        for &(symbol, _) in pinned {
            let count = count_identifier(production, symbol);
            if count > 0 {
                found.insert((file, symbol, count));
            }
        }
    }
    assert_eq!(
        found, expected,
        "engine code reads a per-client value outside its pinned sites, or a \
         pin is stale. In a network game a decision every peer shares (state, \
         RNG draws, hashed fields) must not depend on it: keep the read to \
         drawing, sound or input, or adapt it as `shared_owned_by_current_house` \
         does, then update the pin."
    );
}

/// Capability tokens (`sim::authority_tokens`) and the spawn identity are
/// minted with `issue()`, which sim-world makes public so the runtime owners
/// across the crate line can reach it. Each pinned file is an owner its type
/// names: a new issuer is a new writer of the state the token gates.
#[test]
fn authority_token_issuers_are_pinned() {
    let pinned: &[(&str, &[(&str, usize)])] = &[
        (
            "AirMembershipAuthority",
            &[("sim/entity_store/indexes.rs", 1)],
        ),
        (
            "AnimHolderAuthority",
            &[
                ("sim/entity_store/indexes.rs", 1),
                ("sim/entity_store/parasite.rs", 1),
            ],
        ),
        (
            "LiveTypeStore",
            &[("sim/game_entity/type_conversion.rs", 1)],
        ),
        (
            "OwnerChangeAuthority",
            &[("sim/entity_store/indexes.rs", 1)],
        ),
        // Fresh spawns, the diagnostics spawn and the generated init rows.
        ("SpawnIdentity", &[("sim/world/world_spawn.rs", 3)]),
        ("TrackingWrite", &[("sim/house_tracking.rs", 1)]),
        (
            "TypeProjectionWrite",
            &[
                ("sim/world/world_spawn/construction.rs", 1),
                ("sim/world/world_spawn/construction_entity.rs", 1),
            ],
        ),
        ("UnreadNamesAuthority", &[("sim/entity_store.rs", 2)]),
    ];
    let expected: BTreeSet<(&str, &str, usize)> = pinned
        .iter()
        .flat_map(|&(token, files)| files.iter().map(move |&(file, count)| (file, token, count)))
        .collect();
    let mut found = BTreeSet::new();
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        for &(token, _) in pinned {
            let call = format!("{token}::issue(");
            let bytes = production.as_bytes();
            let count = production
                .match_indices(&call)
                .filter(|&(at, _)| {
                    at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_')
                })
                .count();
            if count > 0 {
                found.insert((file.rel.as_str(), token, count));
            }
        }
    }
    assert_eq!(
        found, expected,
        "a capability token or spawn identity is issued outside its pinned \
         owners, or a pin is stale. Route the write through the owner that \
         issues it, or review the new issuer and pin it here."
    );
}

/// `GameEntity::attachments_mut` and `Attachments::emp_mut` allocate
/// the attachment box (and the slot behind it) on first use, so a caller
/// that only needed a read would change save bytes and state hashes
/// (upstream fix ccda54aa5a). sim-world makes them public for the
/// runtime owners; each caller here writes state it owns. Foot air
/// moved to the `EntityStore` column, so `foot_air_mut` is gone.
#[test]
fn allocating_attachment_handouts_have_pinned_callers() {
    let pinned: &[(&str, &[(&str, usize)])] = &[
        (
            "attachments_mut",
            &[
                // The attachment owner and the sim-world writers it serves.
                ("sim/game_entity/attachments.rs", 7),
                ("sim/game_entity/emp_entity.rs", 4),
                ("sim/game_entity/fixtures.rs", 2),
                ("sim/game_entity_state.rs", 3),
                // Ares EMP (`game_entity::emp`): every use writes Techno+504
                // or the held sparkle after deciding to change it.
                ("sim/game_entity/emp.rs", 6),
            ],
        ),
        (
            "emp_mut",
            &[
                ("sim/game_entity/emp.rs", 6),
                ("sim/game_entity_state.rs", 1),
            ],
        ),
    ];
    let expected: BTreeSet<(&str, &str, usize)> = pinned
        .iter()
        .flat_map(|&(handout, files)| {
            files
                .iter()
                .map(move |&(file, count)| (file, handout, count))
        })
        .collect();
    let mut found = BTreeSet::new();
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        for handout in ["attachments_mut", "emp_mut"] {
            let count = count_identifier(production, handout);
            if count > 0 {
                found.insert((file.rel.as_str(), handout, count));
            }
        }
    }
    assert_eq!(
        found, expected,
        "an allocating attachment handout has a caller outside its pinned \
         owners, or a pin is stale. Read through the non-allocating getter \
         unless the caller writes, then pin it here."
    );
}

/// Voxel recoil lives only in the `Columns` column
/// (`sim/entity_store/voxel_recoil.rs`). `Attachments` no longer carries
/// it, and no other production file defines a `voxel_recoil*` accessor:
/// readers and writers go through the store.
#[test]
fn voxel_recoil_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                !production.contains("voxel_recoil:")
                    && !production.contains(".voxel_recoil")
                    && !production.contains("voxel_recoil::"),
                "{} still references Attachments.voxel_recoil",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        if file.rel.as_str() != "sim/entity_store/voxel_recoil.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn voxel_recoil",
                "fn fire_voxel_recoil",
                "fn record_phobos_voxel_recoil",
                "fn update_voxel_recoil",
                "fn initialize_voxel_recoil",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Rocking lives only in the `Columns` column
/// (`sim/entity_store/rocking.rs`). `Attachments` no longer carries
/// it, and no other production file defines a rocking accessor:
/// readers and writers go through the store. The pure
/// `impulse`/`ion_blast` owners and the `rocking_state` state methods
/// keep their own signatures; the store module is their only
/// production caller.
#[test]
fn rocking_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                !production.contains("rocking:")
                    && !production.contains(".rocking")
                    && !production.contains("rocking::"),
                "{} still references Attachments.rocking",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::rocking` is a delegate to the column.
        if file.rel.as_str() != "sim/entity_store/rocking.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn rocking(",
                "fn rocking_mut(",
                "fn rocking_if_stored_mut(",
                "fn set_rocking(",
                "fn with_rocking_slot(",
                "fn update_rocking(",
                "fn rocking_updates(",
                "fn rocking_angles_native(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Berserk lives only in the `Columns` column
/// (`sim/entity_store/berserk.rs`). `Attachments` no longer carries
/// it, and no other production file defines a berserk accessor:
/// readers and writers go through the store. The pure `BerserkState`
/// state methods in `combat/state.rs` keep their own signatures; the
/// store module is their only production caller.
#[test]
fn berserk_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                !production.contains("berserk:") && !production.contains(".berserk"),
                "{} still references Attachments.berserk",
                file.rel
            );
            assert!(
                !production.contains("gattling:")
                    && !production.contains(".gattling")
                    && !production.contains("gattling::"),
                "{} still references Attachments.gattling",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::berserk` is a delegate to the column.
        // `combat/state.rs` owns the pure `BerserkState` transitions.
        // `gattling_state.rs` state methods and `combat/gattling.rs`
        // pure owners keep their own signatures.
        if file.rel.as_str() != "sim/entity_store/berserk.rs"
            && file.rel.as_str() != "sim/entity_store/gattling.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "sim/combat/state.rs"
            && file.rel.as_str() != "sim/combat/gattling_state.rs"
            && file.rel.as_str() != "sim/combat/gattling.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn berserk(",
                "fn berserk_mut(",
                "fn berserk_if_stored_mut(",
                "fn count_down_berserk(",
                "fn gattling(",
                "fn gattling_at(",
                "fn gattling_is_stored(",
                "fn gattling_mut(",
                "fn gattling_stored_mut(",
                "fn gattling_sparse_at(",
                "fn gattling_if_stored_mut(",
                "fn set_gattling(",
                "fn clear_gattling_stage",
                "fn resume_gattling_report_loop(",
                "fn idle_decay_gattling(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Low-bridge tube state lives only in the `Columns` column
/// (`sim/entity_store/low_bridge_tube.rs`). `Attachments` no longer
/// carries it, and no other production file defines a tube accessor:
/// readers and writers go through the store. `walks.rs`
/// `LiveSlot::low_bridge_tube_state` is a delegate to the column. The
/// pure `movement/state.rs` state methods and the `tube_movement`
/// owner keep their own signatures; the store module is their only
/// production caller. The legacy `active_tube` funnel
/// (`tube_movement_entity.rs`) has been deleted with its consumers.
#[test]
fn low_bridge_tube_state_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                !production.contains("low_bridge_tube_state:")
                    && !production.contains(".low_bridge_tube_state"),
                "{} still references Attachments.low_bridge_tube_state",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::low_bridge_tube_state` is a delegate.
        if file.rel.as_str() != "sim/entity_store/low_bridge_tube.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "sim/movement/state.rs"
            && file.rel.as_str() != "sim/movement/tube_movement.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn low_bridge_tube_state(",
                "fn set_low_bridge_tube_state(",
                "fn active_tube(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Kratos aircraft attitude lives only in the `Columns` column
/// (`sim/entity_store/kratos_aircraft_attitude.rs`). `Attachments`
/// no longer carries it, and no other production file defines a
/// kratos-attitude accessor: readers and writers go through the
/// store. `walks.rs` `LiveSlot::kratos_aircraft_attitude` is a
/// delegate to the column. The `KratosAircraftAttitude` state
/// methods and the `kratos_attitude` owner keep their own signatures;
/// the store module is their only production caller for the column.
#[test]
fn kratos_aircraft_attitude_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                // The value-less `_kratos_aircraft_attitude` ghost tag
                // (leading underscore) is pinned and stays; only the
                // bare `Attachments` field is forbidden.
                !production.contains("\n    kratos_aircraft_attitude:")
                    && !production.contains(".kratos_aircraft_attitude"),
                "{} still references Attachments.kratos_aircraft_attitude",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::kratos_aircraft_attitude` is a delegate.
        if file.rel.as_str() != "sim/entity_store/kratos_aircraft_attitude.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
            // `ObjectType::kratos_aircraft_attitude` is the INI data
            // accessor (`KratosAircraftAttitudeData`), not the column.
            && file.rel.as_str() != "rules/object_type/queries.rs"
        {
            for accessor in [
                "fn kratos_aircraft_attitude(",
                "fn set_kratos_aircraft_attitude(",
                "fn clear_kratos_aircraft_attitude(",
                "fn kratos_aircraft_pitch(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Foot air lives only in the `Columns` column
/// (`sim/entity_store/foot_air.rs`). `Attachments` no longer carries
/// it, and no other production file defines a foot-air accessor:
/// readers and writers go through the store. `walks.rs`
/// `LiveSlot::foot_air` is a delegate to the column, and
/// `sim/game_entity/foot_air_state.rs` keeps the pure state's own
/// field accessors; the store module is their only production
/// caller for the column.
#[test]
fn foot_air_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                !production.contains("\n    foot_air:")
                    && !production.contains(".foot_air"),
                "{} still references Attachments.foot_air",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::foot_air` is a delegate, and
        // `foot_air_state.rs` owns the pure state's accessors.
        if file.rel.as_str() != "sim/entity_store/foot_air.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "sim/game_entity/foot_air_state.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn foot_air(",
                "fn foot_air_at(",
                "fn foot_air_value(",
                "fn foot_air_value_at(",
                "fn foot_air_slot_at(",
                "fn air_tracker_cell(",
                "fn air_tracker_cell_at(",
                "fn air_slot_cell(",
                "fn air_slot_cell_at(",
                "fn air_spatial_bucket(",
                "fn air_spatial_bucket_at(",
                "fn air_spatial_enter_order(",
                "fn air_spatial_enter_order_at(",
                "fn retain_air_tracker_cell(",
                "fn occupy_air_slot(",
                "fn set_air_membership_from_store(",
                "fn with_air_spatial_membership_for_test(",
                "fn with_air_tracker_cell_for_test(",
                "fn with_air_slot_cell_for_test(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Rare links live only in the `Columns` column
/// (`sim/entity_store/rare_links.rs`). `Attachments` no longer carries
/// them, and no other production file defines a rare-links accessor:
/// readers and writers go through the store. `walks.rs`
/// `LiveSlot::rare_links` is a delegate to the column.
#[test]
fn rare_links_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                !production.contains("\n    rare_links:")
                    && !production.contains(".rare_links"),
                "{} still references Attachments.rare_links",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::rare_links` is a delegate.
        if file.rel.as_str() != "sim/entity_store/rare_links.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn rare_links(",
                "fn set_ares_super_weapon(",
                "fn attach_ares_super_target(",
                "fn retain_behind_anim(",
                "fn take_behind_anim(",
                "fn expire_behind_anim(",
                "fn hash_behind_anim(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Invulnerability lives only in the `Columns` column
/// (`sim/entity_store/invulnerability.rs`). `Attachments` no longer
/// carries it, and no other production file defines an invulnerability
/// accessor or writer: readers and writers go through the store.
/// `walks.rs` `LiveSlot::invulnerability` is a delegate to the column.
/// The `InvulnerabilityState` state methods and the curtain's pure
/// helpers keep their own signatures; the store module is their only
/// production caller for the column.
#[test]
fn invulnerability_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                !production.contains("\n    invulnerability:"),
                "{} still references Attachments.invulnerability",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::invulnerability` is a delegate.
        // `building_art_state.rs` `TintSample::invulnerability` is the
        // building relight sample's own field, not the column.
        if file.rel.as_str() != "sim/entity_store/invulnerability.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
            && file.rel.as_str() != "sim/building_art_state.rs"
        {
            for accessor in [
                "fn invulnerability(",
                "fn invulnerability_at(",
                "fn invulnerability_slot_at(",
                "fn set_invulnerability(",
                "fn invulnerability_mut_if(",
                "fn apply_invulnerability(",
                "fn techno_iron_curtain(",
                "fn ares_write_curtain_timer(",
                "fn ares_curtain_time_left(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Foot parasite state lives only in the `Columns` column
/// (`sim/entity_store/parasite.rs`). `Attachments` no longer carries it,
/// and no other production file defines a parasite accessor: readers
/// and writers go through the store. `walks.rs` `LiveSlot::parasite` is
/// a delegate to the column.
#[test]
fn parasite_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                !production.contains("\n    parasite:")
                    && !production.contains("FootParasite"),
                "{} still references Attachments.parasite",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::parasite` is a delegate.
        if file.rel.as_str() != "sim/entity_store/parasite.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn parasite(",
                "fn parasite_mut(",
                "fn parasite_if_stored_mut(",
                "fn parasite_class_mut(",
                "fn parasite_at(",
                "fn parasite_facts(",
                "fn parasite_facts_at(",
                "fn with_entity_and_parasite(",
                "fn hot_slot_with_parasite_mut(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Production start price lives only in the `Columns` column
/// (`sim/entity_store/production_start_price.rs`). `Seldom` no longer
/// carries it; its serialized position is a
/// `save_order::ProductionStartPriceSlot` placeholder, and no other
/// production file defines a production-start-price accessor or writer:
/// readers and writers go through the store. `walks.rs`
/// `LiveSlot::production_start_price` is a delegate to the column.
#[test]
fn production_start_price_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if file.rel.as_str() == "sim/game_entity_state.rs" {
            assert!(
                !production.contains("\n    production_start_price:"),
                "{} still carries a plain Seldom.production_start_price field",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::production_start_price` is a delegate, and
        // `save_order.rs` keeps only the wire slot for the column.
        if file.rel.as_str() != "sim/entity_store/production_start_price.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "sim/game_entity/save_order.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn production_start_price(",
                "fn production_start_price_at(",
                "fn is_match_free_clone(",
                "fn is_match_free_clone_at(",
                "fn set_production_start_price(",
                "fn record_match_free_clone(",
                "fn record_production_start_price(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Building-entry latches live only in the `Columns` column
/// (`sim/entity_store/building_entry.rs`). `Seldom` no longer carries
/// them: the `wire_building_entry` slot in `game_entity_state.rs`
/// keeps only the released file position, and `save_order.rs`'s
/// `BuildingEntrySlot` shuttles the value through the column store.
/// `walks.rs` `LiveSlot::building_entry` is a delegate to the column,
/// and `building_entry_state.rs` owns the pure state's own methods;
/// the store module is their only production caller for the column.
#[test]
fn building_entry_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if file.rel.as_str() == "sim/game_entity_state.rs" {
            assert!(
                !production.contains("\n    building_entry:")
                    && !production.contains(".building_entry"),
                "{} still references Seldom.building_entry",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::building_entry` is a delegate, and
        // `building_entry_state.rs` owns the pure state's accessors.
        if file.rel.as_str() != "sim/entity_store/building_entry.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "sim/building_entry_state.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn building_entry(",
                "fn building_entry_at(",
                "fn get_mut_with_building_entry(",
                "fn get_mut_with_mission_and_building_entry(",
                "fn set_seek_absorber(",
                "fn set_seek_occupiable(",
                "fn set_nearest_occupiable_seek(",
                "fn clear_occupy_seeks(",
                "fn clear_absorber_seek(",
                "fn set_building_entry_for_test(",
                "fn seeking_building_entry(",
                "seldom.building_entry",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Cloak state lives only in the `Columns` column
/// (`sim/entity_store/cloak.rs`). `GameEntity` and `Attachments` no
/// longer carry a cloak field, and no other production file defines a
/// cloak accessor or writer: readers and writers go through the store.
/// `sim/game_entity/wire.rs` keeps only the serialized wire field.
#[test]
fn cloak_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                !production.contains("\n    cloak:"),
                "{} still carries a cloak field",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        if file.rel.as_str() != "sim/entity_store/cloak.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn cloak(",
                "fn cloak_at(",
                "fn cloak_mut(",
                "fn install_cloak(",
                "fn install_cloak_record(",
                "fn install_cloak_state(",
                "fn update_cloak(",
                "fn remove_cloak(",
                "fn set_cloak_for_test(",
                "fn cloak_or_insert_for_test(",
                "fn take_cloak_for_test(",
                "fn cloak_mut_for_test(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Nominal-survivor identity lives only in the `Columns` column
/// (`sim/entity_store/nominal_survivor.rs`). `Seldom` no longer
/// carries it — only the `wire_nominal_survivor` slot, which preserves
/// the wire name, type and position — and no other production file
/// defines a nominal-survivor accessor: readers and writers go through
/// the store. `walks.rs` `LiveSlot::nominal_survivor` is a delegate to
/// the column, `crew_survival.rs` is the store writer's caller, and
/// `save_order.rs` / `wire.rs` carry only the wire slot.
#[test]
fn nominal_survivor_is_owned_only_by_the_entity_store_column() {
    for file in source_files(src_root()) {
        let Some(production) = file.production.as_deref() else {
            continue;
        };
        if matches!(
            file.rel.as_str(),
            "sim/game_entity_state.rs" | "sim/game_entity/attachments.rs"
        ) {
            assert!(
                !production.contains("\n    nominal_survivor:")
                    && !production.contains(".nominal_survivor")
                    && !production.contains("fn is_nominal_survivor(")
                    && !production.contains("fn mark_nominal_survivor("),
                "{} still references Seldom.nominal_survivor",
                file.rel
            );
        }
        // This guard's own test name contains the scanned substrings.
        // `walks.rs` `LiveSlot::nominal_survivor` is a delegate, and
        // `crew_survival.rs` calls the store writer; the wire slot in
        // `save_order.rs` / `wire.rs` is the only wire representation.
        if file.rel.as_str() != "sim/entity_store/nominal_survivor.rs"
            && file.rel.as_str() != "sim/entity_store/walks.rs"
            && file.rel.as_str() != "sim/crew_survival.rs"
            && file.rel.as_str() != "sim/game_entity/save_order.rs"
            && file.rel.as_str() != "sim/game_entity/wire.rs"
            && file.rel.as_str() != "architecture_guards/mod.rs"
        {
            for accessor in [
                "fn nominal_survivor(",
                "fn nominal_survivor_at(",
                "fn mark_nominal_survivor(",
                "fn set_nominal_survivor_for_test(",
            ] {
                assert!(
                    !production.contains(accessor),
                    "{} defines {accessor} outside the store column",
                    file.rel
                );
            }
        }
    }
}

/// Occurrences of `ident` as a whole identifier.
fn count_identifier(text: &str, ident: &str) -> usize {
    let bytes = text.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    text.match_indices(ident)
        .filter(|&(at, _)| {
            (at == 0 || !is_ident(bytes[at - 1]))
                && bytes.get(at + ident.len()).is_none_or(|&b| !is_ident(b))
        })
        .count()
}

fn scan_forbidden_edges(src_root: &Path) -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    for (layer, forbidden) in LAYER_RULES {
        let dir = src_root.join(layer);
        assert!(
            dir.is_dir(),
            "layer directory src/{layer} missing — update LAYER_RULES"
        );
        let prefix = format!("{layer}/");
        for file in source_files(src_root) {
            let Some(production) = &file.production else {
                continue;
            };
            if !file.rel.starts_with(&prefix) {
                continue;
            }
            for root in *forbidden {
                if contains_crate_ref(production, root) || group_contains_root(production, root) {
                    found.insert((file.rel.clone(), root.to_string()));
                }
            }
        }
    }
    found
}

/// One Rust file under `src/`, as the guards read it.
struct SourceFile {
    path: PathBuf,
    /// Path from `src/`, with `/` separators.
    rel: String,
    source: String,
    /// [`blank_comments_and_literals`] of `source`.
    blanked: String,
    /// [`strip_test_items`] of `source`; `None` for `tests.rs` and
    /// `*_tests.rs` files, which the production scans skip.
    production: Option<String>,
}

/// Every Rust file under `src_root`, in [`visit_rust_files`] order, read and
/// blanked once per test process: five guards scan the same 40 MB tree, and
/// blanking it is most of an unoptimized scan.
fn source_files(src_root: &Path) -> &'static [SourceFile] {
    static FILES: OnceLock<(PathBuf, Vec<SourceFile>)> = OnceLock::new();
    let (root, files) = FILES.get_or_init(|| {
        let mut paths = Vec::new();
        visit_rust_files(src_root, &mut |path| paths.push(path.to_path_buf()));
        let read = |path: PathBuf| {
            let source = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let is_test_file = name == "tests.rs" || name.ends_with("_tests.rs");
            let blanked = blank_comments_and_literals(&source);
            let production = (!is_test_file).then(|| strip_test_items(&source, &blanked));
            let rel = path
                .strip_prefix(src_root)
                .expect("scanned file under src")
                .to_string_lossy()
                .replace('\\', "/");
            SourceFile {
                path,
                rel,
                source,
                blanked,
                production,
            }
        };
        // Blank the files on several threads; the order stays the walk's.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let chunk = paths.len().div_ceil(threads).max(1);
        let mut chunks: Vec<Vec<PathBuf>> = Vec::new();
        let mut paths = paths.into_iter().peekable();
        while paths.peek().is_some() {
            chunks.push(paths.by_ref().take(chunk).collect());
        }
        let files = std::thread::scope(|scope| {
            let workers: Vec<_> = chunks
                .into_iter()
                .map(|chunk| scope.spawn(|| chunk.into_iter().map(read).collect::<Vec<_>>()))
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().expect("source scan worker"))
                .collect()
        });
        (src_root.to_path_buf(), files)
    });
    assert_eq!(root, src_root, "every guard scans the crate's src/");
    files
}

fn visit_rust_files(dir: &Path, visit: &mut dyn FnMut(&Path)) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()));
    let mut paths: Vec<_> = entries.map(|e| e.expect("dir entry").path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            visit_rust_files(&path, visit);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            visit(&path);
        }
    }
}

/// Replace comment and string/char-literal contents with spaces, preserving
/// newlines and all code structure, so later brace counting and `crate::`
/// searches cannot be confused by literals or prose (doc links included).
fn blank_comments_and_literals(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    out.push(b' ');
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let mut depth = 1u32;
                out.extend_from_slice(b"  ");
                i += 2;
                while i < bytes.len() && depth > 0 {
                    if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                        depth += 1;
                        out.extend_from_slice(b"  ");
                        i += 2;
                    } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                        depth -= 1;
                        out.extend_from_slice(b"  ");
                        i += 2;
                    } else {
                        out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                        i += 1;
                    }
                }
            }
            b'r' | b'b' if is_raw_string_start(bytes, i) => {
                // r"...", r#"..."#, br"..." etc.: no escapes, terminated by
                // a quote followed by the opening number of hashes.
                let mut j = i + 1;
                if bytes.get(j) == Some(&b'r') {
                    j += 1;
                }
                let mut hashes = 0usize;
                while bytes.get(j) == Some(&b'#') {
                    hashes += 1;
                    j += 1;
                }
                // j is at the opening quote.
                out.resize(out.len() + (j - i) + 1, b' ');
                i = j + 1;
                while i < bytes.len() {
                    if bytes[i] == b'"'
                        && bytes[i + 1..]
                            .iter()
                            .take(hashes)
                            .filter(|&&c| c == b'#')
                            .count()
                            == hashes
                    {
                        out.resize(out.len() + 1 + hashes, b' ');
                        i += 1 + hashes;
                        break;
                    }
                    out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                    i += 1;
                }
            }
            b'"' => {
                out.push(b' ');
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        // Keep a line continuation's newline so lines stay aligned.
                        out.push(b' ');
                        out.push(if bytes.get(i + 1) == Some(&b'\n') {
                            b'\n'
                        } else {
                            b' '
                        });
                        i += 2;
                    } else if bytes[i] == b'"' {
                        out.push(b' ');
                        i += 1;
                        break;
                    } else {
                        out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                        i += 1;
                    }
                }
            }
            b'\'' => {
                // Distinguish char literals from lifetimes: a char literal
                // closes with a quote after one (possibly escaped) character.
                if bytes.get(i + 1) == Some(&b'\\') {
                    out.push(b' ');
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'\'' {
                        out.push(b' ');
                        i += 1;
                    }
                    out.push(b' ');
                    i += 1;
                } else if bytes.get(i + 2) == Some(&b'\'') {
                    out.extend_from_slice(b"   ");
                    i += 3;
                } else {
                    // Lifetime — keep as-is.
                    out.push(b);
                    i += 1;
                }
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).expect("blanking preserves UTF-8 structure")
}

fn is_raw_string_start(bytes: &[u8], i: usize) -> bool {
    // Accept `r` / `br` prefixes; plain `b"…"` falls through to the ordinary
    // string arm on its quote.
    let mut j = i;
    if bytes[j] == b'b' {
        j += 1;
    }
    if bytes.get(j) != Some(&b'r') {
        return false;
    }
    j += 1;
    while bytes.get(j) == Some(&b'#') {
        j += 1;
    }
    bytes.get(j) == Some(&b'"')
}

#[test]
fn test_item_scan_keeps_production_after_gated_variants_and_match_arms() {
    // SoundReferenceSource's test-support variant and arm are both comma
    // terminated. Neither may hide the next production RuleSet impl.
    let source = r#"
enum Source<'a> {
    Live(&'a Ini),
    #[cfg(any(test, feature = "test-support"))]
    Fixture(&'a Ini),
}
fn after_variant() { registry_ids(); }
fn select(source: Source<'_>) {
    match source {
        Source::Live(ini) => production(ini),
        #[cfg(any(test, feature = "test-support"))]
        Source::Fixture(ini) => fixture_only(ini),
    }
}
fn after_arm() { registry_ids(); }
"#;
    let production = strip_test_items(source, &blank_comments_and_literals(source));
    assert_eq!(count_identifier(&production, "registry_ids"), 2);
    assert_eq!(count_identifier(&production, "fixture_only"), 0);
    assert!(production.contains("Source::Live"));
}

#[test]
fn test_item_scan_consumes_nested_comma_items_and_whole_function_headers() {
    let source = r#"
enum Source {
    #[cfg(test)]
    Fixture(
        (One, Two),
        Result<Three, Four>,
    ),
    Live,
}
#[cfg(test)]
fn fixture_only<T>(
    pair: (One, Two),
    callback: impl Fn([u8; 2], T),
)
where
    T: From<(Three, Four)>,
{
    fixture_body();
}
#[cfg(all(
    test,
    not(target_os = "unknown")
))]
fn wrapped() {
    fixture_body();
}
#[cfg(any(test, debug_assertions))]
fn debug_production() { registry_ids(); }
fn after_function() { registry_ids(); }
"#;
    let production = strip_test_items(source, &blank_comments_and_literals(source));
    assert_eq!(count_identifier(&production, "registry_ids"), 2);
    assert_eq!(count_identifier(&production, "Fixture"), 0);
    assert_eq!(count_identifier(&production, "fixture_body"), 0);
    assert!(production.contains("Live"));
}

/// `source` without its `#[cfg(test)]` items (attribute plus the following
/// item, braced or terminated by `;`/`,`, or a one-line item on the
/// attribute's own line), as blanked text: `text` is `source` with
/// comments and literals blanked. `cfg(all(test, …))`, also wrapped over
/// lines with `test` first, and `cfg(any(test, feature = "test-support"))`
/// count as test-only;
/// `cfg(any(test, debug_assertions))` does not. The feature gate is read from
/// the source line, since blanking erases its string.
fn strip_test_items(source: &str, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth: i64 = 0;
    let mut skip_above: Option<i64> = None;
    let mut awaiting_item = false;
    let mut item_delimiters = Vec::new();
    let mut awaiting_function = false;
    let ends_item = |line: &str| line.trim_end().ends_with([';', ',']);
    // Lines left of a `#[cfg(all(` attribute that rustfmt wrapped with
    // `test` on its next line; the item after it is test code.
    let mut wrapped_attribute_lines = 0usize;
    let mut lines = text.lines().zip(source.lines()).peekable();
    while let Some((line, source_line)) = lines.next() {
        if wrapped_attribute_lines > 0 {
            wrapped_attribute_lines -= 1;
            out.push('\n');
            continue;
        }
        let opens = line.bytes().filter(|&b| b == b'{').count() as i64;
        let closes = line.bytes().filter(|&b| b == b'}').count() as i64;
        let wrapped_test_attr = skip_above.is_none()
            && line.trim() == "#[cfg(all("
            && lines.peek().is_some_and(|(next, _)| {
                let next = next.trim_start();
                next.starts_with("test,") || next.starts_with("test)")
            });
        if wrapped_test_attr {
            // Skip the attribute through its closing `]`, then the item.
            wrapped_attribute_lines = lines
                .clone()
                .position(|(rest, _)| rest.trim_end().ends_with(']'))
                .map_or(0, |at| at + 1);
            awaiting_item = true;
            item_delimiters.clear();
            awaiting_function = false;
            out.push('\n');
            continue;
        }
        let is_test_attr = line.contains("cfg(test")
            || line.contains("cfg(all(test")
            || (line.trim_start().starts_with("#[")
                && source_line.contains(r#"cfg(any(test, feature = "test-support"))"#));
        let mut emit = true;

        if skip_above.is_some() {
            emit = false;
        } else if is_test_attr {
            emit = false;
            if opens > 0 {
                // Attribute and item share the line.
                skip_above = Some(depth);
            } else if !line.trim_end().ends_with(']') && ends_item(line) {
                // Attribute and a one-line item share the line.
            } else {
                awaiting_item = true;
                item_delimiters.clear();
                awaiting_function = false;
            }
        } else if awaiting_item {
            emit = false;
            let trimmed = line.trim_start();
            if trimmed.starts_with("#[") && opens == 0 {
                // Further attribute on the same item; keep waiting.
            } else if opens > 0 {
                skip_above = Some(depth);
                awaiting_item = false;
            } else if closes > 0 {
                // The enclosing block closes after a last field without its
                // comma; the brace is production.
                awaiting_item = false;
                emit = true;
            } else {
                // A declaration's `where` clause may contain top-level
                // commas after its parameter list. It still ends at its
                // body or semicolon. Ignore a visibility group's parens
                // when identifying the declaration, but not tuple variants
                // or function-pointer fields.
                let declaration = trimmed
                    .strip_prefix("pub(")
                    .and_then(|visibility| visibility.split_once(')').map(|(_, rest)| rest))
                    .unwrap_or(trimmed);
                let head = declaration.split(['(', ':', '=']).next().unwrap_or("");
                awaiting_function |= count_identifier(head, "fn") > 0;

                let mut previous = 0;
                for b in line.bytes() {
                    match b {
                        b'(' => item_delimiters.push(b')'),
                        b'[' => item_delimiters.push(b']'),
                        b'<' => item_delimiters.push(b'>'),
                        b')' | b']' | b'>'
                            if item_delimiters.last() == Some(&b)
                                && !(b == b'>' && matches!(previous, b'-' | b'=')) =>
                        {
                            item_delimiters.pop();
                        }
                        b';' if item_delimiters.is_empty() => {
                            awaiting_item = false;
                            break;
                        }
                        b',' if item_delimiters.is_empty() && !awaiting_function => {
                            // Enum variants, fields and expression match arms.
                            awaiting_item = false;
                            break;
                        }
                        _ => {}
                    }
                    previous = b;
                }
            }
        }

        depth += opens - closes;
        if let Some(above) = skip_above
            && depth <= above
        {
            skip_above = None;
        }
        if emit {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// Token-boundary search for `crate::<root>`. The `app` pseudo-root also
/// matches root `crate::app_*` modules.
fn contains_crate_ref(text: &str, root: &str) -> bool {
    let needle = format!("crate::{root}");
    let bytes = text.as_bytes();
    let mut start = 0;
    while let Some(pos) = text[start..].find(&needle) {
        let abs = start + pos;
        let end = abs + needle.len();
        let prev_ok = abs == 0 || {
            let p = bytes[abs - 1];
            !(p.is_ascii_alphanumeric() || p == b'_' || p == b':')
        };
        let next = bytes.get(end).copied();
        let boundary_ok = match root {
            // ':' = crate::app::X, '_' = root app_* modules, ';'/' '/','/')' =
            // bare module imports (`use crate::app;`, `use crate::app as x;`).
            "app" => matches!(next, Some(b':' | b'_' | b';' | b' ' | b',' | b')') | None),
            _ => !matches!(next, Some(c) if c.is_ascii_alphanumeric() || c == b'_'),
        };
        if prev_ok && boundary_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// Brace-grouped `use crate::{...}` paths (`use crate::{app_init::X, ui::Y}`)
/// hide the root from `contains_crate_ref`; walk each group's top-level
/// segments. Found in the wild at ui/main_menu.rs before F06 closed it.
fn group_contains_root(text: &str, root: &str) -> bool {
    let bytes = text.as_bytes();
    let mut start = 0;
    while let Some(pos) = text[start..].find("crate::{") {
        let open = start + pos + "crate::".len();
        let mut depth = 0usize;
        let mut i = open;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let close = i.min(bytes.len());
        let group = &text[(open + 1).min(close)..close];
        let mut nest = 0usize;
        let mut segment = String::new();
        for ch in group.chars() {
            match ch {
                '{' => {
                    nest += 1;
                    segment.push(ch);
                }
                '}' => {
                    nest = nest.saturating_sub(1);
                    segment.push(ch);
                }
                ',' if nest == 0 => {
                    if segment_is_root(segment.trim(), root) {
                        return true;
                    }
                    segment.clear();
                }
                _ => segment.push(ch),
            }
        }
        if segment_is_root(segment.trim(), root) {
            return true;
        }
        start = close.max(start + pos + 1);
    }
    false
}

fn segment_is_root(segment: &str, root: &str) -> bool {
    let Some(rest) = segment.strip_prefix(root) else {
        return false;
    };
    match root {
        "app" => {
            rest.is_empty()
                || rest.starts_with(':')
                || rest.starts_with('_')
                || rest.starts_with(' ')
        }
        _ => rest.is_empty() || rest.starts_with(':') || rest.starts_with(' '),
    }
}

/// A test-only field or struct-literal field ends at its comma, so the
/// production code after it stays scanned.
#[test]
fn test_gated_fields_strip_only_themselves() {
    let source = "struct Rules {\n    #[cfg(test)]\n    pub max: u8,\n    pub kept: u8,\n}\n\
                  fn read() -> Rules {\n    Rules {\n        #[cfg(test)]\n        max: f(\n            1,\n        ),\n        kept: registry_ids(),\n    }\n}\n\
                  #[cfg(test)] use crate::x;\nfn after() {}\n";
    let production = strip_test_items(source, &blank_comments_and_literals(source));
    assert!(!production.contains("max"), "{production}");
    for kept in ["pub kept", "fn read", "registry_ids", "fn after"] {
        assert!(production.contains(kept), "{kept} stripped:\n{production}");
    }
}

#[test]
fn brace_grouped_imports_cannot_evade_the_scan() {
    let evasive = "use crate::{app_init::MapMenuEntry, ui::client_theme};\n";
    assert!(group_contains_root(evasive, "app"));
    assert!(!contains_crate_ref(evasive, "app"));

    let clean = "use crate::{map::terrain, rules::ruleset};\n";
    assert!(!group_contains_root(clean, "app"));
    assert!(!group_contains_root(clean, "sim"));

    let nested = "use crate::{map::{terrain, overlay}, sim::rng};\n";
    assert!(group_contains_root(nested, "sim"));
    assert!(!group_contains_root(nested, "app"));

    let renamed = "use crate::{sim as s};\n";
    assert!(group_contains_root(renamed, "sim"));
}

#[test]
fn bare_and_aliased_app_imports_cannot_evade_the_scan() {
    assert!(contains_crate_ref("use crate::app;\n", "app"));
    assert!(contains_crate_ref("use crate::app as shell;\n", "app"));
    assert!(contains_crate_ref("use crate::app::AppState;\n", "app"));
    assert!(!contains_crate_ref("use crate::apple::pie;\n", "app"));
    assert!(group_contains_root(
        "use crate::{app as a, ui::x};\n",
        "app"
    ));
    assert!(!group_contains_root("use crate::{apple, ui::x};\n", "app"));
}

/// AppState holds exactly its named owners; unrelated flat state must not return.
#[test]
fn app_state_contains_only_named_owners() {
    let state_rs = src_root().join("app/state.rs");
    let source = fs::read_to_string(&state_rs).expect("read src/app/state.rs");
    let body_start = source
        .find("pub(crate) struct AppState {")
        .expect("AppState struct in src/app/state.rs");
    let body = &source[body_start..];
    let body_end = body.find("\n}").expect("AppState struct end");
    let body = &body[..body_end];

    let mut fields: Vec<&str> = Vec::new();
    for line in body.lines() {
        let line = line.trim();
        if line.starts_with("//") {
            continue;
        }
        // Any visibility (or none) counts — a private or `pub` flat field must
        // not evade the owner inventory.
        let stripped = line
            .strip_prefix("pub(crate) ")
            .or_else(|| line.strip_prefix("pub(super) "))
            .or_else(|| line.strip_prefix("pub "))
            .unwrap_or(line);
        if let Some((name, rest)) = stripped.split_once(':') {
            if rest.starts_with(':') {
                continue; // `::` — a path inside a wrapped type, not a field
            }
            let name = name.trim();
            if !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            {
                fields.push(name);
            }
        }
    }
    let expected = [
        "platform",
        "config",
        "renderer",
        "diag",
        "frontend",
        "match_state",
        "process_assets",
        "strings",
        "shell_rules",
        "audio",
        "persistence",
        "settings",
        "saved_games",
        "external_launch",
        "loading",
        "random",
        "startup",
        "startup_popup",
        "exit",
        "device_loss",
        "maps",
        "movie_player",
        "movies",
        "dialogs",
        "shell_layout",
        "shell_art",
    ];
    assert_eq!(
        fields, expected,
        "AppState must contain exactly the owners listed here, in this order. A \
         new per-match fact belongs in MatchState (or one of its owners); a new \
         process fact belongs in the platform/config/renderer/diagnostics/frontend/\
         process-assets/strings/shell-rules/audio/persistence/settings/external-launch/\
         loading/random/startup/startup-popup/exit/device-loss/maps/movie-player/movies/dialogs/shell-layout/\
         shell-art owner it is scoped to."
    );
}

/// The app inventory lives under `src/app/`;
/// `src/lib.rs` declares no root `app_*` module.
#[test]
fn no_root_app_modules_remain() {
    let lib_rs = src_root().join("lib.rs");
    let source = fs::read_to_string(&lib_rs).expect("read src/lib.rs");
    let offenders: Vec<&str> = source
        .lines()
        .map(str::trim_start)
        .filter(|line| {
            line.strip_prefix("pub mod app_")
                .or_else(|| line.strip_prefix("pub(crate) mod app_"))
                .or_else(|| line.strip_prefix("mod app_"))
                .is_some()
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "root app_* module(s) declared in src/lib.rs: {offenders:?}\n\
         The app layer inventory lives under src/app/ (F12); add new app \
         modules there."
    );
}

/// The entire `sim/` tree names no presentation,
/// audio, net, or app root anywhere — production AND test code. Unlike the
/// layer scan above (which strips test items), this ratchet holds the whole
/// tree at zero so a new sim-side test cannot quietly reintroduce the edge.
#[test]
fn sim_names_no_upper_layer_root_even_in_tests() {
    let src_root = src_root();
    let mut offenders: Vec<String> = Vec::new();
    for file in source_files(&src_root) {
        if !file.rel.starts_with("sim/") {
            continue;
        }
        for root in ["render", "net", "ui", "audio", "app"] {
            if contains_crate_ref(&file.blanked, root) || group_contains_root(&file.blanked, root) {
                offenders.push(format!("{} -> {root}", file.path.display()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "sim/ references upper-layer root(s): {offenders:?}\n\
         Sim tests that need render/net live in those layers' boundary test \
         modules (e.g. render::locomotor_visual tests), never inside sim/."
    );
}

/// More owners than this, reached through the functions a world function hands
/// the world to, is the re-entrant core's reach: one function taking them all
/// as parameters would not be clearer than the world.
const MAX_PASS_OWNERS: usize = 24;

/// Reference counts for object-pass functions and hosts that take
/// the world because they hand it to a callback, or because what they hand it
/// to reaches a callback, a pin or more than [`MAX_PASS_OWNERS`] owners. None
/// of these is a finished reason. Each hub untangled (a unit's update says as
/// data what it wants done to what it does not own, and that owner applies it
/// afterwards), callback given its owners or pin narrowed reduces this count.
/// Review growth separately from the per-function ownership checks.
const KNOT_COUNT: usize = 487;
/// Reference count for the less frequent operations in COLD_WORLD_ORCHESTRATORS.
const COLD_KNOT_COUNT: usize = 141;

/// A function in the production sim sources that takes the world: `&self` or
/// `&mut self` of `Simulation`, a `Simulation` parameter, or a method of a
/// host struct holding a world borrow.
struct WorldFn {
    /// `rel:name`, or `rel:Type::name` in an impl block: the key the pins use.
    key: String,
    name: String,
    /// Where its `fn` starts in the file's [`SourceFile::production`].
    at: usize,
    /// A method of `Simulation` (its own `impl` or a trait impl for it).
    sim_method: bool,
    /// A method of a struct that holds the world (`HostName`).
    host: Option<String>,
    /// `rel:HostName` of that struct, the key its pin uses.
    host_key: Option<String>,
    /// The type of the `impl` block it is in, which `Self` names.
    impl_type: Option<String>,
    shape: WorldShape,
    uses: Vec<WorldUse>,
    /// `&self`, `&mut self` or `self` first.
    receiver: bool,
    /// Every call in the body (`x.name(`, `Type::name(`, `name(`).
    /// Reach follows the free and associated ones by name; a method call
    /// reaches a world function only by passing the world.
    called: Vec<Call>,
    /// Every capitalised name in the body (hosts it builds).
    named_types: Vec<String>,
}

#[derive(PartialEq)]
enum WorldShape {
    /// One field borrow, copy or call on the world: the root's handout of one owner.
    Accessor,
    /// One call of the same-named owner function, with the world's fields
    /// and then its own parameters: kept for callers that hold the world.
    Delegate,
    Body,
}

#[derive(Clone, Debug, PartialEq)]
enum WorldUse {
    /// `w.owner` (or `w.substrate.owner`) read or written.
    Field(String),
    /// `w.method(..)`.
    Method(String),
    /// The world whole as an argument of `callee(..)` or `x.callee(..)`.
    Pass(Call),
    /// The world whole as an argument of the function's own callback, or of
    /// a closure its body defines.
    Callback,
    /// The world whole in a struct literal or tuple struct `Name { w }`.
    Store(String),
    /// The world whole anywhere else (a return, an `Option`, a capture).
    Other,
}

const SIMULATION_TYPE: &str = "Simulation";

/// How a call names its function.
#[derive(Clone, Debug, PartialEq)]
enum CallKind {
    /// `x.name(..)`: a method.
    Method,
    /// `Type::name(..)` (`Self` included): an associated function.
    Assoc(String),
    /// `name(..)` or `module::name(..)`: a free function.
    Free,
}

#[derive(Clone, Debug, PartialEq)]
struct Call {
    name: String,
    kind: CallKind,
}

/// The call whose argument list opens at `open` in `code`.
fn call_at(code: &str, open: usize) -> Option<Call> {
    let name = ident_before(code, open)?;
    let mut head = code[..open].trim_end();
    if head.ends_with('>') {
        head = head[..head.rfind("::<")?].trim_end();
    }
    let qualifier = head[..head.len() - name.len()].trim_end();
    let kind = if qualifier.ends_with('.') {
        CallKind::Method
    } else if let Some(path) = qualifier.strip_suffix("::") {
        match ident_before(path, path.len()) {
            Some(ty) if ty.as_bytes()[0].is_ascii_uppercase() => CallKind::Assoc(ty.to_string()),
            _ => CallKind::Free,
        }
    } else {
        CallKind::Free
    };
    Some(Call {
        name: name.to_string(),
        kind,
    })
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The identifier ending at `end` (exclusive) in `code`, skipping whitespace
/// and a turbofish before it.
fn ident_before(code: &str, end: usize) -> Option<&str> {
    let mut head = code[..end].trim_end();
    if head.ends_with('>') {
        let open = head.rfind("::<")?;
        head = head[..open].trim_end();
    }
    let bytes = head.as_bytes();
    let start = bytes
        .iter()
        .rposition(|&b| !is_ident_byte(b))
        .map_or(0, |at| at + 1);
    let name = &head[start..];
    (!name.is_empty() && !name.as_bytes()[0].is_ascii_digit()).then_some(name)
}

/// Every `impl` block in blanked `code`: its self type's last path segment
/// and the range of its body.
fn impl_blocks(code: &str) -> Vec<(String, usize, usize)> {
    impl_block_paths(code)
        .into_iter()
        .map(|(path, _, open, close)| {
            let name = path.rsplit("::").next().unwrap_or("").trim();
            (name.to_string(), open, close)
        })
        .collect()
}

/// Every `impl` block in blanked `code`: its self type's path without
/// generic arguments, whether it implements a trait, and the range of its
/// body.
fn impl_block_paths(code: &str) -> Vec<(&str, bool, usize, usize)> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    for (at, _) in code.match_indices("impl") {
        let end = at + 4;
        if (at > 0 && is_ident_byte(bytes[at - 1]))
            || !bytes
                .get(end)
                .is_some_and(|&b| b.is_ascii_whitespace() || b == b'<')
        {
            continue;
        }
        let mut depth = 0i32;
        let mut prev = 0u8;
        let mut open = None;
        for (offset, b) in code[end..].bytes().enumerate() {
            match b {
                b'(' | b'[' | b'<' => depth += 1,
                b'>' if prev == b'-' => {}
                b')' | b']' | b'>' => {
                    depth -= 1;
                    if depth < 0 {
                        break;
                    }
                }
                b'{' | b';' if depth == 0 => {
                    open = (b == b'{').then_some(end + offset);
                    break;
                }
                _ => {}
            }
            prev = b;
        }
        let Some(open) = open else { continue };
        let Some(close) = closing(code, open, b'{', b'}') else {
            continue;
        };
        let mut header = code[end..open].trim();
        if header.starts_with('<') {
            if let Some(close) = closing(header, 0, b'<', b'>') {
                header = header[close + 1..].trim();
            }
        }
        let of_trait = header.contains(" for ");
        if let Some((_, ty)) = header.split_once(" for ") {
            header = ty.trim();
        }
        if let Some(at) = header.find(" where") {
            header = header[..at].trim();
        }
        let base = header.split('<').next().unwrap_or("").trim();
        out.push((base, of_trait, open, close));
    }
    out
}

/// Whether type text `ty` is a borrow of the world; `Self` is the world in
/// `Simulation`'s own impl blocks (`self_is_world`).
fn is_world_type(ty: &str, self_is_world: bool) -> bool {
    let ty: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some(ty) = ty.strip_prefix('&') else {
        return false;
    };
    let ty = ty.trim_start();
    let ty = match ty.strip_prefix('\'') {
        Some(rest) => rest.split_once(' ').map_or("", |(_, ty)| ty).trim_start(),
        None => ty,
    };
    let ty = ty.strip_prefix("mut ").unwrap_or(ty).trim();
    ty.rsplit("::").next() == Some(SIMULATION_TYPE) || (self_is_world && ty == "Self")
}

/// The names of the parameters in `params` that borrow the world, and of
/// those that are callbacks (`impl Fn..`, `&mut dyn FnMut..`, a generic).
fn param_names(params: &str, self_is_world: bool) -> (Vec<String>, Vec<String>) {
    let (mut world, mut other) = (Vec::new(), Vec::new());
    for part in split_top_level(params) {
        let Some((name, ty)) = part.split_once(':') else {
            continue;
        };
        let name = name.trim().trim_start_matches("mut ").trim().to_string();
        if is_world_type(ty, self_is_world) {
            world.push(name);
        } else {
            other.push(name);
        }
    }
    (world, other)
}

/// The world bindings a body adds: closure parameters typed as the world
/// (`|sim: &mut Simulation|`) and `let` re-borrows of a binding
/// (`let w = &mut *sim;`), with the names of the closures it defines.
fn body_bindings(
    body: &str,
    self_is_world: bool,
    bindings: &mut Vec<String>,
    closures: &mut Vec<String>,
) {
    for (at, _) in body.match_indices('|') {
        let Some(close) = body[at + 1..].find('|').map(|k| at + 1 + k) else {
            continue;
        };
        let inner = &body[at + 1..close];
        let names_world =
            inner.contains(SIMULATION_TYPE) || (self_is_world && inner.contains("Self"));
        if names_world && !inner.contains(['{', ';']) {
            for part in split_top_level(inner) {
                if let Some((name, ty)) = part.split_once(':') {
                    let name = name.trim().trim_start_matches("mut ").trim();
                    if is_world_type(ty, self_is_world) && !bindings.iter().any(|b| b == name) {
                        bindings.push(name.to_string());
                    }
                }
            }
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for (at, _) in body.match_indices("let ") {
            if at > 0 && is_ident_byte(body.as_bytes()[at - 1]) {
                continue;
            }
            let rest = body[at + 4..].trim_start();
            let rest = rest.strip_prefix("mut ").unwrap_or(rest).trim_start();
            let len = rest.bytes().take_while(|&b| is_ident_byte(b)).count();
            if len == 0 {
                continue;
            }
            let name = &rest[..len];
            let after = rest[len..].trim_start();
            let Some(value) = after.strip_prefix('=') else {
                continue;
            };
            let value = value.trim_start();
            if value.starts_with('|') || value.starts_with("move |") || value.starts_with("move|") {
                if !closures.iter().any(|c| c == name) {
                    closures.push(name.to_string());
                }
                continue;
            }
            let Some(end) = value.find(';') else { continue };
            let value = value[..end].trim();
            let value = value
                .trim_start_matches('&')
                .trim_start()
                .trim_start_matches("mut ")
                .trim_start()
                .trim_start_matches('*')
                .trim();
            if bindings.iter().any(|b| b == value) && !bindings.iter().any(|b| b == name) {
                bindings.push(name.to_string());
                changed = true;
            }
        }
    }
}

/// How `body` uses each world binding.
fn world_uses(body: &str, bindings: &[String], callbacks: &[String]) -> Vec<WorldUse> {
    let bytes = body.as_bytes();
    let mut uses = Vec::new();
    for binding in bindings {
        for (at, _) in body.match_indices(binding.as_str()) {
            let end = at + binding.len();
            if (at > 0 && (is_ident_byte(bytes[at - 1]) || bytes[at - 1] == b'.'))
                || bytes.get(end).is_some_and(|&b| is_ident_byte(b))
                || body[..at].ends_with("::")
                || body[end..].trim_start().starts_with("::")
            {
                continue;
            }
            // `use crate::sim::radio::{self, ..}` names a module, not the world.
            let line = body[..at].rsplit('\n').next().unwrap_or("");
            if line.trim_start().starts_with("use ") {
                continue;
            }
            let rest = body[end..].trim_start();
            if let Some(after) = rest.strip_prefix('.') {
                let after = after.trim_start();
                let len = after.bytes().take_while(|&b| is_ident_byte(b)).count();
                if len == 0 {
                    continue; // `..` range
                }
                let name = &after[..len];
                let tail = after[len..].trim_start();
                if tail.starts_with('(') || tail.starts_with("::<") {
                    uses.push(WorldUse::Method(name.to_string()));
                } else if name == "substrate" {
                    // The object root's slots are owners of their own.
                    let inner = tail.strip_prefix('.').map(str::trim_start).unwrap_or("");
                    let len = inner.bytes().take_while(|&b| is_ident_byte(b)).count();
                    let leaf = &inner[..len];
                    let call = inner[len..].trim_start().starts_with('(');
                    uses.push(WorldUse::Field(
                        if len == 0 || call { "substrate" } else { leaf }.to_string(),
                    ));
                } else {
                    uses.push(WorldUse::Field(name.to_string()));
                }
                continue;
            }
            // A struct field named like the binding (`Host { sim: other }`),
            // or the binding's own `let`/closure parameter.
            if (rest.starts_with(':') && !rest.starts_with("::"))
                || body[..at].trim_end().ends_with("let")
                || body[..at].trim_end().ends_with("let mut")
                || rest.starts_with('=') && !rest.starts_with("==")
            {
                continue;
            }
            // `let w = &mut *sim;`: the re-borrow is a binding of its own.
            let head = body[..at].trim_end().trim_end_matches('*').trim_end();
            let head = head
                .trim_end_matches("mut")
                .trim_end()
                .trim_end_matches('&')
                .trim_end();
            if head.ends_with('=')
                && !head.ends_with("==")
                && body[end..].trim_start().starts_with(';')
            {
                continue;
            }
            uses.push(match whole_world_use(body, at) {
                WorldUse::Pass(call)
                    if call.kind == CallKind::Free && callbacks.iter().any(|c| *c == call.name) =>
                {
                    WorldUse::Callback
                }
                WorldUse::Pass(call) if call.name.as_bytes()[0].is_ascii_uppercase() => {
                    WorldUse::Store(call.name)
                }
                other => other,
            });
        }
    }
    uses
}

/// Where a whole-world use at `at` goes: the call whose argument it is, the
/// struct literal it fills, or elsewhere.
fn whole_world_use(body: &str, at: usize) -> WorldUse {
    let bytes = body.as_bytes();
    let mut depth = 0i32;
    let mut i = at;
    while i > 0 {
        i -= 1;
        match bytes[i] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth > 0 => depth -= 1,
            b'(' => {
                return call_at(body, i).map_or(WorldUse::Other, WorldUse::Pass);
            }
            b'{' => {
                return match ident_before(body, i) {
                    Some(name) if name.as_bytes()[0].is_ascii_uppercase() => {
                        WorldUse::Store(name.to_string())
                    }
                    _ => WorldUse::Other,
                };
            }
            b'[' => return WorldUse::Other,
            b';' if depth == 0 => return WorldUse::Other,
            _ => {}
        }
    }
    WorldUse::Other
}

/// Every name followed by `(` in blanked `body`.
fn called_names(body: &str) -> Vec<Call> {
    let mut out = Vec::new();
    for (at, _) in body.match_indices('(') {
        if body[..at].ends_with(char::is_whitespace) {
            continue;
        }
        if let Some(call) = call_at(body, at) {
            if !out.contains(&call) {
                out.push(call);
            }
        }
    }
    out
}

/// Every capitalised identifier in blanked `body`.
fn named_types(body: &str) -> Vec<String> {
    let mut out: Vec<String> = body
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| word.starts_with(|c: char| c.is_ascii_uppercase()))
        .map(str::to_string)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Whether `body` is one borrow or copy of a world field (`&self.x`,
/// `&mut self.substrate.y`, `*self.z`, `self.w.as_ref()`) or one call on a
/// field with the function's own parameters (`self.x.level(id)`): the
/// conversion's accessors, inlined where a caller takes owners.
fn is_accessor_body(body: &str, binding: &str, params: &[String]) -> bool {
    let body = body.trim().trim_end_matches(';').trim();
    let body = body
        .trim_start_matches('&')
        .trim_start()
        .trim_start_matches("mut ")
        .trim_start()
        .trim_start_matches('*');
    let Some(path) = body
        .strip_prefix(binding)
        .and_then(|rest| rest.strip_prefix('.'))
    else {
        return false;
    };
    // One call on the field with the function's own parameters, in order.
    if let Some(open) = path.find('(') {
        let field = &path[..open];
        let args: Vec<&str> = path[open + 1..path.len() - 1]
            .split(',')
            .map(str::trim)
            .filter(|arg| !arg.is_empty())
            .collect();
        return closing(path, open, b'(', b')') == Some(path.len() - 1)
            && field.contains('.')
            && field.bytes().all(|b| is_ident_byte(b) || b == b'.')
            && args.len() == params.len()
            && args.iter().zip(params).all(|(arg, param)| arg == param);
    }
    params.is_empty() && !path.is_empty() && path.bytes().all(|b| is_ident_byte(b) || b == b'.')
}

/// Whether `body` is one call of a function named `name` whose world
/// arguments are field borrows.
fn is_delegate_body(body: &str, name: &str, uses: &[WorldUse]) -> bool {
    let body = body.trim().trim_end_matches(';').trim();
    let Some(open) = body.find('(') else {
        return false;
    };
    closing(body, open, b'(', b')') == Some(body.len() - 1)
        && ident_before(body, open) == Some(name)
        && body[..open]
            .bytes()
            .all(|b| is_ident_byte(b) || b == b':' || b.is_ascii_whitespace())
        && uses.iter().all(|use_| match use_ {
            WorldUse::Field(_) => true,
            // A value field read through its accessor (`self.playfield_bounds()`).
            WorldUse::Method(method) => body.contains(&format!("self.{method}()")),
            _ => false,
        })
}

/// Every world-taking function in the production sim sources, with the
/// structs that hold a world borrow.
fn world_fns(files: &[SourceFile]) -> Vec<WorldFn> {
    let gated = test_gated_files(files);
    let sim_files = || {
        files
            .iter()
            .filter(|file| file.rel.starts_with("sim/") && !gated.contains(&file.rel))
            .filter_map(|file| Some((file, file.production.as_deref()?)))
    };
    // Host structs: a field that borrows the world, and the struct's file.
    let mut hosts: BTreeMap<String, (String, &str)> = BTreeMap::new();
    for (file, code) in sim_files() {
        for (name, fields) in struct_definitions(code) {
            if let Some(field) = fields.iter().find(|field| is_world_type(&field.ty, false)) {
                hosts.insert(name, (field.name.clone(), file.rel.as_str()));
            }
        }
    }
    let mut out = Vec::new();
    for (file, code) in sim_files() {
        let impls = impl_blocks(code);
        for (at, _) in code.match_indices("fn") {
            let Some(item) = fn_at(code, at) else {
                continue;
            };
            let Some(body) = item.body else { continue };
            let block = impls
                .iter()
                .filter(|&&(_, open, close)| open < at && at < close)
                .max_by_key(|&&(_, open, _)| open);
            let first = item.params.split(',').next().unwrap_or("").trim();
            let receiver = first.starts_with('&') && first.ends_with("self")
                || first == "self"
                || first == "mut self";
            let in_sim = block.is_some_and(|(ty, _, _)| ty == SIMULATION_TYPE);
            let (mut bindings, own_params) = param_names(item.params, in_sim);
            let host = block
                .and_then(|(ty, _, _)| hosts.get(ty).map(|(field, rel)| (ty.clone(), field, *rel)))
                .filter(|_| receiver);
            if in_sim && receiver {
                bindings.insert(0, "self".to_string());
            }
            if let Some((_, field, _)) = &host {
                bindings.push(format!("self.{field}"));
            }
            if bindings.is_empty() {
                continue;
            }
            let mut closures = Vec::new();
            body_bindings(body, in_sim, &mut bindings, &mut closures);
            let callbacks: Vec<String> = own_params.iter().cloned().chain(closures).collect();
            let uses = world_uses(body, &bindings, &callbacks);
            let shape = if in_sim && receiver && is_accessor_body(body, "self", &own_params) {
                WorldShape::Accessor
            } else if in_sim && receiver && is_delegate_body(body, item.name, &uses) {
                WorldShape::Delegate
            } else {
                WorldShape::Body
            };
            out.push(WorldFn {
                key: match block {
                    Some((ty, _, _)) => format!("{}:{ty}::{}", file.rel, item.name),
                    None => format!("{}:{}", file.rel, item.name),
                },
                name: item.name.to_string(),
                at,
                sim_method: in_sim && receiver,
                host_key: host.as_ref().map(|(ty, _, rel)| format!("{rel}:{ty}")),
                host: host.map(|(ty, _, _)| ty),
                impl_type: block.map(|(ty, _, _)| ty.clone()),
                shape,
                uses,
                receiver,
                called: called_names(body),
                named_types: named_types(body),
            });
        }
    }
    // A delegate's method arguments are value accessors
    // (`self.playfield_bounds()`); any other method call makes it a body.
    let accessors: BTreeSet<String> = out
        .iter()
        .filter(|f| f.shape == WorldShape::Accessor)
        .map(|f| f.name.clone())
        .collect();
    for f in &mut out {
        if f.shape == WorldShape::Delegate
            && f.uses
                .iter()
                .any(|use_| matches!(use_, WorldUse::Method(method) if !accessors.contains(method)))
        {
            f.shape = WorldShape::Body;
        }
    }
    out
}

struct FnSpan<'a> {
    name: &'a str,
    params: &'a str,
    body: Option<&'a str>,
}

/// The `fn` item whose keyword starts at `at` in blanked `code`.
fn fn_at(code: &str, at: usize) -> Option<FnSpan<'_>> {
    let bytes = code.as_bytes();
    let end = at + 2;
    if (at > 0 && is_ident_byte(bytes[at - 1])) || !bytes.get(end)?.is_ascii_whitespace() {
        return None;
    }
    let name_start = end + code[end..].len() - code[end..].trim_start().len();
    let name_len = code[name_start..]
        .bytes()
        .take_while(|&b| is_ident_byte(b))
        .count();
    if name_len == 0 {
        return None;
    }
    let name = &code[name_start..name_start + name_len];
    let mut k = name_start + name_len;
    k += code[k..].len() - code[k..].trim_start().len();
    if code[k..].starts_with('<') {
        k = closing(code, k, b'<', b'>')? + 1;
        k += code[k..].len() - code[k..].trim_start().len();
    }
    if !code[k..].starts_with('(') {
        return None;
    }
    let params_end = closing(code, k, b'(', b')')?;
    let mut depth = 0i32;
    let mut prev = 0u8;
    let mut open = None;
    for (offset, b) in code[params_end + 1..].bytes().enumerate() {
        match b {
            b'(' | b'[' | b'<' => depth += 1,
            b'>' if prev == b'-' => {}
            b')' | b']' | b'>' => depth -= 1,
            b'{' | b';' if depth == 0 => {
                open = Some((params_end + 1 + offset, b == b'{'));
                break;
            }
            _ => {}
        }
        prev = b;
    }
    let (open, has_body) = open?;
    let body = if has_body {
        let close = closing(code, open, b'{', b'}')?;
        Some(&code[open + 1..close])
    } else {
        None
    };
    Some(FnSpan {
        name,
        params: &code[k + 1..params_end],
        body,
    })
}

/// A set of world owners, by their index in the scan's owner list.
#[derive(Clone, Copy, Default)]
struct OwnerSet([u64; 4]);

impl OwnerSet {
    const CAPACITY: usize = 256;

    fn insert(&mut self, index: usize) {
        self.0[index / 64] |= 1u64 << (index % 64);
    }

    fn union(&mut self, other: OwnerSet) -> bool {
        let mut changed = false;
        for (word, more) in self.0.iter_mut().zip(other.0) {
            changed |= *word | more != *word;
            *word |= more;
        }
        changed
    }

    fn len(self) -> usize {
        self.0.iter().map(|word| word.count_ones() as usize).sum()
    }

    fn names(self, owners: &[String]) -> Vec<&str> {
        (0..owners.len())
            .filter(|&index| self.0[index / 64] & (1u64 << (index % 64)) != 0)
            .map(|index| owners[index].as_str())
            .collect()
    }
}

/// Object-pass functions take the owners they use.
///
/// A function the live object pass reaches (by name, from
/// `advance_live_object_pass`) that takes the world, as `&self`/`&mut self`
/// of `Simulation`, a `Simulation` parameter or a host struct's world field,
/// is pinned in `WHOLE` with why it needs the world whole (it hands it to code
/// this scan cannot follow), or is counted in [`KNOT_COUNT`]: it hands the
/// world to a callback, or what it hands the world to reaches a callback, a
/// pin or more than [`MAX_PASS_OWNERS`] of the world's owners between them
/// (the re-entrant core: radio, pointer expiry, tag events, damage, limbo).
/// Accessors (one field borrow) and delegates (one call of the same-named
/// owner function) are the root's handouts. Any other function takes the
/// owners it uses (AGENTS.md: "A function takes the owners it uses, not the
/// whole `Simulation`").
#[test]
fn object_pass_functions_take_the_owners_they_use() {
    // Functions that hand the world whole to code the scan cannot follow,
    // each with why that code needs the world.
    const MODULE_HOST: &str = "the attached `vera20k-sim-ext` driver runs the module's handler, \
                               whose `vera:sim` host imports may read and write any owner of the \
                               world (docs/en/wasm-modules)";
    const TEAM_SCRIPTS: &str = "the attached team scripts bring a trigger's reinforcement team: \
                                they build its members, place or chronoshift them and start \
                                its script, across the world's owners";
    const KRATOS_AE: &str = "Kratos AttachEffectTypes runtime hooks span the sparse AE state, \
                             object/anim owners and deferred follow-ups; these entry points \
                             are the feature's whole-world boundaries and stay explicit until \
                             sliced into owner operations";
    const WHOLE: &[(&str, &str)] = &[
        (
            "sim/ext_state/mod.rs:Simulation::apply_module_offer",
            MODULE_HOST,
        ),
        (
            "sim/anim_class/kratos_damage.rs:Simulation::play_kratos_warhead_anim_at",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::apply_kratos_ae_hit",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::apply_kratos_animation_action",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::apply_kratos_attack_beacon_action",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::apply_kratos_black_hole_action",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::apply_kratos_broadcast_action",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_ae_attach_types",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_ae_feedback",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_apply_gift_health",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_apply_gift_inheritance",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_attach_gift_effects",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_attach_stand_effects",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_can_attack",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_gift_requests",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_gift_types",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_on_rocket_explosion",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_override_weapon",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_remove_stand_entity",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_simulate_burst_entry_valid",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::kratos_stand_drop_placement",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::play_kratos_damage_reaction_anims",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:Simulation::queue_kratos_c4_damage",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:kratos_stand_targets",
            KRATOS_AE,
        ),
        (
            "sim/kratos_attach_effect.rs:trigger_warhead_attach",
            KRATOS_AE,
        ),
        (
            "sim/world/display_registry.rs:Simulation::sync_kratos_stand_display_layer",
            KRATOS_AE,
        ),
        (
            "sim/scenario_bootstrap/launch_houses.rs:finish_launch",
            "cold scenario launch orchestration; the world-function scan reaches it through \
             the shared free `finish_launch` name used by IronCurtain",
        ),
        (
            "sim/scenario_bootstrap/launch_houses.rs:apply_launch_shroud_option",
            "cold scenario launch shroud setup called by `finish_launch`",
        ),
        ("sim/ext_state/mod.rs:Simulation::decide", MODULE_HOST),
        (
            "sim/ext_state/mod.rs:Simulation::raise_module_event",
            MODULE_HOST,
        ),
        (
            "sim/world/team_entries.rs:Simulation::dropship_transport",
            TEAM_SCRIPTS,
        ),
        (
            "sim/world/team_entries.rs:Simulation::team_reinforcements",
            TEAM_SCRIPTS,
        ),
    ];
    const KNOT_PINS: &[(&str, &str)] = &[];
    // Cold, low-frequency world orchestrators intentionally kept as clean
    // exclusive `&mut Simulation` systems instead of being sliced into
    // multi-dozen-parameter `begin`/`finish` halves or duplicated across
    // callers. Any object-pass knot entry under one of these prefixes is
    // accounted for here rather than in the hot re-entrant `KNOT_COUNT`.
    const COLD_WORLD_ORCHESTRATORS: &[(&str, &str)] = &[
        (
            "sim/superweapon/",
            "superweapon firing, chronosphere, iron curtain, paradrop, and storm orchestration",
        ),
        (
            "sim/crates/",
            "rare crate pickup and regeneration world orchestration",
        ),
        (
            "sim/world/bridge_",
            "bridge collapse, damage, and tile/zone publication orchestration",
        ),
        (
            "sim/world/world_spawn",
            "entity spawning and wall autofill orchestration",
        ),
        (
            "sim/scenario_bootstrap/",
            "scenario bootstrap house launch and shroud setup orchestration",
        ),
        (
            "sim/world/lifecycle",
            "entity reveal, limbo, uninit, detach, and pending-delete flushes",
        ),
        (
            "sim/world/follow_ups.rs",
            "deferred world follow-up flushes (anim, discovery, and call follow-ups)",
        ),
        (
            "sim/world/damage_consequences.rs",
            "deferred damage/destruction consequence commit flush",
        ),
        (
            "sim/production/",
            "building/wall placement, autofill, repair, sell, and factory orchestration",
        ),
        (
            "sim/world/trigger_",
            "scenario trigger world actions (camera, chrono, explosion, strikes)",
        ),
        (
            "sim/trigger_runtime",
            "trigger event evaluation and action dispatch orchestration",
        ),
        (
            "sim/world/building_scatter.rs",
            "building placement/destruction scatter orchestration",
        ),
        (
            "sim/world/house_defeat.rs",
            "house defeat and surrender orchestration",
        ),
        (
            "sim/mcv_deploy.rs",
            "MCV deploy/undeploy world conversion orchestration",
        ),
        (
            "sim/deploy.rs",
            "unit deploy/undeploy world conversion orchestration",
        ),
        (
            "sim/unit_simple_deploy.rs",
            "simple-deploy unit conversion orchestration",
        ),
    ];
    let src_root = src_root();
    let files = source_files(&src_root);
    let fns = world_fns(files);
    // A call names the functions its form can reach: free, method or associated.
    let mut free: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut receivers: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut associated: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut methods: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut host_methods: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, f) in fns.iter().enumerate() {
        match &f.impl_type {
            None => free.entry(&f.name).or_default().push(index),
            Some(ty) => associated
                .entry(format!("{ty}::{}", f.name))
                .or_default()
                .push(index),
        }
        if f.receiver {
            receivers.entry(&f.name).or_default().push(index);
        }
        if f.sim_method {
            methods.entry(&f.name).or_default().push(index);
        }
        if let Some(host) = &f.host {
            host_methods.entry(host).or_default().push(index);
        }
    }
    // A renamed import (`detach_all as detach_building_factory`) calls the
    // functions it renames.
    for file in files.iter().filter(|file| file.rel.starts_with("sim/")) {
        let Some(code) = file.production.as_deref() else {
            continue;
        };
        for (at, _) in code.match_indices(" as ") {
            let start = code[..at].rfind([';', '}']).map_or(0, |k| k + 1);
            let head = code[start..at].split('{').next().unwrap_or("");
            if !head.split_whitespace().any(|word| word == "use") {
                continue;
            }
            let rest = &code[at + 4..];
            let alias = &rest[..rest.bytes().take_while(|&b| is_ident_byte(b)).count()];
            let Some(name) = ident_before(code, at).filter(|_| !alias.is_empty()) else {
                continue;
            };
            if let Some(targets) = free.get(name).cloned() {
                free.entry(alias).or_default().extend(targets);
            }
        }
    }
    let callees = |f: &WorldFn, call: &Call| -> Option<&Vec<usize>> {
        match &call.kind {
            CallKind::Method => receivers.get(call.name.as_str()),
            CallKind::Assoc(ty) => {
                let ty = if ty == "Self" {
                    f.impl_type.as_deref()?
                } else {
                    ty.as_str()
                };
                associated.get(&format!("{ty}::{}", call.name))
            }
            CallKind::Free => free.get(call.name.as_str()),
        }
    };
    // Each function's own owners and the functions it hands the world to.
    let mut owner_index: BTreeMap<String, usize> = BTreeMap::new();
    let mut owners: Vec<String> = Vec::new();
    let mut own = vec![OwnerSet::default(); fns.len()];
    let mut whole = vec![false; fns.len()];
    let mut edges: Vec<Vec<usize>> = vec![Vec::new(); fns.len()];
    let mut unfollowed: Vec<Vec<String>> = vec![Vec::new(); fns.len()];
    let mut pins_used = BTreeSet::new();
    let mut pinned = vec![false; fns.len()];
    let mut over = vec![false; fns.len()];
    for (index, f) in fns.iter().enumerate() {
        for use_ in &f.uses {
            match use_ {
                WorldUse::Field(name) => {
                    let next = owners.len();
                    let at = *owner_index.entry(name.clone()).or_insert(next);
                    if at == next {
                        assert!(
                            next < OwnerSet::CAPACITY,
                            "more world owners than OwnerSet holds"
                        );
                        owners.push(name.clone());
                    }
                    own[index].insert(at);
                }
                WorldUse::Method(name) => match methods.get(name.as_str()) {
                    Some(targets) => edges[index].extend(targets),
                    None => unfollowed[index].push(format!("`.{name}(..)`")),
                },
                WorldUse::Pass(call) => match callees(f, call) {
                    Some(targets) => edges[index].extend(targets),
                    None => unfollowed[index].push(format!("`{}(..)`", call.name)),
                },
                WorldUse::Store(host) => match host_methods.get(match host.as_str() {
                    "Self" => f.impl_type.as_deref().unwrap_or("Self"),
                    named => named,
                }) {
                    Some(targets) => edges[index].extend(targets),
                    None => unfollowed[index].push(format!("`{host}`")),
                },
                // The callback's own uses are its caller's, where it is written.
                WorldUse::Callback => whole[index] = true,
                WorldUse::Other => unfollowed[index].push("a value".to_string()),
            }
        }
        if WHOLE.iter().any(|&(key, _)| key == f.key) {
            pinned[index] = true;
            whole[index] = true;
        }
        if KNOT_PINS.iter().any(|&(key, _)| key == f.key) {
            pinned[index] = true;
            over[index] = true;
        }
    }
    // What each reaches through the functions it hands the world to.
    let mut reach = own;
    let mut reach_whole = whole;
    let mut reach_over = over.clone();
    loop {
        let mut changed = false;
        for index in 0..fns.len() {
            for &next in &edges[index] {
                if next == index {
                    continue;
                }
                let more = reach[next];
                changed |= reach[index].union(more);
                if reach_whole[next] && !reach_whole[index] {
                    reach_whole[index] = true;
                    changed = true;
                }
                if reach_over[next] && !reach_over[index] {
                    reach_over[index] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    // Reachability from the object pass, by the calls each body makes.
    let mut reached = vec![false; fns.len()];
    let mut stack: Vec<usize> = associated
        .get(&format!("{SIMULATION_TYPE}::advance_live_object_pass"))
        .cloned()
        .unwrap_or_default();
    assert!(
        !stack.is_empty(),
        "the object pass root is advance_live_object_pass"
    );
    let mut hosts_seen = BTreeSet::new();
    while let Some(index) = stack.pop() {
        if std::mem::replace(&mut reached[index], true) {
            continue;
        }
        let f = &fns[index];
        // A method's name alone (`host.restore()`) does not say its type: a
        // method call reaches a world function by handing it the world.
        let mut next: Vec<usize> = f
            .called
            .iter()
            .filter(|call| call.kind != CallKind::Method)
            .flat_map(|call| callees(f, call).into_iter().flatten().copied())
            .chain(edges[index].iter().copied())
            .collect();
        for ty in &f.named_types {
            if hosts_seen.insert(ty.as_str()) {
                next.extend(host_methods.get(ty.as_str()).into_iter().flatten().copied());
            }
        }
        stack.extend(next.into_iter().filter(|&next| !reached[next]));
    }
    let mut violations = Vec::new();
    let mut knot = Vec::new();
    // A host holds the world for all its methods: it is judged as one unit.
    let mut hosts: BTreeMap<&str, (OwnerSet, bool, bool, bool)> = BTreeMap::new();
    for (index, f) in fns.iter().enumerate() {
        if let Some(host) = &f.host_key {
            let unit = hosts.entry(host).or_default();
            unit.0.union(reach[index]);
            unit.1 |= reach_whole[index];
            unit.2 |= reached[index];
            unit.3 |= reach_over[index];
        }
        if reached[index] && pinned[index] {
            pins_used.insert(f.key.as_str());
        }
    }
    for (host, (owners_used, whole_world, host_reached, over_reach)) in &hosts {
        let host_pinned = WHOLE.iter().any(|&(key, _)| key == *host);
        if *host_reached && host_pinned {
            pins_used.insert(*host);
        }
        if !*host_reached || host_pinned {
            continue;
        }
        if owners_used.len() > MAX_PASS_OWNERS || *over_reach || *whole_world {
            knot.push(host.to_string());
        } else {
            violations.push(format!(
                "{host} holds the world but its methods use {} owners: hold them instead ({})",
                owners_used.len(),
                owners_used.names(&owners).join(", ")
            ));
        }
    }
    for (index, f) in fns.iter().enumerate() {
        if !reached[index] || f.shape != WorldShape::Body {
            continue;
        }
        if over[index] {
            knot.push(f.key.clone());
        } else if !unfollowed[index].is_empty() && !pinned[index] {
            violations.push(format!(
                "{} hands the whole world to {}: give that code the owners it uses, or pin it \
                 in WHOLE with why it needs the world",
                f.key,
                unfollowed[index].join(", ")
            ));
        } else if f.host.is_none() && !pinned[index] {
            if reach[index].len() > MAX_PASS_OWNERS || reach_over[index] || reach_whole[index] {
                knot.push(f.key.clone());
            } else {
                violations.push(format!(
                    "{} takes the world but uses {} owners: take them instead ({})",
                    f.key,
                    reach[index].len(),
                    reach[index].names(&owners).join(", ")
                ));
            }
        }
    }
    violations.sort();
    violations.dedup();
    assert!(
        violations.is_empty(),
        "{} object-pass function(s) that do not need the world: {violations:#?}",
        violations.len()
    );
    let stale: Vec<_> = WHOLE
        .iter()
        .chain(KNOT_PINS)
        .map(|&(key, _)| key)
        .filter(|key| !pins_used.contains(key))
        .collect();
    if !stale.is_empty() {
        advisory(format_args!(
            "retire unused WHOLE or KNOT_PINS entries: {stale:?}"
        ));
    }
    knot.sort();
    knot.dedup();
    let mut cold_used = BTreeSet::new();
    let mut cold_count = 0usize;
    let hot_knot: Vec<String> = knot
        .into_iter()
        .filter(|key| {
            let file = key.split(':').next().unwrap_or("");
            if let Some(&(prefix, _)) = COLD_WORLD_ORCHESTRATORS
                .iter()
                .find(|&&(prefix, _)| file.starts_with(prefix))
            {
                cold_used.insert(prefix);
                cold_count += 1;
                false
            } else {
                true
            }
        })
        .collect();
    let stale_cold: Vec<_> = COLD_WORLD_ORCHESTRATORS
        .iter()
        .map(|&(prefix, _)| prefix)
        .filter(|prefix| !cold_used.contains(prefix))
        .collect();
    if !stale_cold.is_empty() {
        advisory(format_args!(
            "retire unused cold orchestrator prefixes: {stale_cold:?}"
        ));
    }
    if hot_knot.len() != KNOT_COUNT || cold_count != COLD_KNOT_COUNT {
        advisory(format_args!(
            "whole-world access counts changed (hot: {KNOT_COUNT} -> {}, \
             cold: {COLD_KNOT_COUNT} -> {cold_count}). Review growth and update the baseline.",
            hot_knot.len()
        ));
    }
}

/// A prompt to consider a split when it improves ownership or readability.
const MAX_SOURCE_LINES: usize = 5_000;

#[test]
fn report_large_source_files() {
    let src_root = src_root();
    let over: Vec<String> = source_files(&src_root)
        .iter()
        .map(|file| (file.source.lines().count(), &file.rel))
        .filter(|(lines, _)| *lines > MAX_SOURCE_LINES)
        .map(|(lines, rel)| format!("{rel}: {lines} lines"))
        .collect();
    if !over.is_empty() {
        advisory(format_args!(
            "files over {MAX_SOURCE_LINES} lines: {over:?}. Consider splitting by responsibility."
        ));
    }
}

/// Tests read fixture files at run time through `crate::test_fixture`;
/// `include_str!`/`include_bytes!` stay for data the program itself needs.
/// Embedded fixtures made up most of the test executable and recompiled the
/// crate on every fixture edit. A literal fixture path must name a file, so a
/// removed fixture fails here even when only ignored tests read it.
#[test]
fn test_fixtures_are_read_at_run_time_from_existing_files() {
    let root = repo_root();
    let (mut embedded, mut missing) = (Vec::new(), Vec::new());
    for file in source_files(&root.join("src")) {
        let rel = file
            .path
            .strip_prefix(root)
            .expect("scanned file under the crate");
        let (file_embedded, file_missing) = fixture_violations(
            root,
            &rel.display().to_string(),
            &file.source,
            &file.blanked,
        );
        embedded.extend(file_embedded);
        missing.extend(file_missing);
    }
    assert!(
        embedded.is_empty(),
        "test fixtures embedded in the build: {embedded:?}\n\
         Read them with crate::test_fixture::text or ::bytes and a path from \
         the crate root."
    );
    assert!(
        missing.is_empty(),
        "test fixture paths that name no file: {missing:?}"
    );
}

#[test]
fn fixture_scan_flags_embeds_and_missing_paths_but_not_program_data() {
    let root = repo_root();
    let source = r#"
        const SHADER: &str = include_str!("batch_shader.wgsl");
        // include_str!("../../tools/commented_out.json")
        fn a() -> &'static str { include_str!("../../tools/spatial_oracle/a.json") }
        fn b() -> &'static [u8] {
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/b.bin"))
        }
        fn c() -> &'static str { crate::test_fixture::text("tools/README.md") }
        fn d() -> &'static str {
            crate::test_fixture::text(
                "tools/no_such_fixture.json",
            )
        }
    "#;
    let (embedded, missing) =
        fixture_violations(root, "x.rs", source, &blank_comments_and_literals(source));
    assert_eq!(embedded.len(), 2, "{embedded:?}");
    assert_eq!(missing, ["x.rs: tools/no_such_fixture.json"]);
}

/// Fixture embeds, and literal fixture paths that name no file, in one source
/// file shown as `rel`.
fn fixture_violations(
    root: &Path,
    rel: &str,
    source: &str,
    code: &str,
) -> (Vec<String>, Vec<String>) {
    let mut embedded = Vec::new();
    for needle in ["include_str!(", "include_bytes!("] {
        for (at, _) in code.match_indices(needle) {
            let arguments = macro_arguments(source, code, at + needle.len());
            let fixture = arguments.split('"').skip(1).step_by(2).any(|literal| {
                literal
                    .split('/')
                    .any(|part| matches!(part, "tools" | "tests" | "fixtures"))
            });
            if fixture {
                embedded.push(format!("{rel}: {}", arguments.trim()));
            }
        }
    }
    let mut missing = Vec::new();
    for needle in [
        "test_fixture::text(",
        "test_fixture::bytes(",
        "test_fixture::json(",
    ] {
        for (at, _) in code.match_indices(needle) {
            let argument = macro_arguments(source, code, at + needle.len());
            let argument = argument.trim().trim_end_matches(',').trim_end();
            let literal = argument.strip_prefix('"').and_then(|a| a.strip_suffix('"'));
            if let Some(file) = literal.filter(|file| !file.contains('"'))
                && !root.join(file).is_file()
            {
                missing.push(format!("{rel}: {file}"));
            }
        }
    }
    (embedded, missing)
}

/// Source text of the argument list that opens just before `start`, ending
/// at its matching parenthesis. `code` is `source` with comments and
/// literals blanked, so literal parentheses do not count.
fn macro_arguments<'a>(source: &'a str, code: &str, start: usize) -> &'a str {
    let mut depth = 1;
    for (at, byte) in code.bytes().enumerate().skip(start) {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return &source[start..at];
                }
            }
            _ => {}
        }
    }
    panic!("unclosed argument list at byte {start}")
}

/// The simulation's composition roots: structs of owner slots.
const ROOTS: &[(&str, &str)] = &[
    ("sim/world/mod.rs", "Simulation"),
    ("sim/world/substrate.rs", "ObjectSubstrate"),
    ("sim/world/world_map.rs", "WorldMap"),
    ("sim/game_entity_state.rs", "GameEntity"),
];

/// Each non-private slot of the simulation's composition roots is typed as an
/// owner: a struct whose fields are all private, so other modules change its
/// state only through its operations. A raw container, primitive, enum or
/// open struct in a root slot would let any module write that state directly.
/// `Option`, `Box`, `Arc`, `Rc` and `Sparse` wrappers are looked
/// through.
#[test]
fn composition_root_slots_are_owner_types() {
    // Root slots that are not owner structs, each with its reason.
    const GATED: &str = "a slot only some builds use (`sim::world::gated`): the state's own type \
                         where that build keeps it and `()` elsewhere, read and written only \
                         behind the same cfg";
    const PINNED: &[(&str, &str, &str)] = &[
        (
            "Simulation",
            "substrate",
            "the object root, whose own slots are checked as ObjectSubstrate",
        ),
        (
            "Simulation",
            "team_script_vm",
            "a boxed `sim::teams::TeamRoster`: the world asks its teams only that trait's \
             operations; the state behind it is checked as TeamScriptVm (BEHIND_TRAITS)",
        ),
        (
            "Simulation",
            "map",
            "the map root, whose own slots are checked as WorldMap; the object pass counts \
             it as one owner",
        ),
        (
            "WorldMap",
            "ice_cracks",
            "Firestorm's cracked-ice list, private to `sim::world` as it was on the world: \
             `pub(super)` reaches only that module, whose `ice` part changes it",
        ),
        (
            "GameEntity",
            "mission_leaf",
            "an enum of owner leaves, built once at entity construction; only fixtures replace it",
        ),
        (
            "GameEntity",
            "building",
            "a Building's own fields stored apart from the record every turn reads; each \
             keeps its visibility and owning module, so the slot opens nothing that was closed",
        ),
        (
            "ObjectSubstrate",
            "anims",
            "AnimStore's field is private to the `sim::anim_class` module, whose parts are \
             separate files: `pub(super)` reaches only that module",
        ),
        (
            "GameEntity",
            "seldom",
            "the object record's seldom part is the same record stored apart \
             (docs/en/sim-thread.md); its fields keep their visibility and owning modules, \
             so the slot opens nothing that was closed",
        ),
        ("Simulation", "debug_tools", GATED),
        (
            "Simulation",
            "reflected_warhead",
            "one optional interned warhead id (`Option<InternedId>`), written and consumed only \
             by `sim::combat` while a Phobos AttachEffect reflect detonation runs",
        ),
        ("Simulation", "receiver_fixture", GATED),
        ("Simulation", "bale_events", GATED),
        ("Simulation", "bunker_wall_events", GATED),
        ("Simulation", "lifecycle_test_events", GATED),
        (
            "GameEntity",
            "keep_target_on_move",
            "a per-entity latch written by the Move hook and the Unit AI range check; it asks \
             only the type's KeepTargetOnMove rule, and a save without it reads false",
        ),
    ];
    let src_root = src_root();
    let files = source_files(&src_root);
    // Parsed from the blanked source: `strip_test_items` works per line and
    // does not end a gated struct field, so `cfg(test)` items and fields are
    // dropped here instead.
    let mut structs: BTreeMap<String, Vec<Vec<FieldDecl>>> = BTreeMap::new();
    for file in files.iter().filter(|file| file.production.is_some()) {
        for (name, fields) in struct_definitions(&file.blanked) {
            structs.entry(name).or_default().push(fields);
        }
    }
    let mut violations = Vec::new();
    let mut pins_used = BTreeSet::new();
    for &(rel, root) in ROOTS {
        let file = files
            .iter()
            .find(|file| file.rel == rel)
            .unwrap_or_else(|| panic!("{rel} exists"));
        let (_, fields) = struct_definitions(&file.blanked)
            .into_iter()
            .find(|(name, _)| name == root)
            .unwrap_or_else(|| panic!("struct {root} in {rel}"));
        for field in fields.iter().filter(|field| field.non_private) {
            if PINNED
                .iter()
                .any(|&(pinned_root, slot, _)| pinned_root == root && slot == field.name)
            {
                pins_used.insert((root, field.name.clone()));
                continue;
            }
            if let Err(why) = owner_type_verdict(&structs, &field.ty) {
                violations.push(format!("{root}.{}: `{}` {why}", field.name, field.ty));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "composition-root slots that are not owner types: {violations:#?}\n\
         Give the state an owner struct with private fields and rule-named \
         operations, or pin the slot here with its reason."
    );
    let stale: Vec<_> = PINNED
        .iter()
        .filter(|&&(root, slot, _)| !pins_used.contains(&(root, slot.to_string())))
        .collect();
    assert!(stale.is_empty(), "stale PINNED entr(ies): {stale:?}");
    // The state behind a slot pinned as a trait object is an owner struct
    // too, though the slot's type no longer names it.
    const BEHIND_TRAITS: &[&str] = &["TeamScriptVm"];
    for state in BEHIND_TRAITS {
        if let Err(why) = owner_type_verdict(&structs, state) {
            panic!("{state}, the state behind a trait-object slot, {why}");
        }
    }
}

#[test]
fn slot_type_scan_reads_wrappers_tuples_and_visibility() {
    let code = "pub struct A<T> where T: Copy { pub(crate) x: Option<Arc<B>>, #[serde(skip)] y: Vec<(u8, u16)>,\n\
                #[cfg(test)] pub z: u8 }\n\
                struct B(pub u8, C);\n\
                pub(crate) struct C;\n\
                #[cfg(any(test, feature = \"x\"))]\n\
                struct D<P, Q> { pub open: P, q: Q }\n\
                #[cfg(test)]\n\
                mod tests { struct E { pub open: u8 } }\n";
    let defs = struct_definitions(code);
    let names: Vec<_> = defs.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["A", "B", "C"]);
    let a = &defs[0].1;
    assert_eq!(a.len(), 2, "the cfg(test) field is not a production slot");
    assert_eq!((a[0].non_private, a[0].name.as_str()), (true, "x"));
    assert_eq!(
        (a[1].non_private, a[1].ty.as_str()),
        (false, "Vec<(u8, u16)>")
    );
    assert_eq!(slot_base_type(&a[0].ty), "B");
    assert!(defs[1].1[0].non_private && !defs[1].1[1].non_private);
    assert!(defs[2].1.is_empty());
    let structs: BTreeMap<String, Vec<Vec<FieldDecl>>> = defs
        .into_iter()
        .map(|(name, fields)| (name, vec![fields]))
        .collect();
    assert!(owner_type_verdict(&structs, "Option<C>").is_ok());
    assert!(owner_type_verdict(&structs, "Sparse<crate::x::C>").is_ok());
    assert!(owner_type_verdict(&structs, "crate::x::B").is_err());
    assert!(owner_type_verdict(&structs, "BTreeMap<u8, C>").is_err());
    assert!(owner_type_verdict(&structs, "SomeEnum").is_err());
}

struct FieldDecl {
    non_private: bool,
    name: String,
    ty: String,
}

/// Whether a slot of type `ty` is an owner struct, or why not.
fn owner_type_verdict(
    structs: &BTreeMap<String, Vec<Vec<FieldDecl>>>,
    ty: &str,
) -> Result<(), String> {
    const RAW: &[&str] = &[
        "Vec", "VecDeque", "BTreeMap", "BTreeSet", "HashMap", "HashSet", "String", "bool", "char",
        "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
        "f32", "f64",
    ];
    let base = slot_base_type(ty);
    if base.is_empty() || base.starts_with(['(', '[', '&']) || RAW.contains(&base) {
        return Err("is a raw value or container".to_string());
    }
    let Some(definitions) = structs.get(base) else {
        return Err("is not a struct (an enum, alias or foreign type)".to_string());
    };
    let open: Vec<&str> = definitions
        .iter()
        .flatten()
        .filter(|field| field.non_private)
        .map(|field| field.name.as_str())
        .collect();
    if open.is_empty() {
        Ok(())
    } else {
        Err(format!("has non-private fields {open:?}"))
    }
}

/// The world keeps its teams as a boxed `sim::teams::TeamRoster`. Only the
/// team scripts' own code takes the box to change (`team_script_vm_mut`) or
/// the team scripts back out of it (`vm`, `vm_mut`); every other module asks
/// the trait through the world's own entries.
#[test]
fn team_script_vm_handle_stays_with_the_team_scripts() {
    const TEAM_SCRIPTS: &[&str] = &["sim/team_script_vm/"];
    let (own, outside): (Vec<_>, Vec<_>) = production_files_in(&[""])
        .into_iter()
        .filter(|(_, code)| {
            code.contains(".vm()")
                || code.contains(".vm_mut()")
                || code.contains(".team_script_vm_mut()")
        })
        .map(|(rel, _)| rel)
        .partition(|rel| TEAM_SCRIPTS.iter().any(|own| rel.starts_with(own)));
    assert!(
        !own.is_empty(),
        "the scan finds no use of the handle in the team scripts themselves"
    );
    assert!(
        outside.is_empty(),
        "production code outside the team scripts takes them out of the world's \
         TeamRoster box: {outside:?}\nAsk `sim::teams::TeamRoster` for what the \
         code needs, or give the trait that operation."
    );
}

/// The type a slot names, through `Option`/`Box`/`Arc`/`Rc`/`Sparse`
/// and paths.
fn slot_base_type(ty: &str) -> &str {
    let mut ty = ty.trim();
    loop {
        let (path, generics) = ty.find('<').map_or((ty, ""), |at| ty.split_at(at));
        let last = path.rsplit("::").next().unwrap_or(path).trim();
        if ["Option", "Box", "Arc", "Rc", "Sparse"].contains(&last)
            && generics.starts_with('<')
            && generics.ends_with('>')
        {
            ty = generics[1..generics.len() - 1].trim();
        } else {
            return last;
        }
    }
}

/// Every production `struct` item in blanked `code`, with its production
/// fields in order. Tuple fields are named by position; unit structs have
/// none. Items and fields gated on `cfg(test)` or `cfg(any(test, ..))` are
/// skipped.
fn struct_definitions(code: &str) -> Vec<(String, Vec<FieldDecl>)> {
    let bytes = code.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let gated = cfg_test_items(code);
    let mut out = Vec::new();
    for (at, _) in code.match_indices("struct") {
        let end = at + "struct".len();
        if gated.iter().any(|&(start, stop)| start <= at && at < stop)
            || (at > 0 && is_ident(bytes[at - 1]))
            || !bytes.get(end).is_some_and(u8::is_ascii_whitespace)
        {
            continue;
        }
        let name_start = end + code[end..].len() - code[end..].trim_start().len();
        let name_len = code[name_start..]
            .bytes()
            .take_while(|&b| is_ident(b))
            .count();
        if name_len == 0 {
            continue;
        }
        let name = &code[name_start..name_start + name_len];
        // The body opens at the first `{`, `(` or `;` outside the generics.
        let mut depth = 0i32;
        let mut open = None;
        let mut prev = 0u8;
        for (offset, b) in code[name_start + name_len..].bytes().enumerate() {
            match b {
                b'<' => depth += 1,
                b'>' if prev != b'-' => depth -= 1,
                b'{' | b'(' | b';' if depth == 0 => {
                    open = Some((name_start + name_len + offset, b));
                    break;
                }
                _ => {}
            }
            prev = b;
        }
        let Some((open_at, open_byte)) = open else {
            continue;
        };
        if open_byte == b';' {
            out.push((name.to_string(), Vec::new()));
            continue;
        }
        let close_byte = if open_byte == b'{' { b'}' } else { b')' };
        let mut nesting = 0i32;
        let mut close_at = None;
        for (offset, b) in code[open_at..].bytes().enumerate() {
            if b == open_byte {
                nesting += 1;
            } else if b == close_byte {
                nesting -= 1;
                if nesting == 0 {
                    close_at = Some(open_at + offset);
                    break;
                }
            }
        }
        let Some(close_at) = close_at else {
            continue;
        };
        let named = open_byte == b'{';
        let fields = split_top_level(&code[open_at + 1..close_at])
            .into_iter()
            .enumerate()
            .filter_map(|(index, part)| parse_field_decl(part, named, index))
            .collect();
        out.push((name.to_string(), fields));
    }
    out
}

/// `text` split at commas outside brackets, braces, parentheses and generics.
fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let mut prev = 0u8;
    for (at, b) in text.bytes().enumerate() {
        match b {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if prev == b'-' => {}
            b')' | b']' | b'}' | b'>' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
        prev = b;
    }
    parts.push(&text[start..]);
    parts
}

fn parse_field_decl(part: &str, named: bool, index: usize) -> Option<FieldDecl> {
    let mut rest = part.trim();
    // Attributes such as `#[serde(skip)]` precede the field.
    while let Some(after) = rest.strip_prefix("#[") {
        let mut depth = 1i32;
        let close = after.bytes().position(|b| {
            match b {
                b'[' => depth += 1,
                b']' => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        if is_cfg_test(&after[..close]) {
            return None;
        }
        rest = after[close + 1..].trim_start();
    }
    if rest.is_empty() {
        return None;
    }
    let non_private = rest.starts_with("pub") && rest[3..].starts_with([' ', '\t', '\n', '(']);
    if non_private {
        rest = rest[3..].trim_start();
        if rest.starts_with('(') {
            rest = rest[rest.find(')')? + 1..].trim_start();
        }
    }
    let (name, ty) = if named {
        let (name, ty) = rest.split_once(':')?;
        (name.trim().to_string(), ty)
    } else {
        (index.to_string(), rest)
    };
    Some(FieldDecl {
        non_private,
        name,
        ty: ty.split_whitespace().collect::<Vec<_>>().join(" "),
    })
}

/// Whether an attribute's contents gate on tests.
fn is_cfg_test(attribute: &str) -> bool {
    ["cfg(test", "cfg(any(test", "cfg(all(test"]
        .iter()
        .any(|gate| attribute.trim_start().starts_with(gate))
}

/// Byte ranges of the items in blanked `code` gated on tests: from the
/// attribute to the item's `;` or `,`, or to the close of its block.
fn cfg_test_items(code: &str) -> Vec<(usize, usize)> {
    let mut items = Vec::new();
    for (at, _) in code.match_indices("#[") {
        let Some(close) = code[at..].find(']') else {
            continue;
        };
        if !is_cfg_test(&code[at + 2..at + close]) {
            continue;
        }
        let start = at + close + 1;
        let mut depth = 0i32;
        let mut prev = 0u8;
        for (offset, b) in code[start..].bytes().enumerate() {
            match b {
                b'(' | b'[' | b'<' => depth += 1,
                b'>' if prev == b'-' => {}
                b')' | b']' | b'>' => depth -= 1,
                b';' | b',' if depth == 0 => {
                    items.push((at, start + offset));
                    break;
                }
                b'{' if depth == 0 => {
                    let mut nesting = 0i32;
                    let block_end = code[start + offset..].bytes().position(|b| {
                        match b {
                            b'{' => nesting += 1,
                            b'}' => nesting -= 1,
                            _ => {}
                        }
                        nesting == 0
                    });
                    items.push((at, block_end.map_or(code.len(), |end| start + offset + end)));
                    break;
                }
                b'}' if depth == 0 => break,
                _ => {}
            }
            prev = b;
        }
    }
    items
}

/// Holding a root reaches only owner operations. No function another module
/// can call hands out mutable access to anything but an owner struct (one
/// whose fields are all private), and no method is a plain one-field setter,
/// except the pinned ones with their reasons. With
/// `composition_root_slots_are_owner_types`, this is what stops a
/// `&mut Simulation` signature from writing state past its owner: every slot
/// is an owner, and no owner opens its state through a handout or a setter.
/// Scans the engine's production code. Trait-impl and trait methods count as
/// callable from anywhere; `&mut Self` from `&mut self` reaches nothing new,
/// and a root's slots are checked by the guard above. A setter is a `set` or
/// `set_*` method; a single store under a rule's name is an operation.
#[test]
fn mutable_handouts_and_setters_are_owner_operations() {
    const ENGINE: &[&str] = &["sim/", "map/", "net/", "rules/", "util/", "values/"];
    // (file, function, reason): mutable access to something other than an
    // owner struct.
    const RMG: &str =
        "random-map generator scratch, consumed into map data before a scenario exists";
    const PAYLOAD: &str =
        "a command's payload bytes under construction, which the simulation decodes";
    const CELL_MAP: &str =
        "a generic cell-keyed container; every CellMap is a private field of its owner";
    const DEFINITIONS: &str = "a generic container of the team AI's definitions by name; every \
                               Definitions is a field of TeamDefinitions that only sim::teams sees";
    const TERRAIN: &str = "the resolved terrain grid's private cell storage (pub(super)); \
                             ResolvedTerrainGrid owns every write to its cells";
    const SHARED: &str = "generic change-tracking containers the presentation copy syncs from \
                          (docs/en/sim-thread.md); every Synced, DerivedCache and ChunkedVec is a \
                          field of its owner";
    const SPARSE: &str = "a generic out-of-line holder for state most objects leave at its \
                          default; every Sparse is a field of its owner and holds an owner struct";
    const LASER: &str = "LaserDraw 0x0054FE60 returns the new laser for its caller's postprocessing \
                         (FireAt 0x006FF50A..0x006FF571); the caller finishes its own frame fact";
    const ANIM_OBJECT: &str = "AnimObject's fields are private to the `sim::anim_class` module, \
                               whose parts are separate files: `pub(super)` reaches only that \
                               module, so the handout opens nothing outside it";
    const DRIVER_STORE: &str = "a type-erased slot handing a driver crate above vera20k-sim back \
                                the store it plugged in: only that crate can name `T`";
    const COMMANDER_MEMORY: &str = "VERA AI's memory: its type sits in vera20k-sim for the \
                                    house's save and state hash, while vera20k-sim-commander, \
                                    above it, thinks with it";
    const PINNED_HANDOUTS: &[(&str, &str, &str)] = &[
        (
            "sim/commander_bridge.rs",
            "get_or_insert_with",
            DRIVER_STORE,
        ),
        ("sim/ext_state/mod.rs", "get_or_insert_with", DRIVER_STORE),
        (
            "sim/commander_bridge.rs",
            "vera_commander_mut",
            COMMANDER_MEMORY,
        ),
        ("sim/house_state.rs", "vera_commander_mut", COMMANDER_MEMORY),
        ("map/resolved_terrain/terrain_cells.rs", "all_mut", TERRAIN),
        ("map/resolved_terrain/terrain_cells.rs", "get_mut", TERRAIN),
        ("map/resolved_terrain/terrain_cells.rs", "iter_mut", TERRAIN),
        (
            "map/resolved_terrain/terrain_cells.rs",
            "index_mut",
            TERRAIN,
        ),
        ("map/rmg/grid.rs", "get_mut", RMG),
        ("map/rmg/grid.rs", "ref_cell_mut", RMG),
        ("map/rmg/grid.rs", "cell_native_mut", RMG),
        ("map/rmg/grid.rs", "cells_in_native_order_mut", RMG),
        ("map/rmg/scratch.rs", "get_mut", RMG),
        ("map/rmg/scratch.rs", "cells_mut", RMG),
        (
            "map/tubes.rs",
            "install_receipt",
            "the map read builds the tube receipt in place once; binding takes it once",
        ),
        (
            "net/udp.rs",
            "deref_mut",
            "UdpWriteGuard construction is private to LanUdpTransport::write; its only callers \
             project the existing LanConnections and GlobalChannel owners, whose fields are private",
        ),
        (
            "rules/native_processing/pass_processor.rs",
            "family_mut",
            "private to the `rules::native_processing` module, whose parts are separate files: \
             `pub(super)` reaches only that module, whose passes fill each family",
        ),
        (
            "rules/native_processing/processed_type.rs",
            "read_member",
            "private to the `rules::native_processing` module, whose parts are separate files: \
             `pub(super)` reaches only that module, whose passes fill each family",
        ),
        (
            "rules/ruleset/lookup.rs",
            "warhead_mut",
            "private to the `rules::ruleset` module, whose parts are separate files: \
             `pub(super)` reaches only that module, whose load fills the warheads",
        ),
        (
            "rules/ruleset/lookup.rs",
            "projectile_mut",
            "private to the `rules::ruleset` module, whose parts are separate files: \
             `pub(super)` reaches only that module, whose load fills the projectiles",
        ),
        (
            "rules/art_data.rs",
            "get_mut",
            "art rules installed at load: the registry fills SHP frame sizes into its own \
             entries, and fixtures reach it through art_entry_mut_for_test",
        ),
        ("sim/anim_class/store.rs", "get_mut", ANIM_OBJECT),
        (
            "sim/entity_store/damage_fires.rs",
            "damage_fires_mut",
            "the entity store owns the damage-fire column; the hand-out wakes and touches \
             through prepare_actor_edit, and DamageFires' fields are private to the \
             `sim::anim_class` module",
        ),
        (
            "sim/entity_store/damage_fires.rs",
            "damage_fires_stored_mut",
            "same column hand-out, lent only when already stored so a clear allocates \
             nothing; wake and touch go through prepare_actor_edit",
        ),
        (
            "sim/entity_store/kratos_aircraft_attitude.rs",
            "get_mut_with_kratos_aircraft_attitude",
            "the entity store owns the Kratos attitude column; the type-change reset \
             takes one prepare_actor_edit hand-out and clears the column inside the \
             same borrow as the type write and refresh_after_type_store, so a \
             separate clear would double-wake",
        ),
        (
            "sim/entity_store/rare_links.rs",
            "get_mut_with_rare_links",
            "the entity store owns the rare-links column; Anim-pointer expiry \
             takes one prepare_actor_edit hand-out and expires the Behind anim \
             inside the same borrow as the actor's other retained-Anim clears, \
             so separate expire_behind_anim / get_mut hand-outs would double-wake",
        ),
        ("sim/command.rs", "payload_mut", PAYLOAD),
        ("sim/cell_map.rs", "get_mut", CELL_MAP),
        ("sim/cell_map.rs", "get_or_insert_with", CELL_MAP),
        ("sim/cell_map.rs", "values_mut", CELL_MAP),
        ("sim/combat/laser.rs", "create", LASER),
        ("sim/combat/laser.rs", "create_with_options", LASER),
        ("sim/combat/laser.rs", "construct", LASER),
        (
            "sim/pathfinding/zone_hierarchy.rs",
            "cell_zone_ids_mut",
            "the zone build writes a level's cell zone ids (zone_build/hierarchy.rs)",
        ),
        (
            "sim/pathfinding/zone_hierarchy.rs",
            "levels_mut",
            "the zone build and bridge zone publication edit the levels; the handout drops \
             the precheck memo first",
        ),
        (
            "sim/pathfinding/zone_map.rs",
            "base_topology_mut",
            "zone repair rewrites base topology records in place, after the handout \
             invalidates navigation history",
        ),
        (
            "sim/runtime.rs",
            "resources_mut",
            "SimRuntime's bound resources for a write; SimResources is the slot's own type, \
             shared only with a presentation copy the host drops first (docs/en/sim-thread.md)",
        ),
        ("sim/teams/table.rs", "get_mut", DEFINITIONS),
        ("sim/teams/table.rs", "get_or_insert_with", DEFINITIONS),
        (
            "sim/world/frame_channel.rs",
            "emit_and_finish",
            "a producer finishes the fact it just emitted, before the frame tail reads the channel",
        ),
        ("util/synced.rs", "deref_mut", SHARED),
        ("util/synced.rs", "get_mut", SHARED),
        (
            "util/synced.rs",
            "writable",
            "only the block owner holds the vector. A terrain block detaches before a write",
        ),
        ("util/synced.rs", "iter_mut", SHARED),
        ("util/synced.rs", "index_mut", SHARED),
        (
            "sim/storage/dense_id_map.rs",
            "live_chunks_mut",
            "generic dense ascending-ID container. Disjoint chunks stay with the owning animation store",
        ),
        (
            "sim/entity_store/components.rs",
            "ground_cores_mut",
            "private to the entity store. Its ground motion pass splits the column alongside disjoint actor rows",
        ),
        (
            "sim/combat/parallel_fire/changes.rs",
            "deferred_mut",
            "crate-private reusable scratch slice populated and drained within one Phase 3 combat pass",
        ),
        (
            "sim/world/parallel_ai/admission.rs",
            "prepare_pages",
            "module-private reusable worker page slice filled in parallel and drained within one Phase 1 pass",
        ),
        (
            "sim/storage/dense_id_map.rs",
            "get_mut",
            "generic dense ascending-ID container; owning stores (`ProjectileStore`, `AnimStore`) wrap it with touch logs",
        ),
        (
            "sim/storage/dense_id_map.rs",
            "iter_mut",
            "generic dense ascending-ID container; owning stores (`ProjectileStore`, `AnimStore`) wrap it with touch logs",
        ),
        (
            "sim/storage/dense_id_map.rs",
            "values_mut",
            "generic dense ascending-ID container; owning stores (`ProjectileStore`, `AnimStore`) wrap it with touch logs",
        ),
        (
            "sim/side_records.rs",
            "get_mut",
            "generic sorted per-object container; every `SideRecords` is a private field of its owning store (`MinerStore`, `SpawnManagerStore`, `SlaveManagerStore`)",
        ),
        (
            "sim/side_records.rs",
            "values_mut",
            "generic sorted per-object container; every `SideRecords` is a private field of its owning store (`MinerStore`, `SpawnManagerStore`, `SlaveManagerStore`)",
        ),
        ("util/sparse.rs", "deref_mut", SPARSE),
        ("util/sparse.rs", "stored_mut", SPARSE),
        (
            "util/sync.rs",
            "get_mut",
            "the threaded browser build's stand-in for OnceLock::get_mut, on a cell held exclusively",
        ),
    ];
    // (file, method, reason): `set`/`set_*` methods whose body stores one
    // parameter. Each stores one native member; the decision to store it
    // lives in the cited native caller, which the Rust caller ports.
    const PINNED_SETTERS: &[(&str, &str, &str)] = &[
        (
            "sim/entity_store.rs",
            "set_defer_compaction",
            "transient pass-scoped compaction guard keeping live-pass EntitySlot handles valid until tick end",
        ),
        (
            "sim/slave_manager_state.rs",
            "set_owner",
            "the slave manager owns the link between a worker and its master",
        ),
        (
            "map/resolved_terrain/deformation.rs",
            "set_terrain_deformation",
            "VERA's own switch with no native member: whether a grid may deform, set by the \
             simulation from the scenario's [CombatDamage] TerrainDeformation=",
        ),
        (
            "net/global.rs",
            "set_timing",
            "Set_Timing (0x00540C60) forwards its timing to the global channel's +0x28..+0x30 \
             through vt+0x38 (0x00540D10) only when its bool argument is set",
        ),
        (
            "net/live_commands/sequenced.rs",
            "set_presentation_hidden",
            "whether the game window is hidden, reported by the app: a hidden window, which \
             its system may throttle, never reports falling behind the relay's clock",
        ),
        (
            "net/reliable.rs",
            "set_timing",
            "Set_Timing (0x00540C60) stores the manager's +0x58..+0x60 and copies them into \
             every private connection's +0x28..+0x30 (0x00540CBE..0x00540CE1)",
        ),
        (
            "rules/object_type/queries.rs",
            "set_voxel_shadow_index",
            "runs only inside RuleSet's load",
        ),
        (
            "rules/object_type/queries.rs",
            "set_secret_lab",
            "runs only inside RuleSet's load",
        ),
        (
            "rules/personal_rules.rs",
            "set_building_production_queue",
            "VERA's own switch with no native member: the Options page's Building Production \
             Queue box, which the app passes in for the rules the next scenario reads",
        ),
        (
            "rules/personal_rules.rs",
            "set_fix_original_bugs",
            "VERA's own switch with no native member: the skirmish Game Options' Fix Original \
             Gameplay Bugs box, which the app passes in for the rules the next scenario reads",
        ),
        (
            "rules/personal_rules.rs",
            "set_unit_rebalance",
            "VERA's own switch with no native member: the skirmish and multiplayer Game Options' \
             Unit Rebalance box, which the app passes in for the rules the next scenario reads",
        ),
        (
            "rules/personal_rules.rs",
            "set_dropship_loadout",
            "VERA's own switch with no native member: the skirmish and multiplayer Game Options' \
             Dropships box, which the app passes in for the rules the next scenario reads",
        ),
        (
            "rules/personal_rules.rs",
            "set_per_factory_queues",
            "VERA's own switch with no native member: the Experimental page's per-factory \
             queues box, which the app passes in for the rules the next scenario reads",
        ),
        (
            "rules/personal_rules.rs",
            "set_wasm_budget",
            "VERA's own switch with no native member: VERA.INI's [VERA] WasmBudget=, which the \
             app passes in for the Wasm module budget the next scenario reads",
        ),
        (
            "rules/personal_rules.rs",
            "set_automation_allowed",
            "VERA's own switch with no native member: the room switch \"Allow automation\" \
             (Wasm client modules, RFC 0001 6i), which the app passes in for the next scenario",
        ),
        (
            "sim/ext_modules/rules.rs",
            "set_automation_allowed",
            "VERA's own switch with no native member: the loader hands the room's \"Allow \
             automation\" to the prepared Wasm modules (global AutomationAllowed, RFC 0001 7.8)",
        ),
        (
            "sim/trigger_runtime.rs",
            "set_client_forwarding",
            "VERA-only presentation flag with no native member: whether event sites also build \
             SimEvent payloads for Wasm client modules (sim::ext_modules::client_outbox)",
        ),
        (
            "rules/personal_rules.rs",
            "set_terrain_deformation",
            "VERA's own switch with no native member: the skirmish Game Options' Terrain \
             Deformation box, which the app passes in for the rules the next scenario reads",
        ),
        (
            "rules/superweapon_type.rs",
            "set_tech_level",
            "runs only inside RuleSet's load: Phobos SW.TechLevel",
        ),
        (
            "rules/superweapon_type.rs",
            "set_aux_technos",
            "runs only inside RuleSet's load: Phobos SW.AuxTechnos",
        ),
        (
            "rules/superweapon_type.rs",
            "set_neg_technos",
            "runs only inside RuleSet's load: Phobos SW.NegTechnos",
        ),
        (
            "sim/ai_base_building.rs",
            "set_mode",
            "AI_Manage_Build_Queue's mode: 2 for a harvester (0x004FE109), 1 for a building (0x004FE3AB)",
        ),
        (
            "sim/aircraft/carryall_state.rs",
            "set",
            "Foot+0x424, written by the pickup (0x00417297), the drop (0x00416C66) and an \
             ordinary aircraft unload (0x00415548)",
        ),
        (
            "sim/building_entry_state.rs",
            "set_nearest_occupiable_seek",
            "Ares writes the +0x691 seek latch with its scan's answer (0x10046A8B/0x10046ACC)",
        ),
        (
            "sim/combat/state.rs",
            "set_team_recruitable",
            "TeamClass::Add_Member stores AreTeamMembersRecruitable into +0x422 (0x006EA500)",
        ),
        (
            "sim/combat/state.rs",
            "set_archive_target",
            "TechnoClass::Set_ArchiveTarget (0x0070C610)",
        ),
        (
            "sim/combat/health_state.rs",
            "set",
            "the native +0x6C stores outside ReceiveDamage listed on Health::set, \
             such as a crash's kill (0x004DEC72) and a parasite's death (0x0062A46A)",
        ),
        (
            "sim/components.rs",
            "set_attached",
            "Ares RecalculateStats 0x100460A0 derives Foot+580 from the attachment vector; \
             GameEntity::set_attached_speed records here whether it differs from the crate baseline",
        ),
        (
            "sim/economy.rs",
            "set_score",
            "the module SetScore action assigns the house score outright (RFC 0001 appendix 5.3)",
        ),
        (
            "sim/game_entity_state.rs",
            "set_useless",
            "Mission_Harvest alone writes Techno+3D0 at 0x0073E8FA/0x0073E925; \
             depot admission reads the same latch",
        ),
        (
            "sim/house_state.rs",
            "set_alternate_base",
            "trigger action 137 (0x0050DFE0) writes House+0x5494",
        ),
        (
            "sim/house_state.rs",
            "set_ui_name",
            "House+0x1602A: CreateHouses (0x00688092, 0x00688252) and UIName= (0x00500C5D)",
        ),
        (
            "sim/house_state.rs",
            "set_aircraft_team_ratio",
            "TAction 77 stores the signed Action+90 (0x006DF38E)",
        ),
        (
            "sim/house_state.rs",
            "set_infantry_team_ratio",
            "TAction 78 stores the signed Action+90 (0x006DF3B8)",
        ),
        (
            "sim/house_state.rs",
            "set_unit_team_ratio",
            "TAction 79 stores the signed Action+90 (0x006DF3E2)",
        ),
        (
            "sim/house_state.rs",
            "set_nuke_target",
            "SuperClass::Launch's MultiMissile arm (0x006CDDC4)",
        ),
        (
            "sim/house_state.rs",
            "set_preferred_super_weapon_target_kind",
            "TAction 35 stores the signed dword without clamping (0x006DE1F1)",
        ),
        (
            "sim/house_state.rs",
            "set_preferred_super_weapon_target",
            "House 0x0050DA00, reached by TAction 135 (0x006E43E0)",
        ),
        (
            "sim/house_state.rs",
            "set_ai_triggers_active",
            "TActions 74/75 store only House+1F2 (0x006DF2FA, 0x006DF339)",
        ),
        (
            "sim/house_state.rs",
            "set_personality",
            "VERA's skirmish launch draw (`crate::rules::personality`): the one write of a \
             computer house's commander, installed by scenario bootstrap before the match starts",
        ),
        (
            "sim/house_state.rs",
            "set_module_build_time",
            "the module modifier owner installs the BuildTimeMultiplier it composes from every \
             modifier on the house (RFC 0001 6c) after each change",
        ),
        (
            "sim/mission/state.rs",
            "set_handler_state",
            "the handler-state dword native mission handlers write while executing",
        ),
        (
            "sim/movement/fly_height.rs",
            "set_flight_level",
            "Horizontal_Step's height target (0x004CF3F6, 0x004CF4B6, 0x004CF4CF)",
        ),
        (
            "sim/movement/hover_state.rs",
            "set_head",
            "Hover's path head, stored by ProcessMovement when it accepts a tunnel exit (0x005150EE)",
        ),
        (
            "sim/movement/teleport_state.rs",
            "set_pending_state",
            "Techno+280, published by the reinforcement (0x0065F29F)",
        ),
        (
            "sim/movement/teleport_state.rs",
            "set_state",
            "teleport +0x38, stored by the Process's warp states and TimerCheck \
             (0x007197CC..0x00719BF0)",
        ),
        (
            "sim/movement/teleport_state.rs",
            "set_destination",
            "Techno+0x288, moved by the Process's blocked-landing search",
        ),
        (
            "sim/movement/teleport_state.rs",
            "set_warping_in",
            "Techno+0x271, cleared by TimerCheck's expiry and state 7",
        ),
        (
            "sim/movement/tunnel_movement.rs",
            "set_state",
            "TunnelLocomotionClass+0x18, written directly by its members in tunnel_process.rs",
        ),
        (
            "sim/movement/tunnel_movement.rs",
            "set_destination",
            "TunnelLocomotionClass+0x1C, written directly by its members in tunnel_process.rs",
        ),
        (
            "sim/object_fall.rs",
            "set_attached_anim_flag",
            "Object+84: SetOwnerObject 0x00424B50 sets it when an Anim attaches and the last \
             detach (0x00424B79, 0x0042291A) clears it, both through anim_class",
        ),
        (
            "sim/object_fall.rs",
            "set_parachute_animation",
            "ObjectClass::Paradrop publishes Object+88 at 0x005F5AF1 before \
             SetOwnerObject 0x005F5AFE; creation failure and matching expiry clear it",
        ),
        (
            "sim/pathfinding/zone_map.rs",
            "set_bridge_redirect",
            "the zone grid's derived bridge redirect table, rebuilt at zone build and bridge repair",
        ),
        (
            "sim/rocking/rocking_state.rs",
            "set_vel_sideways_native",
            "Techno+330, written by CaptureManager (0x00471C78)",
        ),
        (
            "sim/rocking/rocking_state.rs",
            "set_vel_forwards_native",
            "Techno+334, replaced by Drive (0x004B19F7)",
        ),
        (
            "sim/scenario_session.rs",
            "set_fixed_alliance",
            "Scenario flag 0x400: Apply_Squad_Alliances clears it in GameMode 4 (0x0069B19B) \
             and sets it after the squad alliances (0x0069B4E2)",
        ),
        (
            "sim/scenario_session.rs",
            "set_campaign_map_stage",
            "Scenario+35A0: MapSelect writes the chosen stage (0x005AE1FA/0x005AE0B8); \
             carry-over restores that word separately from the incoming restart record",
        ),
        (
            "sim/snapshot/scenario_resources.rs",
            "set_elapsed_buckets",
            "ScenarioSave stops +0x614 into the +0x61C accumulator (0x00689360..0x0068936F) \
             before its stream write (0x00689378); the save boundary stores that value",
        ),
        (
            "sim/snapshot/saved_local_view.rs",
            "set_credits_counter",
            "MouseClass::Save (0x005BE6D0, store 0x005BE715) captures CreditsClass+4; \
             this snapshot field records the presentation owner's displayed counter",
        ),
        (
            "sim/snapshot/saved_local_view.rs",
            "set_radar_housing",
            "RadarClass::Load (0x006568A0) and MouseClass::Load (0x005BDF70, 0x005BE092) \
             read the radar housing back; this snapshot field records the render owner's housing",
        ),
        (
            "sim/stage.rs",
            "set_value",
            "the unload resets the dump counter without restarting its clock (0x0073E3xx)",
        ),
        (
            "sim/stage.rs",
            "set_rate",
            "Repair changes only the rate and keeps the timer (0x0044BCD6)",
        ),
        (
            "sim/superweapon/mod.rs",
            "set_recharge_time",
            "SuperClass::SetRechargeTime (0x006CC280, TAction 132) changes only Super+24",
        ),
        (
            "sim/movement/facing_class.rs",
            "set_rate_word",
            "the module ROTMultiplier writes the scaled body rate and restores the native rate word when it expires",
        ),
        (
            "sim/teams/house_creation.rs",
            "set_trigger_ratio",
            "TAction 76 stores the signed +0x90 dword unchanged (0x006DF364)",
        ),
        (
            "sim/vehicle_theft_state.rs",
            "set_killed_from_owner",
            "Ares copies the new owner's MultiplayPassive into the driver-killed flag \
             (0x100456E8..0x100456F5)",
        ),
        (
            "sim/vehicle_theft_state.rs",
            "set_vehicle_seek",
            "the Ares vehicle-seek latch (Ext+0xB0), written by its scan and by script actions \
             64/67 (dispatcher 0x1003A110)",
        ),
    ];
    let src_root = src_root();
    let files = source_files(&src_root);
    let gated = test_gated_files(files);
    let production = || {
        files
            .iter()
            .filter(|file| file.production.is_some() && !gated.contains(&file.rel))
    };
    let mut structs: BTreeMap<String, Vec<Vec<FieldDecl>>> = BTreeMap::new();
    for file in production() {
        for (name, fields) in struct_definitions(&file.blanked) {
            structs.entry(name).or_default().push(fields);
        }
    }
    let mut handouts = Vec::new();
    let mut setters = Vec::new();
    let mut pins_used = BTreeSet::new();
    let pinned = |pins: &[(&str, &str, &str)], rel: &str, name: &str| {
        pins.iter()
            .any(|&(file, function, _)| file == rel && function == name)
    };
    for file in production().filter(|file| ENGINE.iter().any(|dir| file.rel.starts_with(dir))) {
        for item in fn_items(&file.blanked) {
            if !item.callable_outside {
                continue;
            }
            let open = mutable_targets(&item.ret).into_iter().find(|target| {
                let base = slot_base_type(target);
                !(base == "Self" && item.receiver_mut
                    || target.starts_with("dyn ")
                    || target.starts_with("impl ")
                    || ROOTS.iter().any(|&(_, root)| root == base)
                    || owner_type_verdict(&structs, target).is_ok())
            });
            if let Some(target) = open {
                if pinned(PINNED_HANDOUTS, &file.rel, &item.name) {
                    pins_used.insert(("handout", file.rel.clone(), item.name.clone()));
                } else {
                    handouts.push(format!(
                        "{}: {} -> {} (`{target}`)",
                        file.rel, item.name, item.ret
                    ));
                }
            }
            if item.plain_setter() {
                if pinned(PINNED_SETTERS, &file.rel, &item.name) {
                    pins_used.insert(("setter", file.rel.clone(), item.name.clone()));
                } else {
                    setters.push(format!("{}: {}", file.rel, item.name));
                }
            }
        }
    }
    assert!(
        handouts.is_empty() && setters.is_empty(),
        "mutable handouts past an owner: {handouts:#?}\nplain setters: {setters:#?}\n\
         Hand out the owner struct or a rule-named operation instead, or pin the \
         function here with its reason."
    );
    let stale: Vec<_> = PINNED_HANDOUTS
        .iter()
        .map(|&(file, function, _)| ("handout", file, function))
        .chain(
            PINNED_SETTERS
                .iter()
                .map(|&(file, function, _)| ("setter", file, function)),
        )
        .filter(|&(kind, file, function)| {
            !pins_used.contains(&(kind, file.to_string(), function.to_string()))
        })
        .collect();
    assert!(stale.is_empty(), "stale pinned entr(ies): {stale:?}");
}

#[test]
fn damage_fires_live_only_in_the_entity_store_column() {
    let files = source_files(src_root());
    let production = |rel: &str| -> &str {
        files
            .iter()
            .find(|file| file.rel == rel)
            .and_then(|file| file.production.as_deref())
            .unwrap_or_else(|| panic!("{rel} has no production source"))
    };
    assert!(
        !production("sim/game_entity_state.rs").contains("damage_fires"),
        "Attachments must not carry a damage_fires field; the store owns the column"
    );
    assert!(
        !production("sim/game_entity/attachments.rs").contains("damage_fires"),
        "GameEntity must not expose damage_fires accessors; use EntityStore::damage_fires*"
    );
    let stray: Vec<_> = files
        .iter()
        .filter(|file| file.rel != "sim/entity_store/damage_fires.rs")
        // This guard's own test name contains the scanned substring.
        .filter(|file| file.rel != "architecture_guards/mod.rs")
        .filter(|file| {
            file.production
                .as_deref()
                .is_some_and(|code| code.contains("fn damage_fires"))
        })
        .map(|file| file.rel.clone())
        .collect();
    assert!(
        stray.is_empty(),
        "damage_fires accessors live only in sim/entity_store/damage_fires.rs: {stray:?}"
    );
}

#[test]
fn handout_scan_reads_visibility_returns_and_setters() {
    let code = "pub struct Open { pub x: u8 }\n\
                pub(crate) struct Owned { x: u8 }\n\
                impl Owned {\n\
                    pub(crate) fn owned(&mut self) -> &mut Owned { self }\n\
                    pub fn open(&mut self) -> Option<&'_ mut Open> { None }\n\
                    fn private(&mut self) -> &mut Open { todo!() }\n\
                    pub const fn set_x(&mut self, value: u8) { self.x = value; }\n\
                    pub fn store(&mut self, value: u8) -> u8 { self.x = value; value }\n\
                    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, Open> { todo!() }\n\
                    pub fn fluent(&mut self) -> &mut Self { self }\n\
                }\n\
                impl std::ops::IndexMut<usize> for Owned {\n\
                    fn index_mut(&mut self, i: usize) -> &mut u8 { &mut self.x }\n\
                }\n\
                #[cfg(test)]\n\
                impl Owned { pub fn test_only(&mut self) -> &mut u8 { &mut self.x } }\n";
    let items = fn_items(code);
    let names: Vec<_> = items.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "owned",
            "open",
            "private",
            "set_x",
            "store",
            "iter_mut",
            "fluent",
            "index_mut"
        ]
    );
    let callable: Vec<_> = items.iter().map(|item| item.callable_outside).collect();
    assert_eq!(callable, [true, true, false, true, true, true, true, true]);
    assert_eq!(mutable_targets(&items[0].ret), ["Owned"]);
    assert_eq!(mutable_targets(&items[1].ret), ["Open"]);
    assert_eq!(mutable_targets(&items[5].ret), ["Open"]);
    assert_eq!(mutable_targets(&items[6].ret), ["Self"]);
    assert_eq!(mutable_targets(&items[7].ret), ["u8"]);
    assert_eq!(
        mutable_targets("impl Iterator<Item = (&K, &mut V)> + '_"),
        ["V"]
    );
    let setters: Vec<_> = items.iter().map(FnItem::plain_setter).collect();
    assert_eq!(
        setters,
        [false, false, false, true, false, false, false, false]
    );
    let gated_mod = "#[cfg(any(test, feature = \"x\"))]\nmod fixture;\nmod live;\n";
    assert_eq!(gated_module_names(gated_mod), ["fixture"]);
}

/// One `fn` item as the handout guard reads it.
struct FnItem {
    name: String,
    /// Non-private, or a method of a trait or trait impl.
    callable_outside: bool,
    /// The first parameter is `&mut self`.
    receiver_mut: bool,
    params: String,
    /// The return type, empty for `()`.
    ret: String,
    body: Option<String>,
}

impl FnItem {
    /// `&mut self` and one more parameter, and a body that only stores that
    /// parameter in a field path of `self`.
    fn plain_setter(&self) -> bool {
        if self.name != "set" && !self.name.starts_with("set_") {
            return false;
        }
        let params = split_top_level(&self.params);
        let params: Vec<&str> = params
            .iter()
            .map(|part| part.trim())
            .filter(|part| !part.is_empty())
            .collect();
        let (true, [_, value], Some(body)) = (self.receiver_mut, params.as_slice(), &self.body)
        else {
            return false;
        };
        let Some((value, _)) = value.split_once(':') else {
            return false;
        };
        let value = value.trim().trim_start_matches("mut ").trim();
        let statement = body.trim().trim_end_matches(';').trim();
        let Some((lhs, rhs)) = statement.split_once('=') else {
            return false;
        };
        let path = lhs.trim();
        !rhs.starts_with('=')
            && !path.ends_with(['+', '-', '*', '/', '|', '&', '^', '!', '<', '>'])
            && rhs.trim() == value
            && path.strip_prefix("self.").is_some_and(|fields| {
                !fields.is_empty()
                    && fields
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
            })
    }
}

/// Every `fn` item in blanked `code` outside test-gated items.
fn fn_items(code: &str) -> Vec<FnItem> {
    let bytes = code.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let gated = cfg_test_items(code);
    let trait_blocks = trait_blocks(code);
    let mut out = Vec::new();
    for (at, _) in code.match_indices("fn") {
        let end = at + 2;
        if (at > 0 && is_ident(bytes[at - 1]))
            || !bytes.get(end).is_some_and(u8::is_ascii_whitespace)
            || gated.iter().any(|&(start, stop)| start <= at && at < stop)
        {
            continue;
        }
        let name_start = end + code[end..].len() - code[end..].trim_start().len();
        let name_len = code[name_start..]
            .bytes()
            .take_while(|&b| is_ident(b))
            .count();
        if name_len == 0 {
            continue;
        }
        let name = &code[name_start..name_start + name_len];
        let mut k = name_start + name_len;
        k += code[k..].len() - code[k..].trim_start().len();
        if code[k..].starts_with('<') {
            let Some(close) = closing(code, k, b'<', b'>') else {
                continue;
            };
            k = close + 1;
            k += code[k..].len() - code[k..].trim_start().len();
        }
        if !code[k..].starts_with('(') {
            continue;
        }
        let Some(params_end) = closing(code, k, b'(', b')') else {
            continue;
        };
        let params = &code[k + 1..params_end];
        // The signature ends at the first `{` or `;` outside brackets.
        let mut depth = 0i32;
        let mut prev = 0u8;
        let mut tail_end = None;
        for (offset, b) in code[params_end + 1..].bytes().enumerate() {
            match b {
                b'(' | b'[' | b'<' => depth += 1,
                b'>' if prev == b'-' => {}
                b')' | b']' | b'>' => depth -= 1,
                b'{' | b';' if depth == 0 => {
                    tail_end = Some(params_end + 1 + offset);
                    break;
                }
                _ => {}
            }
            prev = b;
        }
        let Some(tail_end) = tail_end else {
            continue;
        };
        let tail = code[params_end + 1..tail_end].trim();
        let ret = tail.strip_prefix("->").map_or("", |ret| {
            let ret = ret.trim();
            ret.match_indices("where")
                .find(|&(at, _)| {
                    (at == 0 || !is_ident(ret.as_bytes()[at - 1]))
                        && !ret.as_bytes().get(at + 5).is_some_and(|&b| is_ident(b))
                })
                .map_or(ret, |(at, _)| ret[..at].trim())
        });
        let body = (bytes[tail_end] == b'{')
            .then(|| closing(code, tail_end, b'{', b'}'))
            .flatten()
            .map(|close| code[tail_end + 1..close].to_string());
        let first = params.split(',').next().unwrap_or("").trim();
        let receiver_mut = first.starts_with('&')
            && first.ends_with("self")
            && first
                .split_whitespace()
                .any(|word| word == "mut" || word.ends_with("mut"));
        let in_trait = trait_blocks
            .iter()
            .any(|&(start, stop)| start < at && at < stop);
        out.push(FnItem {
            name: name.to_string(),
            callable_outside: in_trait || visibility_precedes(code, at),
            receiver_mut,
            params: params.to_string(),
            ret: ret.split_whitespace().collect::<Vec<_>>().join(" "),
            body,
        });
    }
    out
}

/// Whether a `pub` or `pub(..)` visibility opens the item whose `fn` keyword
/// is at `at`, past `const`, `async`, `unsafe` and `extern` qualifiers.
fn visibility_precedes(code: &str, at: usize) -> bool {
    let mut head = code[..at].trim_end();
    loop {
        let stripped = ["const", "async", "unsafe", "extern"]
            .iter()
            .find_map(|keyword| {
                head.strip_suffix(keyword)
                    .filter(|rest| rest.is_empty() || rest.ends_with(|c: char| c.is_whitespace()))
            });
        match stripped {
            Some(rest) => head = rest.trim_end(),
            None => break,
        }
    }
    let ident_end = |rest: &str| !rest.ends_with(|c: char| c.is_alphanumeric() || c == '_');
    if let Some(rest) = head.strip_suffix("pub") {
        return ident_end(rest);
    }
    if head.ends_with(')') {
        if let Some(open) = head.rfind('(') {
            if let Some(rest) = head[..open].trim_end().strip_suffix("pub") {
                return ident_end(rest);
            }
        }
    }
    false
}

/// Byte ranges of `trait` definitions and `impl .. for ..` blocks in blanked
/// `code`, whose methods any holder of the type can call.
fn trait_blocks(code: &str) -> Vec<(usize, usize)> {
    let bytes = code.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut blocks = Vec::new();
    for keyword in ["impl", "trait"] {
        for (at, _) in code.match_indices(keyword) {
            let end = at + keyword.len();
            if (at > 0 && is_ident(bytes[at - 1]))
                || !bytes
                    .get(end)
                    .is_some_and(|&b| b.is_ascii_whitespace() || b == b'<')
            {
                continue;
            }
            // The header runs to the first `{` or `;` outside generics. An
            // `impl Trait` type in a signature closes an enclosing bracket
            // first and is not a block.
            let mut depth = 0i32;
            let mut prev = 0u8;
            let mut open = None;
            for (offset, b) in code[end..].bytes().enumerate() {
                match b {
                    b'(' | b'[' | b'<' => depth += 1,
                    b'>' if prev == b'-' => {}
                    b')' | b']' | b'>' => {
                        depth -= 1;
                        if depth < 0 {
                            break;
                        }
                    }
                    b'{' | b';' if depth == 0 => {
                        open = (b == b'{').then_some(end + offset);
                        break;
                    }
                    _ => {}
                }
                prev = b;
            }
            let Some(open) = open else {
                continue;
            };
            let header = &code[end..open];
            let trait_impl =
                keyword == "trait" || header.split_whitespace().any(|word| word == "for");
            if trait_impl {
                if let Some(close) = closing(code, open, b'{', b'}') {
                    blocks.push((open, close));
                }
            }
        }
    }
    blocks
}

/// The type of each mutable borrow a return type hands out: `&mut T` and
/// `&'a mut T`, and the items of `IterMut`-style adapters and `RefMut`.
fn mutable_targets(ret: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (at, _) in ret.match_indices('&') {
        let mut rest = ret[at + 1..].trim_start();
        if let Some(lifetime) = rest.strip_prefix('\'') {
            let len = lifetime
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            rest = lifetime[len..].trim_start();
        }
        let Some(after) = rest.strip_prefix("mut") else {
            continue;
        };
        if after.starts_with(|c: char| c.is_whitespace()) {
            out.push(leading_type(after.trim_start()).to_string());
        }
    }
    for adapter in [
        "IterMut<",
        "ValuesMut<",
        "RangeMut<",
        "ChunksMut<",
        "ChunksExactMut<",
        "RefMut<",
    ] {
        for (at, _) in ret.match_indices(adapter) {
            let open = at + adapter.len() - 1;
            let Some(close) = closing(ret, open, b'<', b'>') else {
                continue;
            };
            if let Some(item) = split_top_level(&ret[open + 1..close])
                .into_iter()
                .map(str::trim)
                .filter(|arg| !arg.starts_with('\''))
                .last()
            {
                out.push(item.to_string());
            }
        }
    }
    out
}

/// The type expression at the start of `text`: up to a `,`, `>`, `)`, `]`
/// or ` +` outside brackets.
fn leading_type(text: &str) -> &str {
    let mut depth = 0i32;
    let mut prev = 0u8;
    for (at, b) in text.bytes().enumerate() {
        match b {
            b'(' | b'[' | b'<' => depth += 1,
            b'>' if prev == b'-' => {}
            b')' | b']' | b'>' if depth == 0 => return text[..at].trim(),
            b')' | b']' | b'>' => depth -= 1,
            b',' | b'+' if depth == 0 => return text[..at].trim(),
            _ => {}
        }
        prev = b;
    }
    text.trim()
}

/// The index of the byte closing the bracket that opens at `open`.
fn closing(text: &str, open: usize, open_byte: u8, close_byte: u8) -> Option<usize> {
    let mut depth = 0i32;
    let mut prev = 0u8;
    for (offset, b) in text[open..].bytes().enumerate() {
        if b == open_byte {
            depth += 1;
        } else if b == close_byte && !(close_byte == b'>' && prev == b'-') {
            depth -= 1;
            if depth == 0 {
                return Some(open + offset);
            }
        }
        prev = b;
    }
    None
}

/// A `#[cfg(test)]` `mod` declaration: optional explicit `#[path = "..."]`
/// target plus the module name.
struct GatedModDecl {
    path: Option<String>,
    name: String,
}

/// Extract `#[path = "..."]` from a raw source slice of one `mod` item.
fn extract_path_attr(raw_item: &str) -> Option<String> {
    let mut rest = raw_item;
    while let Some(pos) = rest.find("#[") {
        let after = rest[pos + 2..].trim_start();
        if let Some(after_path) = after.strip_prefix("path") {
            let after_path = after_path.trim_start();
            if let Some(after_eq) = after_path.strip_prefix('=') {
                let after_eq = after_eq.trim_start();
                if let Some(after_quote) = after_eq.strip_prefix('"')
                    && let Some(end_quote) = after_quote.find('"')
                {
                    return Some(after_quote[..end_quote].replace('\\', "/"));
                }
            }
        }
        rest = &rest[pos + 2..];
    }
    None
}

/// Modules declared by a `mod name;` item gated on tests in blanked `code`.
fn gated_module_names(code: &str) -> Vec<String> {
    gated_module_decls(code, code)
        .into_iter()
        .map(|decl| decl.name)
        .collect()
}

/// Modules declared by a `mod name;` item gated on tests in `source`/`blanked`.
fn gated_module_decls(source: &str, blanked: &str) -> Vec<GatedModDecl> {
    cfg_test_items(blanked)
        .into_iter()
        .filter_map(|(start, stop)| {
            let end = stop.min(blanked.len() - 1);
            let item = blanked[start..=end].trim_end();
            let item = item.strip_suffix(';')?;
            // Skip past all attributes (e.g. `#[cfg(all(test, tests_sim_ext_modules))]`)
            // so identifiers containing `"mod"` inside attributes cannot hijack the split.
            let body = item.rsplit_once(']').map_or(item, |(_, tail)| tail);
            let mut tokens = body.split_whitespace();
            let mut name = None;
            while let Some(tok) = tokens.next() {
                if tok == "mod" {
                    name = tokens.next();
                    break;
                }
            }
            let name = name?;
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return None;
            }
            let raw = source.get(start..=stop.min(source.len().saturating_sub(1)))?;
            Some(GatedModDecl {
                path: extract_path_attr(raw),
                name: name.to_string(),
            })
        })
        .collect()
}

/// Join a relative path against a `/` directory prefix, collapsing `.` and `..`.
fn join_rel_path(dir: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = if dir.is_empty() {
        Vec::new()
    } else {
        dir.split('/').filter(|p| !p.is_empty()).collect()
    };
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Files of modules declared under a test gate, with their submodules: a
/// `#[cfg(test)] mod x;` makes `x.rs` and everything under `x/` test code, and
/// `#[cfg(test)] #[path = "..."] mod x;` gates the target file and its submodule
/// directory (including `#[path = "mod.rs"]` in split crate roots like
/// `architecture_guards/lib.rs`).
fn test_gated_files(files: &[SourceFile]) -> BTreeSet<String> {
    let mut gated_dirs = Vec::new();
    let mut gated = BTreeSet::new();
    for file in files {
        let decls = gated_module_decls(&file.source, &file.blanked);
        if decls.is_empty() {
            continue;
        }
        let stem = file.rel.strip_suffix(".rs").unwrap_or(&file.rel);
        let dir = if ["mod", "lib", "main"]
            .iter()
            .any(|root| stem == *root || stem.ends_with(&format!("/{root}")))
        {
            stem.rsplit_once('/').map_or("", |(dir, _)| dir).to_string()
        } else {
            stem.to_string()
        };
        let parent_dir = file.rel.rsplit_once('/').map_or("", |(d, _)| d);
        for decl in decls {
            if let Some(explicit) = decl.path {
                // Rust resolves `#[path = "..."]` on a `mod` item in a non-root
                // file relative to the parent file's directory (or the crate/mod
                // directory for `lib.rs`/`mod.rs`/`main.rs`, which is identical).
                let target = join_rel_path(parent_dir, &explicit);
                gated.insert(target.clone());
                if let Some(mod_dir) = target.strip_suffix("/mod.rs") {
                    gated_dirs.push(format!("{mod_dir}/"));
                } else if target == "mod.rs" {
                    // Unlikely at src/mod.rs, do not gate all of src/.
                } else if let Some(stem) = target.strip_suffix(".rs") {
                    gated_dirs.push(format!("{stem}/"));
                }
            } else {
                let base = if dir.is_empty() {
                    decl.name
                } else {
                    format!("{dir}/{}", decl.name)
                };
                gated.insert(format!("{base}.rs"));
                gated.insert(format!("{base}/mod.rs"));
                gated_dirs.push(format!("{base}/"));
            }
        }
    }
    for file in files {
        if gated_dirs
            .iter()
            .any(|dir| file.rel.starts_with(dir.as_str()))
        {
            gated.insert(file.rel.clone());
        }
    }
    gated
}

#[test]
fn test_gated_files_excludes_architecture_guards_crate_and_path_modules() {
    let gated = test_gated_files(source_files(&src_root()));
    assert!(
        gated.contains("architecture_guards/mod.rs"),
        "split architecture_guards/mod.rs must remain test-gated"
    );
    assert!(
        gated.contains("architecture_guards/client_layers.rs"),
        "split architecture_guards submodules must remain test-gated"
    );
    assert!(
        gated.contains("architecture_guards/shared_state.rs"),
        "split architecture_guards/shared_state.rs must remain test-gated"
    );
    assert!(
        gated.contains("sim/scenario_tests/world/ice_tests.rs"),
        "a module under a multiline test cfg (`sim::scenario_tests`) must remain test-gated"
    );
}

/// The crates above `vera20k-sim` reach the world through its owner API
/// (getters, operations, and `*_for_test` hooks behind `test-support`), never
/// through its fields. So no field of `Simulation`, `ObjectSubstrate` or
/// `WorldMap` is `pub`, and no simulation crate opens a field as
/// `#[doc(hidden)] pub` for another crate to reach in, however the attribute
/// is written (`doc(hidden, ..)`, inside `cfg_attr`, on the field's line or
/// across lines).
#[test]
fn simulation_fields_stay_behind_the_owner_api() {
    let files = source_files(&src_root());
    let mut violations = Vec::new();
    for (rel, owner) in [
        ("sim/world/mod.rs", "Simulation"),
        ("sim/world/substrate.rs", "ObjectSubstrate"),
        ("sim/world/world_map.rs", "WorldMap"),
    ] {
        let file = files
            .iter()
            .find(|f| f.rel == rel)
            .unwrap_or_else(|| panic!("{rel} exists"));
        let fields: Vec<_> = attributed_struct_fields(&file.blanked)
            .into_iter()
            .filter(|field| field.owner == owner)
            .collect();
        assert!(
            fields.len() > 5,
            "failed to parse {owner}'s fields ({})",
            fields.len()
        );
        for field in fields {
            if field.decl.starts_with("pub ") {
                violations.push(format!("{rel}:{}: {owner}.{}", field.line, field.decl));
            }
        }
    }
    for file in files.iter().filter(|f| f.rel.starts_with("sim/")) {
        for field in attributed_struct_fields(&file.blanked) {
            let hidden = field.attrs.iter().any(|attr| {
                attr.split_whitespace()
                    .collect::<String>()
                    .contains("doc(hidden")
            });
            if hidden && field.decl.starts_with("pub ") {
                violations.push(format!(
                    "{}:{}: {}.{}",
                    file.rel, field.line, field.owner, field.decl
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "a simulation field is opened to other crates; give them a getter, an owner \
         operation or a test-support `*_for_test` hook instead:\n{}",
        violations.join("\n")
    );
}

/// A named field of a `struct Name { .. }`: its struct, the line its
/// declaration starts on, its attributes and the declaration itself
/// (`pub(crate) name: Type`, whitespace collapsed).
struct AttributedField {
    owner: String,
    line: usize,
    attrs: Vec<String>,
    decl: String,
}

/// Every named field of every braced struct in comment- and literal-blanked
/// source, split at the body's top-level commas, so attributes on the field's
/// line, across lines or around commas are all read as attributes.
fn attributed_struct_fields(text: &str) -> Vec<AttributedField> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut search = 0;
    while let Some(found) = text[search..].find("struct ") {
        let at = search + found;
        search = at + "struct ".len();
        if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_') {
            continue;
        }
        let rest = &text[search..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if name.is_empty() {
            continue;
        }
        // The body opens at the first `{` ahead of any `;` or `(`: tuple and
        // unit structs have no named fields.
        let after = &rest[name.len()..];
        let Some(open_at) = after.find(['{', ';', '(']) else {
            continue;
        };
        if after.as_bytes()[open_at] != b'{' {
            continue;
        }
        let open = search + name.len() + open_at;
        let mut depth = 0i32;
        let mut entry_start = open + 1;
        let mut entries = Vec::new();
        let mut i = open;
        while i < bytes.len() {
            match bytes[i] {
                b'{' | b'(' | b'[' | b'<' => depth += 1,
                b'>' if i > 0 && bytes[i - 1] == b'-' => {}
                b'}' | b')' | b']' | b'>' => {
                    depth -= 1;
                    if depth == 0 {
                        if bytes[i] == b'}' {
                            entries.push((entry_start, i));
                        }
                        break;
                    }
                }
                b',' if depth == 1 => {
                    entries.push((entry_start, i));
                    entry_start = i + 1;
                }
                _ => {}
            }
            i += 1;
        }
        for (from, to) in entries {
            let mut entry = &text[from..to];
            let mut offset = from;
            let mut attrs = Vec::new();
            loop {
                let trimmed = entry.trim_start();
                offset += entry.len() - trimmed.len();
                entry = trimmed;
                if !entry.starts_with("#[") {
                    break;
                }
                let mut level = 0i32;
                let mut close = None;
                for (k, b) in entry.bytes().enumerate() {
                    match b {
                        b'[' => level += 1,
                        b']' => {
                            level -= 1;
                            if level == 0 {
                                close = Some(k);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let Some(close) = close else {
                    break;
                };
                attrs.push(entry[..=close].to_owned());
                offset += close + 1;
                entry = &entry[close + 1..];
            }
            let decl = entry.split_whitespace().collect::<Vec<_>>().join(" ");
            if decl.is_empty() || !decl.contains(':') {
                continue;
            }
            out.push(AttributedField {
                owner: name.clone(),
                line: text[..offset].matches('\n').count() + 1,
                attrs,
                decl,
            });
        }
    }
    out
}

#[test]
fn attributed_struct_fields_reads_every_attribute_layout() {
    let text = "pub struct Owner<'a> {\n    #[doc(hidden)] pub one: u8,\n    #[serde(\n        default\n    )]\n    #[cfg_attr(test, doc(hidden))]\n    pub two: BTreeMap<u8, Vec<u8>>,\n    #[doc(hidden, inline)]\n    pub(crate) three: fn(u8) -> u8,\n    four: &'a str,\n}\nstruct Tuple(u8);\n";
    let fields = attributed_struct_fields(text);
    let summary: Vec<_> = fields
        .iter()
        .map(|field| {
            (
                field.owner.as_str(),
                field.line,
                field.attrs.len(),
                field.decl.as_str(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("Owner", 2, 1, "pub one: u8"),
            ("Owner", 7, 2, "pub two: BTreeMap<u8, Vec<u8>>"),
            ("Owner", 9, 1, "pub(crate) three: fn(u8) -> u8"),
            ("Owner", 10, 0, "four: &'a str"),
        ]
    );
}

// Shared-state, worker-pool and Deref guards.
mod shared_state;

// Panic guards for the readers of outside data.
mod outside_data;

// Ratchets that keep the client's ownership from getting worse while it is untangled.
mod client_owners;

// The client's layers, and a ratchet that keeps its code from naming a layer above its own.
mod client_layers;

// Deterministic ECS hot-column ownership and narrow-component parallel phase guards.
mod ecs_ownership;

// A ratchet that keeps combat and damage code on the owners it uses.
mod combat_world;

/// Production readers call these two world re-exports directly. A test-only
/// cfg on the re-export makes non-test builds unresolved; keep the guard
/// alongside the other source-level ownership invariants.
#[test]
fn world_reexports_used_by_production_are_not_cfg_test_gated() {
    let path = src_root().join("sim/world/mod.rs");
    let source = fs::read_to_string(&path).expect("read src/sim/world/mod.rs");
    let lines: Vec<&str> = source.lines().collect();
    for needle in [
        "pub fn order_actor_admits(",
        "use world_spawn::can_undeploy_building_runtime;",
    ] {
        let idx = lines
            .iter()
            .position(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("missing world re-export {needle}"));
        assert!(
            idx > 0,
            "world re-export must stay in the production module"
        );
        let mut at = idx;
        while at > 0 {
            at -= 1;
            let line = lines[at].trim();
            if line.is_empty() || line.starts_with("//") {
                continue;
            }
            if line.starts_with("#[") {
                assert!(
                    !(line.starts_with("#[cfg") && line.contains("test")),
                    "{needle} is production-used and must not be cfg(test)-gated (line {})",
                    at + 1
                );
                continue;
            }
            break;
        }
    }
}
