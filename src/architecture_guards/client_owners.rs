//! Ratchets for the client's owners while `AppState`'s catch-all owners are
//! replaced by owners by responsibility (navigation, each shell page and
//! in-game menu, the network services, the match session, in-game input,
//! presentation, and leaf owners such as platform, audio and settings).
//! Each pins today's state exactly: what grows fails with what to do
//! instead, and what shrinks fails until its pin comes down, so the pins
//! only tighten. Chains that run side by side move the same counts, so each
//! failure prints the exact lines to paste. The end state each one tightens
//! toward:
//!
//! - [`app_state_takers_are_pinned_per_file`]: only the entry points take
//!   the whole client: the frame loop, the window-event handler and its
//!   routing by screen, and the steps that rebuild several owners at once
//!   (starting, leaving or restoring a match, loading a save, a shell route
//!   change that tears one page down and builds the next, and the deferred
//!   continuations the frame loop runs). Every other function takes the
//!   owners or parts it uses. Later chains replace the per-file counts with
//!   those entry points by name, each with its reason.
//! - [`client_cells_are_pinned_per_file_with_a_reason`]: a `RefCell`,
//!   `Cell`, `OnceCell`, `LazyCell`, `UnsafeCell` or `thread_local!` stays
//!   only for a stated reason, and [`CELLS_TO_REMOVE`], the cells that only
//!   get around a shared borrow of their owner or keep state out of it, is
//!   empty.
//! - [`client_owner_slots_are_owner_types_or_pinned_open`]: every
//!   non-private slot of the client's owner structs is an owner itself, its
//!   fields private and its state changed through its operations, and
//!   [`OPEN_SLOTS`] is empty.
//!
//! The scans read the client crate's (`vera20k`) production text: test items
//! are stripped as the other scans strip them ([`strip_test_items`]), and
//! items gated otherwise (the browser, a platform, a tool feature) stay,
//! since some build compiles them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::shared_state::std_cell_uses;
use super::{
    ENGINE, FieldDecl, FnSpan, blank_comments_and_literals, closing, count_identifier, fn_at,
    ident_before, impl_blocks, is_ident_byte, owner_type_verdict, production_files_in,
    slot_base_type, source_files, strip_test_items, struct_definitions, test_gated_files,
    trait_blocks, visibility_precedes,
};

/// The client crate's (`vera20k`) sources under `src/`.
const CLIENT: &[&str] = &[
    "app/",
    "asset_tools/",
    "audio/",
    "bin/asset.rs",
    "bin/extract-ini.rs",
    "bin/subtitle-preview.rs",
    "bin/telemetry-serve.rs",
    "entry.rs",
    "i18n/",
    "lib.rs",
    "main.rs",
    "render/",
    "subtitle_preview.rs",
    "touch_hud.rs",
    "ui/",
    "web.rs",
    "web/",
];

/// Sources under `src/` outside the client and [`ENGINE`]: vera20k-core's
/// other files (its tool binaries, the headless scenario's parts and test
/// fixtures), the build scripts and these guards.
const OTHER_SOURCES: &[&str] = &[
    "architecture_guards",
    "bin/lan-fault-proxy.rs",
    "bin/parity-digest.rs",
    "bin/sim-bench.rs",
    "bin/sim_bench_isolation.rs",
    "bin/sim_bench_match.rs",
    "bin/snapshot-layout.rs",
    "core_build.rs",
    "headless_scenario/",
    "ice_build.rs",
    "test_fixture.rs",
    "test_group_cfgs.rs",
];

/// (path from `src/`, production text) of the client's production files.
/// Fails when a source file is in no listed root, so a new client module
/// cannot fall outside the scans.
fn client_files() -> Vec<(&'static str, &'static str)> {
    let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let unlisted: Vec<&str> = source_files(&src_root)
        .iter()
        .map(|file| file.rel.as_str())
        .filter(|rel| {
            ![CLIENT, ENGINE, OTHER_SOURCES]
                .iter()
                .any(|roots| roots.iter().any(|root| rel.starts_with(root)))
        })
        .collect();
    assert!(
        unlisted.is_empty(),
        "source files in no listed root: {unlisted:#?}\nAdd a new root of the client \
         crate (`vera20k`) to CLIENT in src/architecture_guards/client_owners.rs, and \
         any other to OTHER_SOURCES there."
    );
    production_files_in(CLIENT)
}

/// Functions that take the whole client, by file, pinned exactly: a
/// production `fn` takes `AppState` when its generics, parameters or
/// `where` clause name it, a type alias or `use .. as` rename of it, or a
/// type that holds it (`App`, the browser's `PacedApp`, the finished
/// initialization step), or when it is a method of one of those, which
/// reaches it through `self`. A callback's signature does not count (the
/// frame loop hands a continuation the state later), nor does a return type.
#[test]
fn app_state_takers_are_pinned_per_file() {
    let files = client_files();
    let names = standing_names(&files, &["AppState"], true);
    let mut found: BTreeMap<&str, (&str, Vec<(&str, usize)>)> = BTreeMap::new();
    for &(file, code) in &files {
        let visible: Vec<&str> = visible(&names, file)
            .into_iter()
            .map(|stand| stand.name.as_str())
            .collect();
        let takers = app_state_takers(code, &visible);
        if !takers.is_empty() {
            found.insert(file, (code, takers));
        }
    }
    assert_sorted(
        APP_STATE_TAKERS.iter().map(|&(file, _)| file),
        "APP_STATE_TAKERS",
    );
    let pinned: BTreeMap<&str, usize> = APP_STATE_TAKERS.iter().copied().collect();
    let files: BTreeSet<&str> = found.keys().chain(pinned.keys()).copied().collect();
    let mut changes = Vec::new();
    let mut lines = Vec::new();
    for file in files {
        let pin = pinned.get(file).copied().unwrap_or(0);
        let (count, list) = found
            .get(file)
            .map_or((0, String::new()), |(code, takers)| {
                let list: Vec<String> = takers
                    .iter()
                    .map(|&(name, at)| format!("{name}:{}", line_of(code, at)))
                    .collect();
                (takers.len(), list.join(", "))
            });
        if count == pin {
            continue;
        }
        changes.push(format!("{file}: {pin} -> {count} [{list}]"));
        lines.push(if count == 0 {
            format!("delete (\"{file}\", {pin}),")
        } else {
            format!("    (\"{file}\", {count}),")
        });
    }
    let standing: Vec<String> = names
        .iter()
        .map(|stand| match stand.file {
            Some(file) => format!("{} (in {file})", stand.name),
            None => stand.name.clone(),
        })
        .collect();
    assert!(
        changes.is_empty(),
        "functions that take AppState, through {standing:?}, by file \
         (pinned -> found [name:line]):\n{}\n\
         More: a new function takes the whole client. Take the owners or parts it uses \
         instead, and return what must happen higher up as data for its caller to apply. \
         Only an entry point named in the module doc of \
         src/architecture_guards/client_owners.rs may take it.\n\
         Fewer: lower the pin, so the ratchet keeps them out.\n\
         Lines for APP_STATE_TAKERS (sorted by file):\n{}",
        changes.join("\n"),
        lines.join("\n")
    );
}

/// Each client file's count of functions that take AppState.
#[rustfmt::skip]
const APP_STATE_TAKERS: &[(&str, usize)] = &[
    ("app/browser_lifecycle.rs", 2),
    ("app/campaign_defeat.rs", 3),
    ("app/campaign_victory.rs", 1),
    ("app/cncnet.rs", 8),
    ("app/cooperative_round.rs", 10),
    ("app/debug_tools.rs", 5),
    ("app/diagnostics/replay_video/session.rs", 2),
    ("app/diagnostics/shell_capture.rs", 1),
    ("app/diagnostics/shell_capture/movies.rs", 8),
    ("app/diagnostics/shell_capture/movies/abort_return.rs", 3),
    ("app/diagnostics/shell_capture/movies/campaign_restart.rs", 3),
    ("app/diagnostics/shell_capture/movies/lan.rs", 20),
    ("app/diagnostics/shell_capture/movies/lan/live.rs", 10),
    ("app/diagnostics/shell_capture/movies/lan/live/battle.rs", 24),
    ("app/diagnostics/shell_capture/movies/lan/live/cooperative.rs", 3),
    ("app/diagnostics/shell_capture/movies/lan/live/failure.rs", 1),
    ("app/diagnostics/shell_capture/movies/lan/live/latency.rs", 2),
    ("app/diagnostics/shell_capture/movies/lan/live/mass.rs", 1),
    ("app/diagnostics/shell_capture/movies/lan/live/online.rs", 5),
    ("app/diagnostics/shell_capture/movies/lan/live/online/watch.rs", 3),
    ("app/diagnostics/shell_capture/movies/lan/live/profile.rs", 2),
    ("app/diagnostics/shell_capture/movies/opening.rs", 7),
    ("app/diagnostics/shell_capture/movies/wol.rs", 13),
    ("app/diagnostics/shell_capture/movies/wol/buddies.rs", 6),
    ("app/diagnostics/shell_capture/movies/wol/driver.rs", 1),
    ("app/diagnostics/shell_capture/movies/wol/lobby.rs", 9),
    ("app/diagnostics/shell_capture/movies/wol/my_info.rs", 4),
    ("app/diagnostics/shell_capture/movies/wol/options.rs", 6),
    ("app/diagnostics/shell_capture/movies/wol/pages.rs", 8),
    ("app/diagnostics/shell_capture/movies/wol/quick_match.rs", 9),
    ("app/diagnostics/shell_capture/movies/wol/test_service.rs", 4),
    ("app/diagnostics/shell_capture/score.rs", 5),
    ("app/diagnostics/shell_capture/skirmish.rs", 13),
    ("app/diagnostics/tactical_capture/map_observation/drive.rs", 2),
    ("app/diagnostics/tactical_capture/map_observation/input.rs", 1),
    ("app/diagnostics/tactical_capture/map_observation/profile.rs", 1),
    ("app/diagnostics/tactical_capture/session.rs", 4),
    ("app/frame.rs", 5),
    ("app/frontend/skirmish_shell_render.rs", 3),
    ("app/frontend/status_screen.rs", 2),
    ("app/graphics_lost.rs", 2),
    ("app/graphics_recovery.rs", 7),
    ("app/handler.rs", 23),
    ("app/headless.rs", 1),
    ("app/hidden_run.rs", 2),
    ("app/in_game.rs", 8),
    ("app/initialize.rs", 1),
    ("app/input/chat.rs", 12),
    ("app/input/chrome_input.rs", 2),
    ("app/input/coop_score.rs", 3),
    ("app/input/dispatch.rs", 3),
    ("app/input/dispatch/dev_tools.rs", 1),
    ("app/input/dispatch/hotkey_dispatch.rs", 4),
    ("app/input/ime.rs", 14),
    ("app/input/keyboard.rs", 11),
    ("app/input/messages.rs", 5),
    ("app/input/multiplayer_setup.rs", 7),
    ("app/lan_service.rs", 6),
    ("app/lan_service/cooperative.rs", 3),
    ("app/lan_service/lobby.rs", 3),
    ("app/lan_service/maps.rs", 6),
    ("app/lan_service/options.rs", 5),
    ("app/lan_service/setup_room.rs", 3),
    ("app/loading/pump.rs", 12),
    ("app/loading/transitions.rs", 2),
    ("app/map_picture/session.rs", 1),
    ("app/match_runtime/narrative_sync.rs", 3),
    ("app/match_runtime/restore.rs", 1),
    ("app/match_runtime/scenario_pause.rs", 1),
    ("app/match_runtime/sim_tick.rs", 14),
    ("app/match_runtime/stage_result.rs", 5),
    ("app/mobile_hud.rs", 23),
    ("app/mod.rs", 6),
    ("app/network_goodbye.rs", 3),
    ("app/persistence/commands.rs", 3),
    ("app/presentation/instances/hd_units.rs", 1),
    ("app/presentation/instances/model_units.rs", 1),
    ("app/presentation/layout_parts.rs", 2),
    ("app/presentation/render/mod.rs", 2),
    ("app/shell_campaign.rs", 6),
    ("app/shell_lan.rs", 8),
    ("app/shell_load_saved_game.rs", 5),
    ("app/shell_main_menu.rs", 24),
    ("app/shell_menu.rs", 2),
    ("app/shell_mods.rs", 4),
    ("app/shell_movies_credits.rs", 4),
    ("app/shell_network_setup.rs", 7),
    ("app/shell_network_setup/actions.rs", 3),
    ("app/shell_network_setup/service.rs", 5),
    ("app/shell_network_setup/wol.rs", 14),
    ("app/shell_saved_games.rs", 11),
    ("app/shell_skirmish.rs", 12),
    ("app/shell_skirmish_setups.rs", 1),
    ("app/shell_wol.rs", 18),
    ("app/shell_wol/buddy.rs", 4),
    ("app/shell_wol/live_service.rs", 3),
    ("app/shell_wol/live_service/events.rs", 1),
    ("app/shell_wol/live_service/match_start.rs", 7),
    ("app/shell_wol/live_service/requests.rs", 5),
    ("app/shell_wol/live_service/responses.rs", 1),
    ("app/shell_wol/lobby.rs", 17),
    ("app/shell_wol/lobby/create.rs", 1),
    ("app/shell_wol/lobby/events.rs", 3),
    ("app/shell_wol/lobby/input.rs", 6),
    ("app/shell_wol/lobby/join.rs", 5),
    ("app/shell_wol/lobby/runners.rs", 1),
    ("app/shell_wol/lobby/visit.rs", 1),
    ("app/shell_wol/login.rs", 1),
    ("app/shell_wol/my_info.rs", 1),
    ("app/shell_wol/options.rs", 4),
    ("app/shell_wol/persona.rs", 2),
    ("app/shell_wol/quick_match.rs", 12),
    ("app/shell_wol/service.rs", 16),
    ("app/shell_wol/test_service.rs", 11),
    ("app/ui_modules/local.rs", 2),
    ("app/ui_modules/mod.rs", 14),
    ("app/ui_modules/paint.rs", 1),
    ("app/updater/mod.rs", 2),
    ("web.rs", 1),
    ("web/loop_wake.rs", 12),
];

/// The cell kinds the client keeps only with a reason.
const CELL_KINDS: [&str; 6] = [
    "Cell",
    "LazyCell",
    "OnceCell",
    "RefCell",
    "UnsafeCell",
    "thread_local",
];

/// Uses of the cell kinds in the client, by file, pinned exactly with a
/// reason: every mention of `RefCell`, `std::cell::Cell`, `OnceCell`,
/// `LazyCell`, `UnsafeCell` or `thread_local!`, under any path, and of a
/// type alias or `use .. as` rename of one.
#[test]
fn client_cells_are_pinned_per_file_with_a_reason() {
    let files = client_files();
    let names = standing_names(&files, &CELL_KINDS, false);
    let mut found: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
    for &(file, code) in &files {
        let uses = cell_uses(code, &visible(&names, file));
        if !uses.is_empty() {
            found.insert(file, uses);
        }
    }
    let lists = [
        ("KEPT_CELLS", KEPT_CELLS),
        ("CELLS_TO_REMOVE", CELLS_TO_REMOVE),
    ];
    let mut pinned: BTreeMap<&str, (usize, &Why, &str)> = BTreeMap::new();
    for (list, pins) in lists {
        assert_sorted(pins.iter().map(|&(file, _, _)| file), list);
        for (file, count, why) in pins {
            let earlier = pinned.insert(*file, (*count, why, list));
            assert!(earlier.is_none(), "{file} is pinned twice: keep one line");
        }
    }
    let files: BTreeSet<&str> = found.keys().chain(pinned.keys()).copied().collect();
    let mut changes = Vec::new();
    let mut lines = Vec::new();
    for file in files {
        let uses = found.get(file);
        let count: usize = uses.map_or(0, |uses| uses.values().sum());
        let pin = pinned.get(file);
        if count == pin.map_or(0, |&(pin, _, _)| pin) {
            continue;
        }
        let by_kind = uses.map_or(String::new(), |uses| format!(" {uses:?}"));
        match pin {
            Some(&(pin, why, list)) => {
                changes.push(format!(
                    "{file}: {pin} -> {count}{by_kind} ({list}, {}: {})",
                    why.0, why.1
                ));
                lines.push(if count == 0 {
                    format!("delete from {list}: (\"{file}\", {pin}, {}),", why.0)
                } else {
                    format!("{list}: (\"{file}\", {count}, {}),", why.0)
                });
            }
            None => {
                changes.push(format!("{file}: 0 -> {count}{by_kind}"));
                lines.push(format!(
                    "KEPT_CELLS or CELLS_TO_REMOVE: (\"{file}\", {count}, WHY), \
                     with WHY one of the reasons below those lists, or a new one"
                ));
            }
        }
    }
    assert!(
        changes.is_empty(),
        "cell uses in the client, by file (pinned -> found):\n{}\n\
         A cell that only gets around a shared borrow of its owner, or keeps state out \
         of it, is not wanted: give the state to the owner that changes it and pass \
         `&mut` of that owner. A cell with a real reason (shared with a worker or with \
         the browser's async callbacks, a thread-local scratch buffer, an API that \
         forces interior mutability, a lazy capture whose point must not move) is \
         pinned in KEPT_CELLS with that reason. A count that fell needs its pin \
         lowered, and a file with none left leaves its list.\n\
         Lines to paste (src/architecture_guards/client_owners.rs, sorted by file):\n{}",
        changes.join("\n"),
        lines.join("\n")
    );
}

/// Why a file keeps its cells, or why they go: the constant's name, as the
/// pin lines print it, and the reason.
struct Why(&'static str, &'static str);

/// Client files whose cells stay, with their reason.
#[rustfmt::skip]
const KEPT_CELLS: &[(&str, usize, Why)] = &[
    ("app/frontend/skirmish_shell_render/text.rs", 1, FN_CALLBACK),
    ("app/initialize.rs", 5, BROWSER_GPU),
    ("app/loading/init.rs", 1, FN_CALLBACK),
    ("app/os_clipboard.rs", 4, OS_CLIPBOARD),
    ("app/presentation/health_templates.rs", 6, THREAD_SCRATCH),
    ("app/presentation/render/build_instances.rs", 1, FN_CALLBACK),
    ("app/shell_wol/quick_match.rs", 1, FN_CALLBACK),
    ("audio/movie_stream.rs", 3, AUDIO_RING),
    ("audio/web_output.rs", 4, BROWSER_PAGE),
    ("render/vxl_raster.rs", 3, THREAD_SCRATCH),
    ("touch_hud.rs", 3, TOUCH_BRIDGE),
    ("web.rs", 31, BROWSER_PAGE),
    ("web/graphics_loss.rs", 17, BROWSER_PAGE),
    ("web/ime.rs", 7, BROWSER_PAGE),
    ("web/retail_reader.rs", 7, BROWSER_PAGE),
    ("web/sim_worker.rs", 3, BROWSER_PAGE),
];

/// Client files whose cells only get around a shared borrow of the state
/// that holds them, or keep state out of its owner. A later chain makes each
/// plain state of its owner, until none is left.
#[rustfmt::skip]
const CELLS_TO_REMOVE: &[(&str, usize, Why)] = &[
    ("app/diagnostics/performance_overlay.rs", 3, SHARED_DRAW),
    ("app/frontend/skirmish_shell_render/preview.rs", 6, PAINT_STATE),
    ("app/frontend/state.rs", 1, PAINT_STATE),
    ("app/graphics_recovery.rs", 7, GPU_RECOVERY),
    ("app/input/chat.rs", 3, OWNERLESS),
    ("app/input/ferry.rs", 2, KEPT_ANSWER),
    ("app/input/guard_zone.rs", 2, KEPT_ANSWER),
    ("app/input/hardware_cursor.rs", 2, SHARED_DRAW),
    ("app/input/planning_mode.rs", 1, KEPT_ANSWER),
    ("app/input/state.rs", 3, KEPT_ANSWER),
    ("app/input/tooltips.rs", 2, KEPT_ANSWER),
    ("app/match_diagnostics.rs", 1, SHARED_DRAW),
    ("app/match_runtime/sim_host.rs", 3, SIM_HOST),
    ("app/mobile_hud.rs", 5, OWNERLESS),
    ("app/presentation/instances/fogged.rs", 1, LENT_CELL),
    ("app/presentation/instances/model_art.rs", 5, LENT_CELL),
    ("app/presentation/instances/overlays.rs", 1, LENT_CELL),
    ("app/presentation/instances/shp.rs", 3, LENT_CELL),
    ("app/presentation/instances/units.rs", 5, LENT_CELL),
    ("app/presentation/state.rs", 7, SHARED_DRAW),
    ("app/presentation/unit_motion.rs", 2, SHARED_DRAW),
    ("app/renderer_state.rs", 3, SHARED_DRAW),
    ("app/ui_modules/tree.rs", 3, PAINT_STATE),
    ("render/batch.rs", 2, SHARED_DRAW),
    ("render/bit_font.rs", 11, SHARED_DRAW),
    ("render/screenshot.rs", 2, SHARED_DRAW),
    ("render/uniform_windows.rs", 3, SHARED_DRAW),
    ("render/unit_atlas.rs", 5, SHARED_DRAW),
    ("ui/multiplayer_setup.rs", 2, PAINT_STATE),
    ("ui/wol_buddy.rs", 2, PAINT_STATE),
];

// Reasons to keep.
const BROWSER_PAGE: Why = Why(
    "BROWSER_PAGE",
    "the browser page's own state: JS closures with no receiver and `!Send` JS handles reach \
     it on the page's one thread, and it outlives each launch",
);
const BROWSER_GPU: Why = Why(
    "BROWSER_GPU",
    "the browser's async GPU request shares its result with the frame loop by `Rc`",
);
const TOUCH_BRIDGE: Why = Why(
    "TOUCH_BRIDGE",
    "the touch overlay's transport, which the browser page calls into from outside the frame \
     loop (on Android, whose activity runs on another thread, a lock)",
);
const FN_CALLBACK: Why = Why(
    "FN_CALLBACK",
    "a local that a callback updates where the function it is passed to takes `Fn`",
);
const OS_CLIPBOARD: Why = Why(
    "OS_CLIPBOARD",
    "the OS clipboard handle, opened once and kept on the event-loop thread, the only one that \
     copies and pastes, so a selection outlives the call",
);
const THREAD_SCRATCH: Why = Why(
    "THREAD_SCRATCH",
    "a thread-local scratch buffer or cache: each thread keeps its own, and losing it only \
     costs building it again",
);
const AUDIO_RING: Why = Why(
    "AUDIO_RING",
    "a lock-free ring whose slots the decoder writes while the audio thread reads others",
);
// Reasons to remove.
const KEPT_ANSWER: Why = Why(
    "KEPT_ANSWER",
    "a live-world answer kept for the draws beside a lent tick (`home_answer`), in a cell \
     because those draws hold the app state through `&`",
);
const SHARED_DRAW: Why = Why(
    "SHARED_DRAW",
    "written by draws, visitors or the tick's callbacks that share its owner (the match, the \
     renderer, the platform or the app state) through `&`",
);
const LENT_CELL: Why = Why(
    "LENT_CELL",
    "takes a `SHARED_DRAW` file's cell from its caller, so the visitors can share it through `&`",
);
const PAINT_STATE: Why = Why(
    "PAINT_STATE",
    "page or in-match UI state that its paint or lookups write through the `&` they hold: \
     node handles found when a page is built, text read when it first shows",
);
const OWNERLESS: Why = Why(
    "OWNERLESS",
    "input state kept in a thread-local instead of in its owner",
);
const SIM_HOST: Why = Why(
    "SIM_HOST",
    "the answers `home_answer` keeps and the snapshot costs are cells because draws hold the \
     host through `&`; the presentation frame's `OnceCell`, captured on its first read after a \
     write, stays",
);
const GPU_RECOVERY: Why = Why(
    "GPU_RECOVERY",
    "the recovery's state is a thread-local instead of its owner's; the pending device, which \
     the browser's async GPU request shares by `Rc`, stays",
);

/// The client's owner structs whose slots are scanned, by file: AppState's
/// eight slot types (the guard checks they stay in step with AppState), and
/// the owners that most code takes in their owner's place: the match's
/// per-match parts (input, presentation, sound and diagnostics), the
/// skirmish and multiplayer pages' shared state, and the saved Options
/// profile. Render resources such as `GpuContext` are leaves, pinned as
/// open slots of `RendererState`.
#[rustfmt::skip]
const CLIENT_OWNERS: &[(&str, &str)] = &[
    ("app/audio_runtime.rs", "AppAudioRuntime"),
    ("app/diagnostics/state.rs", "DiagnosticsState"),
    ("app/frontend/state.rs", "FrontendState"),
    ("app/input/state.rs", "MatchInputState"),
    ("app/match_audio.rs", "MatchAudioState"),
    ("app/match_diagnostics.rs", "MatchDiagnosticsState"),
    ("app/match_runtime/state.rs", "MatchState"),
    ("app/persistence/mod.rs", "PersistenceState"),
    ("app/persistence/options_profile.rs", "RetailOptionsProfile"),
    ("app/presentation/state.rs", "MatchPresentationState"),
    ("app/process_assets.rs", "ProcessAssets"),
    ("app/renderer_state.rs", "RendererState"),
    ("app/state/platform.rs", "PlatformState"),
    ("ui/skirmish_shell/state/player_name.rs", "SkirmishShellState"),
];

/// Each non-private slot of the client's owner structs ([`CLIENT_OWNERS`])
/// is typed as an owner, a struct whose fields are all private, or is
/// pinned open in [`OPEN_SLOTS`] until a chain gives its state an owner.
/// `Option`, `Box`, `Arc`, `Rc`, `Sparse` and `Forked` are looked through,
/// as for the simulation's composition roots.
#[test]
fn client_owner_slots_are_owner_types_or_pinned_open() {
    let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = source_files(&src_root);
    let gated = test_gated_files(files);
    let mut structs: BTreeMap<String, Vec<Vec<FieldDecl>>> = BTreeMap::new();
    for file in files
        .iter()
        .filter(|file| file.production.is_some() && !gated.contains(&file.rel))
    {
        for (name, fields) in struct_definitions(&file.blanked) {
            structs.entry(name).or_default().push(fields);
        }
    }
    let definition = |rel: &str, name: &str| -> Vec<FieldDecl> {
        let file = files
            .iter()
            .find(|file| file.rel == rel)
            .unwrap_or_else(|| panic!("src/{rel} exists"));
        struct_definitions(&file.blanked)
            .into_iter()
            .find(|(found, _)| found == name)
            .map(|(_, fields)| fields)
            .unwrap_or_else(|| panic!("struct {name} in src/{rel}"))
    };
    assert_sorted(CLIENT_OWNERS.iter().copied(), "CLIENT_OWNERS");
    let unscanned: Vec<String> = definition("app/state.rs", "AppState")
        .iter()
        .map(|field| slot_base_type(&field.ty).to_string())
        .filter(|ty| !CLIENT_OWNERS.iter().any(|&(_, owner)| owner == ty))
        .collect();
    assert!(
        unscanned.is_empty(),
        "AppState holds {unscanned:?}, which CLIENT_OWNERS does not list: add each \
         one's (file, struct) line there, so its slots are scanned."
    );
    let mut open: BTreeMap<(&str, String), String> = BTreeMap::new();
    for &(rel, owner) in CLIENT_OWNERS {
        for (field, why) in open_slots(&structs, &definition(rel, owner)) {
            open.insert((owner, field), why);
        }
    }
    assert_sorted(OPEN_SLOTS.iter().copied(), "OPEN_SLOTS");
    let pinned: BTreeSet<(&str, String)> = OPEN_SLOTS
        .iter()
        .map(|&(owner, field)| (owner, field.to_string()))
        .collect();
    let new: Vec<String> = open
        .iter()
        .filter(|(slot, _)| !pinned.contains(slot))
        .map(|((owner, field), why)| format!("{owner}.{field}: {why}"))
        .collect();
    let closed: Vec<String> = pinned
        .iter()
        .filter(|slot| !open.contains_key(*slot))
        .map(|(owner, field)| format!("delete (\"{owner}\", \"{field}\"),"))
        .collect();
    let add: Vec<String> = open
        .keys()
        .filter(|slot| !pinned.contains(*slot))
        .map(|(owner, field)| format!("    (\"{owner}\", \"{field}\"),"))
        .collect();
    assert!(
        new.is_empty() && closed.is_empty(),
        "open slots of the client's owners changed.\nNew: {new:#?}\n\
         A new open slot lets any module write that state directly: give the state an \
         owner with private fields and the operations its users need. A slot renamed \
         or moved between the owners above keeps its pin under its new name.\n\
         Closed: {} slot(s), which leave OPEN_SLOTS.\n\
         Lines for OPEN_SLOTS (sorted by struct, then field):\n{}\n{}",
        closed.len(),
        add.join("\n"),
        closed.join("\n")
    );
}

/// Non-private slots of the client's owner structs whose type is not an
/// owner: (struct, field), sorted.
#[rustfmt::skip]
const OPEN_SLOTS: &[(&str, &str)] = &[
    ("AppAudioRuntime", "launcher_audio_available"),
    ("AppAudioRuntime", "restore_muted"),
    ("AppAudioRuntime", "theme_startup_suppressed"),
    ("DiagnosticsState", "debug_frame_step_requested"),
    ("DiagnosticsState", "debug_session_epoch"),
    ("DiagnosticsState", "debug_show_cell_grid"),
    ("DiagnosticsState", "debug_show_foot_path"),
    ("DiagnosticsState", "debug_show_heightmap"),
    ("DiagnosticsState", "debug_show_pathgrid"),
    ("DiagnosticsState", "debug_terrain_cost_speed_type"),
    ("DiagnosticsState", "perf_last_tick"),
    ("DiagnosticsState", "render_report_cache"),
    ("DiagnosticsState", "telemetry_history_generation"),
    ("DiagnosticsState", "telemetry_last_publish"),
    ("DiagnosticsState", "telemetry_terrain"),
    ("DiagnosticsState", "telemetry_terrain_dirty"),
    ("FrontendState", "browser_exit_pending"),
    ("FrontendState", "campaign_art"),
    ("FrontendState", "campaign_score_art"),
    ("FrontendState", "campaign_score_page"),
    ("FrontendState", "campaign_speed_control"),
    ("FrontendState", "choose_map_last_mode_row"),
    ("FrontendState", "coop_score_page"),
    ("FrontendState", "credits_roll"),
    ("FrontendState", "external_launch"),
    ("FrontendState", "external_launch_error"),
    ("FrontendState", "external_progress"),
    ("FrontendState", "finished_game_count"),
    ("FrontendState", "frontend_rules"),
    ("FrontendState", "graphics_lost"),
    ("FrontendState", "keyboard_dialog"),
    ("FrontendState", "lan"),
    ("FrontendState", "load_saved_game"),
    ("FrontendState", "main_menu_shell_chrome"),
    ("FrontendState", "main_menu_shell_error"),
    ("FrontendState", "main_menu_shell_state"),
    ("FrontendState", "match_result"),
    ("FrontendState", "match_result_at"),
    ("FrontendState", "match_winners"),
    ("FrontendState", "mods"),
    ("FrontendState", "movie_list"),
    ("FrontendState", "movie_list_selection"),
    ("FrontendState", "multiplayer_setup"),
    ("FrontendState", "native_shell_ui"),
    ("FrontendState", "network_goodbye_deadline"),
    ("FrontendState", "next_match_correlation"),
    ("FrontendState", "options_reopen_at"),
    ("FrontendState", "panel_statics"),
    ("FrontendState", "room_limits"),
    ("FrontendState", "score_art"),
    ("FrontendState", "score_page"),
    ("FrontendState", "screen"),
    ("FrontendState", "shell_dialog_background"),
    ("FrontendState", "shell_message_box"),
    ("FrontendState", "shell_route"),
    ("FrontendState", "shell_slide_active_shell"),
    ("FrontendState", "single_player_shell_state"),
    ("FrontendState", "skirmish_modes"),
    ("FrontendState", "skirmish_preview_texture"),
    ("FrontendState", "skirmish_shell_chrome"),
    ("FrontendState", "skirmish_shell_state"),
    ("FrontendState", "startup_files"),
    ("FrontendState", "startup_intro_pending"),
    ("FrontendState", "startup_rng_seed"),
    ("FrontendState", "status_screen_drawn"),
    ("FrontendState", "wide_menus"),
    ("FrontendState", "wol"),
    ("FrontendState", "wol_account"),
    ("FrontendState", "wol_art"),
    ("FrontendState", "wol_buddies"),
    ("FrontendState", "wol_capture_provider"),
    ("FrontendState", "wol_lobby_globals"),
    ("FrontendState", "wol_preferences"),
    ("FrontendState", "wol_room_name"),
    ("FrontendState", "wol_room_unranked"),
    ("FrontendState", "wol_room_watching"),
    ("FrontendState", "wol_test_buddies"),
    ("FrontendState", "wol_test_credentials"),
    ("FrontendState", "wol_test_guest"),
    ("MatchDiagnosticsState", "replay_log"),
    ("MatchInputState", "building_placement_preview"),
    ("MatchInputState", "camera_x"),
    ("MatchInputState", "camera_y"),
    ("MatchInputState", "chat_hint_due"),
    ("MatchInputState", "cursor_coordinates"),
    ("MatchInputState", "cursor_feedback_seen"),
    ("MatchInputState", "cursor_from_touch"),
    ("MatchInputState", "cursor_targets_seen"),
    ("MatchInputState", "cursor_x"),
    ("MatchInputState", "cursor_y"),
    ("MatchInputState", "cursor_zoom"),
    ("MatchInputState", "follow_target"),
    ("MatchInputState", "hotkey_modifiers"),
    ("MatchInputState", "keys_held"),
    ("MatchInputState", "last_control_group_press"),
    ("MatchInputState", "last_selection_click"),
    ("MatchInputState", "queued_order_mode"),
    ("MatchInputState", "retail_screenshot_requested"),
    ("MatchInputState", "selection_order"),
    ("MatchInputState", "selection_order_pending"),
    ("MatchInputState", "selection_state"),
    ("MatchInputState", "selection_voice_enabled"),
    ("MatchInputState", "tactical_mouse"),
    ("MatchInputState", "tactical_tip_seen"),
    ("MatchInputState", "targeting_mode"),
    ("MatchInputState", "touch_force_fire"),
    ("MatchInputState", "type_select"),
    ("MatchInputState", "zoom_anchor_screen"),
    ("MatchInputState", "zoom_anchor_world"),
    ("MatchInputState", "zoom_floor_override"),
    ("MatchInputState", "zoom_level"),
    ("MatchInputState", "zoom_target"),
    ("MatchPresentationState", "abort_secondary"),
    ("MatchPresentationState", "active_sidebar_tab"),
    ("MatchPresentationState", "added_grid_scroll"),
    ("MatchPresentationState", "added_part_huds"),
    ("MatchPresentationState", "added_parts"),
    ("MatchPresentationState", "ares_fps_counter"),
    ("MatchPresentationState", "ares_status_texts"),
    ("MatchPresentationState", "atlas_refresh_owed"),
    ("MatchPresentationState", "bridge_atlas"),
    ("MatchPresentationState", "building_zshape"),
    ("MatchPresentationState", "cached_cell_body_instances"),
    ("MatchPresentationState", "cached_terrain_instances"),
    ("MatchPresentationState", "center_pause_menu_background"),
    ("MatchPresentationState", "convenience_help"),
    ("MatchPresentationState", "detail"),
    ("MatchPresentationState", "digital_display_enabled"),
    ("MatchPresentationState", "flying_credits"),
    ("MatchPresentationState", "has_radar"),
    ("MatchPresentationState", "hidden_super_anims"),
    ("MatchPresentationState", "house_color_map"),
    ("MatchPresentationState", "house_roster"),
    ("MatchPresentationState", "in_game_chrome"),
    ("MatchPresentationState", "in_game_menu"),
    ("MatchPresentationState", "in_game_options"),
    ("MatchPresentationState", "internet_pause"),
    ("MatchPresentationState", "loaded_radar_housing"),
    ("MatchPresentationState", "minimap"),
    ("MatchPresentationState", "modal_latch"),
    ("MatchPresentationState", "options_page"),
    ("MatchPresentationState", "options_page_category"),
    ("MatchPresentationState", "overlay_atlas"),
    ("MatchPresentationState", "overlay_names"),
    ("MatchPresentationState", "overlay_radar_colors"),
    ("MatchPresentationState", "palette_set"),
    ("MatchPresentationState", "pause_menu_has_saves"),
    ("MatchPresentationState", "pause_menu_template"),
    ("MatchPresentationState", "placement_preview_art"),
    ("MatchPresentationState", "player_layout_text"),
    ("MatchPresentationState", "radar_anim"),
    ("MatchPresentationState", "radar_animation_source"),
    ("MatchPresentationState", "radar_content_insets"),
    ("MatchPresentationState", "relation_color_generation"),
    ("MatchPresentationState", "relation_color_map"),
    ("MatchPresentationState", "relation_colors"),
    ("MatchPresentationState", "restate_text"),
    ("MatchPresentationState", "saved_game_browser"),
    ("MatchPresentationState", "show_flash_on_selecting"),
    ("MatchPresentationState", "show_placement_preview"),
    ("MatchPresentationState", "show_power_plant_enhancer_range"),
    ("MatchPresentationState", "sidebar_cameo_atlas"),
    ("MatchPresentationState", "sidebar_gadget_state"),
    ("MatchPresentationState", "sidebar_huds"),
    ("MatchPresentationState", "sidebar_layout_spec"),
    ("MatchPresentationState", "sidebar_projection"),
    ("MatchPresentationState", "sinking_waterlines"),
    ("MatchPresentationState", "software_cursor"),
    ("MatchPresentationState", "sound_dialog"),
    ("MatchPresentationState", "sprite_atlas"),
    ("MatchPresentationState", "status_texts"),
    ("MatchPresentationState", "stock_parts"),
    ("MatchPresentationState", "super_timer_blinks"),
    ("MatchPresentationState", "super_timer_frame"),
    ("MatchPresentationState", "super_timer_next_flip_ms"),
    ("MatchPresentationState", "superweapon_building_timers"),
    ("MatchPresentationState", "surface_palette"),
    ("MatchPresentationState", "sw_sidebar"),
    ("MatchPresentationState", "sw_sidebar_art"),
    ("MatchPresentationState", "team_by_owner"),
    ("MatchPresentationState", "team_colors"),
    ("MatchPresentationState", "terrain_grid"),
    ("MatchPresentationState", "terrain_objects"),
    ("MatchPresentationState", "theater_ext"),
    ("MatchPresentationState", "theater_name"),
    ("MatchPresentationState", "tile_atlas"),
    ("MatchPresentationState", "tooltip_epoch"),
    ("MatchPresentationState", "unit_atlas"),
    ("MatchPresentationState", "voxel_images"),
    ("MatchPresentationState", "zshape_skips"),
    ("MatchState", "configured_input_delay_ticks"),
    ("MatchState", "debug_pause"),
    ("MatchState", "frame_stopped"),
    ("MatchState", "input"),
    ("MatchState", "loaded_map_hash"),
    ("MatchState", "loaded_map_source"),
    ("MatchState", "map_basic"),
    ("MatchState", "map_ranking"),
    ("MatchState", "match_audio"),
    ("MatchState", "match_diagnostics"),
    ("MatchState", "match_presentation"),
    ("MatchState", "sandbox_full_visibility"),
    ("MatchState", "scenario_restart_requested"),
    ("MatchState", "ui_modules"),
    ("PersistenceState", "options_profile"),
    ("PlatformState", "attention_requested"),
    ("PlatformState", "capture_client_size"),
    ("PlatformState", "capture_presentation"),
    ("PlatformState", "cursor_confined"),
    ("PlatformState", "game_config"),
    ("PlatformState", "launch_window_owed"),
    ("PlatformState", "launch_window_size"),
    ("PlatformState", "live_modifiers"),
    ("PlatformState", "os_cursor_visible"),
    ("PlatformState", "pause_on_focus_loss"),
    ("PlatformState", "pointer_held"),
    ("PlatformState", "pointer_in_client"),
    ("PlatformState", "recenter_windowed"),
    ("PlatformState", "touch_send"),
    ("PlatformState", "window"),
    ("PlatformState", "window_active"),
    ("PlatformState", "window_events_held"),
    ("PlatformState", "window_hidden"),
    ("PlatformState", "x11_focus_recheck"),
    ("ProcessAssets", "csf"),
    ("RendererState", "batch_renderer"),
    ("RendererState", "bit_font"),
    ("RendererState", "depth_view"),
    ("RendererState", "gpu"),
    ("RendererState", "hd_art_zoom_pending"),
    ("RendererState", "hd_voxels_seen"),
    ("RendererState", "model_frame"),
    ("RendererState", "status_card_glow"),
    ("RendererState", "status_screen_fill"),
    ("RendererState", "video_audio_clock_ms"),
    ("RendererState", "video_hide_cursor"),
    ("RendererState", "video_hide_ui"),
    ("RendererState", "vxl_pose_frame_cache"),
    ("RetailOptionsProfile", "allow_hi_res_modes"),
    ("RetailOptionsProfile", "allow_mode_toggle"),
    ("RetailOptionsProfile", "allow_vram_sidebar"),
    ("RetailOptionsProfile", "ares"),
    ("RetailOptionsProfile", "audio_output"),
    ("RetailOptionsProfile", "auto_repair"),
    ("RetailOptionsProfile", "auto_scroll"),
    ("RetailOptionsProfile", "autosave_minutes"),
    ("RetailOptionsProfile", "building_production_queue"),
    ("RetailOptionsProfile", "camp_difficulty"),
    ("RetailOptionsProfile", "chat_translation"),
    ("RetailOptionsProfile", "color_vision"),
    ("RetailOptionsProfile", "commander_feedback"),
    ("RetailOptionsProfile", "compact_super_timers"),
    ("RetailOptionsProfile", "convenience_help"),
    ("RetailOptionsProfile", "custom_end_game_banner"),
    ("RetailOptionsProfile", "custom_end_game_movie"),
    ("RetailOptionsProfile", "custom_end_game_score"),
    ("RetailOptionsProfile", "detail_level"),
    ("RetailOptionsProfile", "detailed_eva_text"),
    ("RetailOptionsProfile", "difficulty"),
    ("RetailOptionsProfile", "display"),
    ("RetailOptionsProfile", "full_screen"),
    ("RetailOptionsProfile", "game_speed"),
    ("RetailOptionsProfile", "graphics_api"),
    ("RetailOptionsProfile", "grouped_super_timers"),
    ("RetailOptionsProfile", "hd_art_on"),
    ("RetailOptionsProfile", "hd_map_previews"),
    ("RetailOptionsProfile", "hd_radar"),
    ("RetailOptionsProfile", "health_bars"),
    ("RetailOptionsProfile", "high_refresh_rate_in_battle"),
    ("RetailOptionsProfile", "house_color_strength"),
    ("RetailOptionsProfile", "in_game_music"),
    ("RetailOptionsProfile", "is_score_repeat"),
    ("RetailOptionsProfile", "is_score_shuffle"),
    ("RetailOptionsProfile", "kratos"),
    ("RetailOptionsProfile", "language"),
    ("RetailOptionsProfile", "lock_cursor"),
    ("RetailOptionsProfile", "minimap_beacons"),
    ("RetailOptionsProfile", "mouse_wheel_zoom"),
    ("RetailOptionsProfile", "movie_progress"),
    ("RetailOptionsProfile", "movie_subtitle_outline"),
    ("RetailOptionsProfile", "network_card"),
    ("RetailOptionsProfile", "network_destination"),
    ("RetailOptionsProfile", "network_socket"),
    ("RetailOptionsProfile", "npatch"),
    ("RetailOptionsProfile", "online_locale"),
    ("RetailOptionsProfile", "online_name"),
    ("RetailOptionsProfile", "original_shape"),
    ("RetailOptionsProfile", "ra2_mode"),
    ("RetailOptionsProfile", "render_interpolation"),
    ("RetailOptionsProfile", "right_click_orders"),
    ("RetailOptionsProfile", "save_compression"),
    ("RetailOptionsProfile", "score_volume"),
    ("RetailOptionsProfile", "screen_height"),
    ("RetailOptionsProfile", "screen_width"),
    ("RetailOptionsProfile", "scroll_method"),
    ("RetailOptionsProfile", "scroll_rate"),
    ("RetailOptionsProfile", "shift_queue"),
    ("RetailOptionsProfile", "shift_queue_count"),
    ("RetailOptionsProfile", "show_hidden"),
    ("RetailOptionsProfile", "show_string_keys"),
    ("RetailOptionsProfile", "sidebar"),
    ("RetailOptionsProfile", "sidebar_cameo_text"),
    ("RetailOptionsProfile", "sidebar_columns"),
    ("RetailOptionsProfile", "skip_intro"),
    ("RetailOptionsProfile", "skipped_update"),
    ("RetailOptionsProfile", "skirmish_cheats"),
    ("RetailOptionsProfile", "skirmish_panel_map"),
    ("RetailOptionsProfile", "smooth_online_menus"),
    ("RetailOptionsProfile", "smooth_sidebar"),
    ("RetailOptionsProfile", "solo_skirmish"),
    ("RetailOptionsProfile", "sound_latency"),
    ("RetailOptionsProfile", "sound_volume"),
    ("RetailOptionsProfile", "stretch_movies"),
    ("RetailOptionsProfile", "superweapon_building_timers"),
    ("RetailOptionsProfile", "superweapon_limit"),
    ("RetailOptionsProfile", "terrain_deformation"),
    ("RetailOptionsProfile", "tooltips"),
    ("RetailOptionsProfile", "touch_controls"),
    ("RetailOptionsProfile", "unit_action_lines"),
    ("RetailOptionsProfile", "vera_icon"),
    ("RetailOptionsProfile", "voice_volume"),
    ("RetailOptionsProfile", "vsync"),
    ("RetailOptionsProfile", "wasm_budget"),
    ("RetailOptionsProfile", "wide_main_menu"),
    ("RetailOptionsProfile", "wol_preferences"),
    ("RetailOptionsProfile", "yr_original_style"),
    ("RetailOptionsProfile", "zoom"),
    ("SkirmishShellState", "build_off_ally"),
    ("SkirmishShellState", "choose_map_modal"),
    ("SkirmishShellState", "crates"),
    ("SkirmishShellState", "first_opponent"),
    ("SkirmishShellState", "game_options"),
    ("SkirmishShellState", "game_speed"),
    ("SkirmishShellState", "launch_options_base"),
    ("SkirmishShellState", "mcv_redeploy"),
    ("SkirmishShellState", "menu_pick"),
    ("SkirmishShellState", "opponents"),
    ("SkirmishShellState", "panel_map"),
    ("SkirmishShellState", "player_color_claimed"),
    ("SkirmishShellState", "player_color_index"),
    ("SkirmishShellState", "player_country_random"),
    ("SkirmishShellState", "player_name"),
    ("SkirmishShellState", "player_start_position"),
    ("SkirmishShellState", "player_team"),
    ("SkirmishShellState", "random_map_setup_modal"),
    ("SkirmishShellState", "saved_seed_browser"),
    ("SkirmishShellState", "selected_map_idx"),
    ("SkirmishShellState", "selected_mode"),
    ("SkirmishShellState", "selected_mode_allies_allowed"),
    ("SkirmishShellState", "selected_mode_must_ally"),
    ("SkirmishShellState", "session"),
    ("SkirmishShellState", "setups_browser"),
    ("SkirmishShellState", "short_game"),
    ("SkirmishShellState", "starting_credits"),
    ("SkirmishShellState", "super_weapons"),
    ("SkirmishShellState", "trackbar_bounds"),
    ("SkirmishShellState", "unit_count"),
    ("SkirmishShellState", "validation_modal"),
    ("SkirmishShellState", "wide"),
];

/// The non-private slots in `fields` whose type is not an owner, with why.
fn open_slots(
    structs: &BTreeMap<String, Vec<Vec<FieldDecl>>>,
    fields: &[FieldDecl],
) -> Vec<(String, String)> {
    fields
        .iter()
        .filter(|field| field.non_private)
        .filter_map(|field| {
            let why = owner_type_verdict(structs, &field.ty).err()?;
            Some((field.name.clone(), format!("`{}` {why}", field.ty)))
        })
        .collect()
}

/// Fails unless `keys` ascend strictly: each pin list stays sorted, one
/// line per entry.
fn assert_sorted<K: Ord + std::fmt::Debug>(keys: impl IntoIterator<Item = K>, list: &str) {
    let keys: Vec<K> = keys.into_iter().collect();
    for pair in keys.windows(2) {
        assert!(
            pair[0] < pair[1],
            "{list} is out of order or repeats at {:?}: keep it sorted, one line per entry",
            pair[1]
        );
    }
}

/// A name that stands for a scanned type: the type itself, a type alias or
/// `use .. as` rename of it, or, for `AppState`, a type that holds it.
struct Stand<'a> {
    name: String,
    /// The scanned type it stands for.
    target: &'static str,
    /// The file it is private to; `None` when it is `pub` to the crate.
    file: Option<&'a str>,
}

/// Every name that stands for one of `targets` in `files`, followed through
/// each other until none is new: a type alias whose type names one (outside
/// callback signatures), a `use .. as` rename of one, and with `holders`, a
/// struct or enum whose fields name one (outside callback signatures).
fn standing_names<'a>(
    files: &[(&'a str, &'a str)],
    targets: &[&'static str],
    holders: bool,
) -> Vec<Stand<'a>> {
    let mut names: Vec<Stand<'a>> = targets
        .iter()
        .map(|&target| Stand {
            name: target.to_string(),
            target,
            file: None,
        })
        .collect();
    let declarations: Vec<_> = files
        .iter()
        .map(|&(file, code)| {
            let items = if holders {
                type_items(code)
            } else {
                Vec::new()
            };
            (file, code, type_aliases(code), use_renames(code), items)
        })
        .collect();
    loop {
        let mut new: Vec<Stand<'a>> = Vec::new();
        for (file, code, aliases, renames, items) in &declarations {
            let (file, code) = (*file, *code);
            let visible = visible(&names, file);
            let named = |text: &str| {
                let text = without_callbacks(text);
                visible
                    .iter()
                    .find(|stand| !uses_of(&text, &stand.name).is_empty())
                    .map(|stand| stand.target)
            };
            let scope = |at: usize| (!visibility_precedes(code, at)).then_some(file);
            for &(name, at, aliased) in aliases.iter().chain(items) {
                if let Some(target) = named(aliased) {
                    new.push(Stand {
                        name: name.to_string(),
                        target,
                        file: scope(at),
                    });
                }
            }
            for &(original, name, at) in renames {
                if let Some(stand) = visible
                    .iter()
                    .find(|stand| uses_of(code, &stand.name).contains(&original))
                {
                    new.push(Stand {
                        name: name.to_string(),
                        target: stand.target,
                        file: scope(at),
                    });
                }
            }
        }
        let before = names.len();
        for stand in new {
            if !names
                .iter()
                .any(|known| known.name == stand.name && known.file == stand.file)
            {
                names.push(stand);
            }
        }
        if names.len() == before {
            return names;
        }
    }
}

/// The names in `names` that `file` can use.
fn visible<'n, 'a>(names: &'n [Stand<'a>], file: &str) -> Vec<&'n Stand<'a>> {
    names
        .iter()
        .filter(|stand| stand.file.is_none_or(|own| own == file))
        .collect()
}

/// Where `ident` starts in `text` as a whole identifier. `Cell` counts only
/// as `std::cell::Cell` ([`std_cell_uses`]): the map has its own.
fn uses_of(text: &str, ident: &str) -> Vec<usize> {
    if ident == "Cell" {
        return std_cell_uses(text);
    }
    identifier_positions(text, ident)
}

/// Where `ident` starts in `text` as a whole identifier.
fn identifier_positions(text: &str, ident: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    text.match_indices(ident)
        .map(|(at, _)| at)
        .filter(|&at| {
            (at == 0 || !is_ident_byte(bytes[at - 1]))
                && bytes
                    .get(at + ident.len())
                    .is_none_or(|&b| !is_ident_byte(b))
        })
        .collect()
}

/// The byte offset of `part`, a slice of `code`, in `code`.
fn offset_in(code: &str, part: &str) -> usize {
    part.as_ptr() as usize - code.as_ptr() as usize
}

/// The identifier that starts at `at` in `code`, after any whitespace.
fn identifier_at(code: &str, at: usize) -> Option<(usize, &str)> {
    let start = at + code[at..].len() - code[at..].trim_start().len();
    let len = code[start..]
        .bytes()
        .take_while(|&b| is_ident_byte(b))
        .count();
    (len > 0 && !code.as_bytes()[start].is_ascii_digit())
        .then(|| (start, &code[start..start + len]))
}

/// The 1-based line of byte `at` in `code`.
fn line_of(code: &str, at: usize) -> usize {
    code[..at].matches('\n').count() + 1
}

/// Where the type starting at `from` in `text` ends: at a `,`, `;`, `{`,
/// `=` or `+` outside brackets, or before the bracket that closes around it.
fn type_end(text: &str, from: usize) -> usize {
    let mut depth = 0i32;
    let mut prev = 0u8;
    for (offset, b) in text[from..].bytes().enumerate() {
        match b {
            b'(' | b'[' | b'<' => depth += 1,
            b'>' if prev == b'-' => {}
            b')' | b']' | b'>' if depth == 0 => return from + offset,
            b')' | b']' | b'>' => depth -= 1,
            b',' | b';' | b'{' | b'=' | b'+' if depth == 0 => return from + offset,
            _ => {}
        }
        prev = b;
    }
    text.len()
}

/// Where the item header from `from` in `code` opens its body or ends: its
/// first `{` or `;` outside brackets.
fn header_end(code: &str, from: usize) -> usize {
    let mut depth = 0i32;
    let mut prev = 0u8;
    for (offset, b) in code[from..].bytes().enumerate() {
        match b {
            b'(' | b'[' | b'<' => depth += 1,
            b'>' if prev == b'-' => {}
            b')' | b']' | b'>' => depth -= 1,
            b'{' | b';' if depth == 0 => return from + offset,
            _ => {}
        }
        prev = b;
    }
    code.len()
}

/// `text` with the argument lists and return types of `Fn`, `FnMut`,
/// `FnOnce` and `fn` pointer types blanked: a callback is handed what it
/// names later, by whoever calls it.
fn without_callbacks(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut blank = vec![false; text.len()];
    for keyword in ["Fn", "FnMut", "FnOnce", "fn"] {
        for at in identifier_positions(text, keyword) {
            let after = &text[at + keyword.len()..];
            let open = text.len() - after.trim_start().len();
            if bytes.get(open) != Some(&b'(') {
                continue;
            }
            let Some(close) = closing(text, open, b'(', b')') else {
                continue;
            };
            let mut end = close + 1;
            let rest = text[end..].trim_start();
            if rest.starts_with("->") {
                end = type_end(text, text.len() - rest.len() + 2);
            }
            blank[at..end].fill(true);
        }
    }
    text.char_indices()
        .map(|(at, c)| if blank[at] { ' ' } else { c })
        .collect()
}

/// The byte offset of the `{` of the innermost brace block around `at`.
fn enclosing_open(code: &str, at: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (offset, &b) in code.as_bytes()[..at].iter().enumerate().rev() {
        match b {
            b'}' => depth += 1,
            b'{' if depth == 0 => return Some(offset),
            b'{' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Type aliases in `code`, where an `impl` or `trait` body's `type` is an
/// associated type instead: (name, offset of `type`, the aliased type).
fn type_aliases(code: &str) -> Vec<(&str, usize, &str)> {
    let found = identifier_positions(code, "type");
    if found.is_empty() {
        return Vec::new();
    }
    let blocks: BTreeSet<usize> = impl_blocks(code)
        .into_iter()
        .map(|(_, open, _)| open)
        .chain(trait_blocks(code).into_iter().map(|(open, _)| open))
        .collect();
    let mut out = Vec::new();
    for at in found {
        if enclosing_open(code, at).is_some_and(|open| blocks.contains(&open)) {
            continue;
        }
        let Some((start, name)) = identifier_at(code, at + "type".len()) else {
            continue;
        };
        let mut k = start + name.len();
        k += code[k..].len() - code[k..].trim_start().len();
        if code[k..].starts_with('<') {
            let Some(close) = closing(code, k, b'<', b'>') else {
                continue;
            };
            k = close + 1;
            k += code[k..].len() - code[k..].trim_start().len();
        }
        if !code[k..].starts_with('=') {
            continue;
        }
        out.push((name, at, &code[k + 1..type_end(code, k + 1)]));
    }
    out
}

/// `use .. as` renames in `code`: (offset of the renamed item's last
/// segment, the new name, offset of `use`).
fn use_renames(code: &str) -> Vec<(usize, &str, usize)> {
    let mut out = Vec::new();
    for item in identifier_positions(code, "use") {
        let end = code[item..].find(';').map_or(code.len(), |end| item + end);
        for at in identifier_positions(&code[item..end], "as") {
            let at = item + at;
            let (Some(original), Some((_, name))) =
                (ident_before(code, at), identifier_at(code, at + "as".len()))
            else {
                continue;
            };
            if name != "_" {
                out.push((offset_in(code, original), name, item));
            }
        }
    }
    out
}

/// Struct and enum items in `code`: (name, offset of the keyword, the body
/// between its brackets, empty for a unit struct).
fn type_items(code: &str) -> Vec<(&str, usize, &str)> {
    let mut out = Vec::new();
    for keyword in ["struct", "enum"] {
        for at in identifier_positions(code, keyword) {
            let end = at + keyword.len();
            if !code
                .as_bytes()
                .get(end)
                .is_some_and(u8::is_ascii_whitespace)
            {
                continue;
            }
            let Some((start, name)) = identifier_at(code, end) else {
                continue;
            };
            let mut depth = 0i32;
            let mut prev = 0u8;
            let mut open = None;
            for (offset, b) in code[start + name.len()..].bytes().enumerate() {
                match b {
                    b'<' => depth += 1,
                    b'>' if prev != b'-' => depth -= 1,
                    b'{' | b'(' | b';' if depth == 0 => {
                        open = Some((start + name.len() + offset, b));
                        break;
                    }
                    _ => {}
                }
                prev = b;
            }
            let body = match open {
                Some((_, b';')) => "",
                Some((open, b'{')) => {
                    closing(code, open, b'{', b'}').map_or("", |close| &code[open + 1..close])
                }
                Some((open, _)) => {
                    closing(code, open, b'(', b')').map_or("", |close| &code[open + 1..close])
                }
                None => continue,
            };
            out.push((name, at, body));
        }
    }
    out
}

/// The parts of `span`'s signature its callers fill: its generics,
/// parameters and `where` clause, without the return type and with
/// [`without_callbacks`] applied.
fn passed_signature(code: &str, span: &FnSpan<'_>) -> String {
    let start = offset_in(code, span.name) + span.name.len();
    let params_end = offset_in(code, span.params) + span.params.len();
    let rest = &code[params_end + 1..header_end(code, params_end + 1)];
    let clause = identifier_positions(rest, "where")
        .first()
        .map_or("", |&at| &rest[at..]);
    without_callbacks(&format!("{} {clause}", &code[start..=params_end]))
}

/// The last identifier in type text `ty` (`&mut App` -> `App`).
fn last_identifier(ty: &str) -> &str {
    ty.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .find(|part| !part.is_empty())
        .unwrap_or("")
}

/// Each production `fn` in `code` that takes the whole client through one
/// of `names`: its name and offset. A method of a type in `names` takes it
/// through its receiver or `Self`.
fn app_state_takers<'c>(code: &'c str, names: &[&str]) -> Vec<(&'c str, usize)> {
    let impls = impl_blocks(code);
    let mut out = Vec::new();
    for at in identifier_positions(code, "fn") {
        let Some(span) = fn_at(code, at) else {
            continue;
        };
        let signature = passed_signature(code, &span);
        let method_of_holder = impls
            .iter()
            .filter(|&&(_, open, close)| open < at && at < close)
            .max_by_key(|&&(_, open, _)| open)
            .is_some_and(|(ty, _, _)| names.contains(&last_identifier(ty)))
            && (count_identifier(span.params, "self") > 0
                || count_identifier(&signature, "Self") > 0);
        if method_of_holder
            || names
                .iter()
                .any(|name| count_identifier(&signature, name) > 0)
        {
            out.push((span.name, at));
        }
    }
    out
}

/// Uses of the cell kinds in production text `code`, by kind: each mention
/// of a kind, or of a name in `names` that stands for one, outside the
/// declaration of that name.
fn cell_uses(code: &str, names: &[&Stand<'_>]) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::new();
    for stand in names {
        let uses = uses_of(code, &stand.name)
            .into_iter()
            .filter(|&at| !declares(code, at))
            .count();
        if uses > 0 {
            *counts.entry(stand.target).or_default() += uses;
        }
    }
    counts
}

/// Whether the name at `at` in `code` is being declared by `type` or by a
/// `use .. as` rename.
fn declares(code: &str, at: usize) -> bool {
    let head = code[..at].trim_end();
    ["type", "as"].iter().any(|keyword| {
        head.strip_suffix(keyword)
            .is_some_and(|rest| !rest.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
    })
}

#[test]
fn app_state_scan_counts_evading_spellings() {
    let source = r#"
use crate::app::AppState as Whole;
pub(crate) type Lent<'a> = &'a mut crate::app::state::AppState;
type Later = Box<dyn FnOnce(&mut AppState)>;
pub(crate) struct Holder { state: Option<Box<AppState>> }
struct Job { resume: Box<dyn FnOnce() -> Holder> }
fn reads(state: &AppState) {}
fn writes(state: &mut AppState) {}
fn pathed(state: &mut crate::app::state::AppState) {}
fn wrapped(
    platform: &mut PlatformState,
    state: Option<&mut AppState>,
) {}
fn renamed(state: &mut Whole) {}
fn aliased(state: Lent<'_>) {}
fn held(holder: &mut Holder) {}
fn bounded<S: std::borrow::BorrowMut<AppState>>(state: S) {}
fn clause<S>(state: S) where S: AsMut<AppState> {}
#[cfg(feature = "wasm")]
fn browser(state: &mut AppState) {}
impl AppState {
    fn method(&self) {}
    fn associated(other: &Self) {}
    fn built() -> Self { todo!() }
}
impl Holder { fn through(&mut self) {} }
impl Job { fn resume(self) {} }
fn continuation(then: impl FnOnce(&mut AppState) + 'static) {}
fn deferred(then: Later) {}
fn pointer(poll: fn(&mut AppState) -> bool) {}
fn returned() -> AppState { todo!() }
fn view(view: AppStateView) {}
// fn commented(state: &mut AppState) {}
#[cfg(test)]
fn fixture(state: &mut AppState) {}
#[cfg(any(test, feature = "test-support"))]
fn seam(state: &mut AppState) {}
"#;
    let production = strip_test_items(source, &blank_comments_and_literals(source));
    let files = [("app/scan.rs", production.as_str())];
    let names = standing_names(&files, &["AppState"], true);
    let mut standing: Vec<&str> = names.iter().map(|stand| stand.name.as_str()).collect();
    standing.sort_unstable();
    assert_eq!(standing, ["AppState", "Holder", "Lent", "Whole"]);
    let visible: Vec<&str> = visible(&names, "app/scan.rs")
        .into_iter()
        .map(|stand| stand.name.as_str())
        .collect();
    let takers: Vec<&str> = app_state_takers(&production, &visible)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        takers,
        [
            "reads",
            "writes",
            "pathed",
            "wrapped",
            "renamed",
            "aliased",
            "held",
            "bounded",
            "clause",
            "browser",
            "method",
            "associated",
            "through",
        ],
        "{production}"
    );
}

#[test]
fn cell_scan_counts_evading_spellings() {
    let source = r#"
use std::cell::RefCell as Shared;
use std::cell::{Cell as Flag, OnceCell};
use crate::map::Cell as MapCell;
pub(crate) type Memo = std::cell::RefCell<Vec<u64>>;
struct S {
    seen: core::cell::Cell<bool>,
    lazy: std::cell::LazyCell<u8>,
    raw: Box<[std::cell::UnsafeCell<f32>]>,
    memo: Memo,
    flag: Flag<bool>,
    shared: Shared<u8>,
    once: OnceCell<u8>,
    area: MapCell,
}
impl Deref for S { type Target = RefCell<u8>; }
thread_local! { static SCRATCH: Vec<u8> = Vec::new(); }
fn g() { let _ = TargetKind::Cell(1, 2); let _ = Cell::Real(3); }
// let commented = RefCell::new(0);
#[cfg(test)]
fn fixture() -> RefCell<u8> { RefCell::new(0) }
#[cfg(target_os = "android")]
fn platform() -> std::cell::Cell<u8> { Cell::new(0) }
"#;
    let production = strip_test_items(source, &blank_comments_and_literals(source));
    let files = [("app/scan.rs", production.as_str())];
    let names = standing_names(&files, &CELL_KINDS, false);
    let mut standing: Vec<&str> = names
        .iter()
        .map(|stand| stand.name.as_str())
        .filter(|name| !CELL_KINDS.contains(name))
        .collect();
    standing.sort_unstable();
    assert_eq!(
        standing,
        ["Flag", "Memo", "Shared"],
        "associated types are no aliases"
    );
    let uses = cell_uses(&production, &visible(&names, "app/scan.rs"));
    let expected = BTreeMap::from([
        ("Cell", 5),
        ("LazyCell", 1),
        ("OnceCell", 2),
        ("RefCell", 5),
        ("UnsafeCell", 1),
        ("thread_local", 1),
    ]);
    assert_eq!(uses, expected, "{production}");
}

#[test]
fn open_slot_scan_reads_visibility_wrappers_and_gates() {
    let code = blank_comments_and_literals(
        r#"
pub(crate) struct Owner {
    pub(crate) closed: Option<Closed>,
    pub(super) open: Open,
    pub raw: Vec<u8>,
    pub(crate) mode: Mode,
    pub(crate) memo: std::cell::RefCell<Closed>,
    private: Vec<u8>,
    #[cfg(test)]
    pub(crate) fixture: Vec<u8>,
    #[cfg(feature = "debug-tools")]
    pub(crate) debug: bool,
    pub(crate) boxed: Box<crate::app::Closed>,
}
pub(crate) struct Closed { value: u8 }
pub(crate) struct Open { pub value: u8 }
pub(crate) enum Mode { Plain, Fancy }
"#,
    );
    let definitions = struct_definitions(&code);
    let structs: BTreeMap<String, Vec<Vec<FieldDecl>>> = struct_definitions(&code)
        .into_iter()
        .map(|(name, fields)| (name, vec![fields]))
        .collect();
    let (_, owner) = definitions
        .iter()
        .find(|(name, _)| name == "Owner")
        .expect("Owner is parsed");
    let open: Vec<String> = open_slots(&structs, owner)
        .into_iter()
        .map(|(field, _)| field)
        .collect();
    assert_eq!(open, ["open", "raw", "mode", "memo", "debug"]);
}
