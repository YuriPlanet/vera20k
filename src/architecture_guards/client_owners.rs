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
//! - [`app_state_closures_are_pinned_per_file`]: the closures and callback
//!   types that hand the whole client to code that runs later only fall: a
//!   handler or a handler table takes the owners its handlers use, and what
//!   stays is the deferred continuations (`ShellExitThen`) that rebuild
//!   several owners at once, which the frame loop runs.
//! - [`client_cells_are_pinned_per_file_with_a_reason`]: a `RefCell`,
//!   `Cell`, `OnceCell`, `LazyCell`, `UnsafeCell` or `thread_local!` stays
//!   only for a stated reason, and [`CELLS_TO_REMOVE`], the cells that only
//!   get around a shared borrow of their owner or keep state out of it, is
//!   empty.
//! - [`client_statics_are_pinned_per_file_and_kind_with_a_reason`]: a
//!   `static` stays only for a stated reason (immutable data built once, a
//!   process input read once, a service the process has one of), and
//!   [`STATICS_TO_REMOVE`], client state kept in a global instead of its
//!   owner, is empty.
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
use std::sync::OnceLock;

use super::shared_state::std_cell_uses;
use super::{
    CallKind, ENGINE, FieldDecl, FnSpan, blank_comments_and_literals, call_at, closing,
    count_identifier, fn_at, ident_before, impl_blocks, is_ident_byte, owner_type_verdict,
    production_files_in, slot_base_type, source_files, split_top_level, strip_test_items,
    struct_definitions, test_gated_files, trait_blocks, visibility_precedes,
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
pub(super) fn client_files() -> Vec<(&'static str, &'static str)> {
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
        let takers = app_state_takers(code, &visible_names(&names, file));
        if !takers.is_empty() {
            found.insert(file, (code, takers));
        }
    }
    assert_sorted(
        APP_STATE_TAKERS.iter().map(|&(file, _)| file),
        "APP_STATE_TAKERS",
    );
    let (changes, lines) =
        exact_pin_changes(&found, APP_STATE_TAKERS, |file| format!("\"{file}\""));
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
    ("app/frontend/status_screen.rs", 1),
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

/// Closures and callback types that hand the whole client to code that runs
/// later, by file, pinned exactly. What names `AppState` is what names it
/// for [`APP_STATE_TAKERS`]: itself, an alias or rename of it, or a type that
/// holds it. What counts:
///
/// - each `Fn`, `FnMut`, `FnOnce` or `fn` pointer type whose own parameters
///   name it, wherever it is written: an alias (`type ShellExitThen =
///   Box<dyn FnOnce(&mut AppState)>`), a parameter (`then: impl FnOnce(&mut
///   AppState)`), a binding or a closure's parameter;
/// - each closure with a parameter typed so (`|state: &mut AppState| ..`);
/// - each other closure written where such a callback is expected: as the
///   argument of a function, method, tuple struct or tuple variant whose
///   parameter there is one or holds one (`then: ShellExitThen`), or in the
///   value of a `let`, `const` or `static` typed so (a handler table),
///   through `Box::new`, `Rc::new`, `Arc::new`, `Some`, `Ok`, `Err`,
///   tuples, arrays and blocks. A closure in another closure's body counts
///   only by where it is itself.
///
/// Calls find their function by its name. Closures are not followed into a
/// parameter whose type is a generic bounded by such a callback, nor into a
/// return value; the callback type written there counts.
#[test]
fn app_state_closures_are_pinned_per_file() {
    let ClosureScan { callbacks, found } = client_closure_scan();
    assert_sorted(
        APP_STATE_CLOSURES.iter().map(|&(file, _)| file),
        "APP_STATE_CLOSURES",
    );
    let (changes, lines) =
        exact_pin_changes(found, APP_STATE_CLOSURES, |file| format!("\"{file}\""));
    assert!(
        changes.is_empty(),
        "closures and callback types over AppState, through the callback names \
         {callbacks:?}, by file (pinned -> found [kind:line]):\n{}\n\
         More: new code hands the whole client to code that runs later. Give the handler \
         a callback over the owners or parts it uses, or return what must happen as data \
         for its caller to apply. Only a deferred continuation that rebuilds several owners \
         at once, as the module doc of src/architecture_guards/client_owners.rs names them, \
         may hold it.\n\
         Fewer: lower the pin, so the ratchet keeps them out.\n\
         Lines for APP_STATE_CLOSURES (sorted by file):\n{}",
        changes.join("\n"),
        lines.join("\n")
    );
}

/// Each client file's count of closures and callback types over AppState.
#[rustfmt::skip]
const APP_STATE_CLOSURES: &[(&str, usize)] = &[
    ("app/diagnostics/shell_capture/movies.rs", 8),
    ("app/diagnostics/shell_capture/movies/lan.rs", 8),
    ("app/diagnostics/shell_capture/movies/lan/live/battle.rs", 2),
    ("app/diagnostics/shell_capture/movies/wol.rs", 3),
    ("app/diagnostics/shell_capture/movies/wol/driver.rs", 6),
    ("app/diagnostics/shell_capture/movies/wol/lobby.rs", 7),
    ("app/diagnostics/shell_capture/movies/wol/my_info.rs", 1),
    ("app/diagnostics/shell_capture/movies/wol/options.rs", 1),
    ("app/diagnostics/shell_capture/movies/wol/pages.rs", 3),
    ("app/diagnostics/shell_capture/movies/wol/test_service.rs", 3),
    ("app/diagnostics/shell_capture/skirmish.rs", 3),
    ("app/diagnostics/tactical_capture/map_observation/drive.rs", 3),
    ("app/diagnostics/tactical_capture/map_observation/input.rs", 1),
    ("app/frontend/shell_transition.rs", 1),
    ("app/handler.rs", 30),
    ("app/input/keyboard.rs", 1),
    ("app/lan_service.rs", 1),
    ("app/lan_service/online.rs", 1),
    ("app/shell_campaign.rs", 2),
    ("app/shell_lan.rs", 3),
    ("app/shell_main_menu.rs", 9),
    ("app/shell_menu.rs", 1),
    ("app/shell_mods.rs", 1),
    ("app/shell_movies_credits.rs", 7),
    ("app/shell_network_setup/actions.rs", 1),
    ("app/shell_network_setup/service.rs", 2),
    ("app/shell_random_map.rs", 3),
    ("app/shell_saved_games.rs", 1),
    ("app/shell_skirmish.rs", 7),
    ("app/shell_wol.rs", 16),
    ("app/shell_wol/buddy.rs", 1),
    ("app/shell_wol/lobby.rs", 5),
    ("app/shell_wol/lobby/join.rs", 1),
    ("app/shell_wol/login.rs", 1),
    ("app/shell_wol/my_info.rs", 1),
    ("app/shell_wol/options.rs", 4),
    ("app/shell_wol/persona.rs", 3),
    ("app/updater/mod.rs", 1),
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
    let mut found: BTreeMap<&str, (usize, String)> = BTreeMap::new();
    for &(file, code) in &files {
        let uses = cell_uses(code, &visible(&names, file));
        if !uses.is_empty() {
            found.insert(file, (uses.values().sum(), format!(" {uses:?}")));
        }
    }
    let kept: Vec<_> = KEPT_CELLS
        .iter()
        .map(|(file, count, why)| (*file, *count, why))
        .collect();
    let remove: Vec<_> = CELLS_TO_REMOVE
        .iter()
        .map(|(file, count, why)| (*file, *count, why))
        .collect();
    let (changes, lines) = reasoned_pin_changes(
        &found,
        [
            ("KEPT_CELLS", kept.as_slice()),
            ("CELLS_TO_REMOVE", remove.as_slice()),
        ],
        |file| format!("\"{file}\""),
    );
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
    ("app/graphics_recovery.rs", 4, BROWSER_GPU),
    ("app/initialize.rs", 5, BROWSER_GPU),
    ("app/loading/init.rs", 1, FN_CALLBACK),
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
    ("app/renderer_state.rs", 4, VISITOR_FRAME),
    ("app/ui_modules/tree.rs", 3, PAINT_STATE),
    ("render/batch.rs", 2, SHARED_CAMERA),
    ("render/bit_font.rs", 11, SHARED_FONT),
    ("render/screenshot.rs", 2, SHELL_COMPOSITION),
    ("render/unit_atlas.rs", 5, FIRST_USE_PICTURES),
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
const VISITOR_FRAME: Why = Why(
    "VISITOR_FRAME",
    "this frame's posed bodies and declared models (`UnitFrameCaches`), which the unit and \
     building visitors, alive at once over the shared renderer, write; they go with the \
     `LENT_CELL` visitors",
);
const SHARED_CAMERA: Why = Why(
    "SHARED_CAMERA",
    "the batch camera's last upload, which every shell, loading and match pass writes through \
     the `&BatchRenderer` it draws with; a map load's progress repaints write it while the \
     load holds the same renderer for its uploads (`FreshMapLoadServices`)",
);
const SHARED_FONT: Why = Why(
    "SHARED_FONT",
    "the text engine, squeeze and raster of the one `&BitFont` that every layout measures with \
     and every text pass draws with, over a hundred functions in about fifty files",
);
const SHELL_COMPOSITION: Why = Why(
    "SHELL_COMPOSITION",
    "the presented-frame cache, which the shell composition stages through the \
     `&RendererState` that every shell page's paint holds",
);
const FIRST_USE_PICTURES: Why = Why(
    "FIRST_USE_PICTURES",
    "the unit atlas's pictures, drawn on first use by the Display-order visitors that share \
     the match presentation through `&`; they go with the `LENT_CELL` visitors",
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

/// The kinds a client `static` is pinned by, besides `static mut` and
/// `other`: the lazy and once cells, the locks, the channel ends and the
/// atomics. Every atomic, and any type named `Atomic..` from any crate, is
/// the one kind `Atomic*`.
const STATIC_KINDS: [&str; 23] = [
    "AtomicBool",
    "AtomicI16",
    "AtomicI32",
    "AtomicI64",
    "AtomicI8",
    "AtomicIsize",
    "AtomicPtr",
    "AtomicU16",
    "AtomicU32",
    "AtomicU64",
    "AtomicU8",
    "AtomicUsize",
    "Condvar",
    "Lazy",
    "LazyLock",
    "Mutex",
    "Once",
    "OnceCell",
    "OnceLock",
    "Receiver",
    "RwLock",
    "Sender",
    "SyncSender",
];

/// The client's `static` items, by file and kind, pinned exactly with a
/// reason: every `static` in production text, `static mut` and those in a
/// function or `macro_rules!` body included, but not those `thread_local!`
/// declares, which the cell guard pins. A static's kind is the first name
/// in its type that stands for one of [`STATIC_KINDS`] (itself, a type
/// alias or a `use .. as` rename), `static mut` for a mutable static, and
/// `other` for any other type: plain data, a foreign static, the global
/// allocator.
#[test]
fn client_statics_are_pinned_per_file_and_kind_with_a_reason() {
    let files = client_files();
    let names = standing_names(&files, &STATIC_KINDS, false);
    let mut statics: BTreeMap<(&str, &str), Vec<String>> = BTreeMap::new();
    for &(file, code) in &files {
        for (name, at, kind) in client_statics(code, &visible(&names, file)) {
            statics
                .entry((file, kind))
                .or_default()
                .push(format!("{name}:{}", line_of(code, at)));
        }
    }
    let found = statics
        .into_iter()
        .map(|(key, list)| (key, (list.len(), format!(" [{}]", list.join(", ")))))
        .collect();
    let (changes, lines) = static_pin_changes(&found, KEPT_STATICS, STATICS_TO_REMOVE);
    assert!(
        changes.is_empty(),
        "statics in the client, by file and kind (pinned -> found [name:line]):\n{}\n\
         A static is state that no owner holds and any code can reach: give it to the owner \
         that changes it, and pass that owner, or the value, to its readers. A static with a \
         real reason (immutable data built once, a process input read once, a service the \
         process has one of, such as the log or the panic hook, or the target of a callback \
         with no receiver to reach an owner) is pinned in KEPT_STATICS with that reason; one \
         that still has to move to its owner is pinned in STATICS_TO_REMOVE, with that owner \
         in a comment. A count that fell needs its pin lowered, and a file and kind with none \
         left leaves its list.\n\
         Lines to paste (src/architecture_guards/client_owners.rs, sorted by file and kind):\n{}",
        changes.join("\n"),
        lines.join("\n")
    );
}

/// Client statics that stay, by file and kind, with their reason.
#[rustfmt::skip]
const KEPT_STATICS: &[(&str, &str, usize, Why)] = &[
    ("app/cncnet.rs", "OnceLock", 5, PROCESS_INPUT),
    ("app/diagnostics/core_load.rs", "OnceLock", 1, PROCESS_INPUT),
    ("app/diagnostics/core_load.rs", "other", 1, FFI_STATIC),
    ("app/diagnostics/debug_overlays.rs", "Once", 1, LOG_ONCE),
    ("app/diagnostics/tactical_capture/manifest.rs", "Atomic*", 1, SERIAL),
    ("app/input/android_back.rs", "other", 1, NO_RECEIVER),
    ("app/input/android_mouse.rs", "Mutex", 1, NO_RECEIVER),
    ("app/input/chrome_input.rs", "Atomic*", 1, SERIAL),
    ("app/input/cursor.rs", "OnceLock", 1, PROCESS_INPUT),
    ("app/input/hotkeys/catalog.rs", "OnceLock", 1, BUILT_ONCE),
    ("app/match_runtime/frame_pacer.rs", "OnceLock", 1, PROCESS_INPUT),
    ("app/match_runtime/sim_host.rs", "OnceLock", 1, PROCESS_INPUT),
    ("app/match_runtime/sim_tick.rs", "Atomic*", 1, LOG_ONCE),
    ("app/persistence/mod.rs", "Atomic*", 1, SERIAL),
    ("app/persistence/startup_backend.rs", "Atomic*", 1, PANIC_HOOK),
    ("app/persistence/startup_backend.rs", "OnceLock", 2, PANIC_HOOK),
    ("app/presentation/health_templates.rs", "LazyLock", 1, BUILT_ONCE),
    ("app/presentation/instances/overlays.rs", "OnceLock", 1, PROCESS_INPUT),
    ("app/presentation/render/build_instances.rs", "Once", 1, LOG_ONCE),
    ("app/process_stats.rs", "OnceLock", 1, PROCESS_INPUT),
    ("app/system_dialog.rs", "Atomic*", 2, PANIC_HOOK),
    ("app/system_dialog.rs", "Mutex", 1, PANIC_HOOK),
    ("app/system_dialog.rs", "OnceLock", 1, PANIC_HOOK),
    ("asset_tools/canvas.rs", "OnceLock", 1, BUILT_ONCE),
    ("audio/events.rs", "Once", 1, LOG_ONCE),
    ("audio/theme.rs", "Mutex", 1, LOG_ONCE),
    ("main.rs", "other", 1, FFI_STATIC),
    ("render/batch.rs", "OnceLock", 1, PROCESS_INPUT),
    ("render/cursor_atlas.rs", "Atomic*", 1, SERIAL),
    ("render/gpu.rs", "Mutex", 1, PANIC_HOOK),
    ("render/gpu.rs", "OnceLock", 1, PANIC_HOOK),
    ("render/hd_switch.rs", "OnceLock", 2, PROCESS_INPUT),
    ("render/overlay_assets.rs", "OnceLock", 2, PROCESS_INPUT),
    ("render/overlay_atlas.rs", "OnceLock", 1, PROCESS_INPUT),
    ("render/text_audit.rs", "LazyLock", 1, LOG_ONCE),
    ("render/text_engine/fonts.rs", "other", 1, BUILT_ONCE),
    ("render/text_engine/web_fonts.rs", "Atomic*", 1, NO_RECEIVER),
    ("render/text_engine/web_fonts.rs", "LazyLock", 1, BUILT_ONCE),
    ("render/text_engine/web_fonts.rs", "Mutex", 1, NO_RECEIVER),
    ("render/text_engine/web_fonts.rs", "OnceLock", 1, NO_RECEIVER),
    ("render/vxl_normals.rs", "other", 2, BUILT_ONCE),
    ("render/vxl_raster.rs", "OnceLock", 1, BUILT_ONCE),
    ("render/wave_geometry.rs", "OnceLock", 1, BUILT_ONCE),
    ("touch_hud.rs", "LazyLock", 1, TOUCH_BRIDGE),
    ("ui/match_layout.rs", "LazyLock", 2, BUILT_ONCE),
    ("ui/shell/layout_data.rs", "OnceLock", 1, BUILT_ONCE),
    ("ui/wol_account.rs", "Atomic*", 1, SERIAL),
    ("web/sim_worker.rs", "OnceLock", 1, PANIC_HOOK),
    ("web/sim_worker.rs", "other", 1, FFI_STATIC),
];

/// Client statics that hold state an owner should hold, each with that
/// owner in a comment: a later chain gives each to it, until none is left.
#[rustfmt::skip]
const STATICS_TO_REMOVE: &[(&str, &str, usize, Why)] = &[
    ("i18n/mod.rs", "Atomic*", 3, PLAY_STATE), // `Strings`
    ("i18n/mod.rs", "LazyLock", 1, PLAY_STATE), // `Strings`
    ("render/hd_art.rs", "Atomic*", 1, OWNER_COPY), // PACK_AVAILABLE: `ProcessAssets` (the mod folder)
    ("render/locomotor_visual.rs", "Atomic*", 1, OWNER_COPY), // `PlatformState` (`GameConfig`'s `[graphics]`)
    ("render/vxl_raster.rs", "Atomic*", 2, OWNER_COPY), // `RendererState` (`hd_art_zoom` and the camera's zoom)
];

// Reasons to keep a static.
const BUILT_ONCE: Why = Why(
    "BUILT_ONCE",
    "immutable data built once from code or from files the build bundles: a table, a parsed \
     built-in file, compiled-in bytes",
);
const PROCESS_INPUT: Why = Why(
    "PROCESS_INPUT",
    "read once from what the process starts with and never changed after: an environment \
     switch, the page's launch setting, the core count, an OS handle, a clock's origin",
);
const SERIAL: Why = Why(
    "SERIAL",
    "a process-unique serial that only tells things apart; never saved, hashed or compared \
     across runs",
);
const LOG_ONCE: Why = Why(
    "LOG_ONCE",
    "keeps a warning or diagnostic from repeating in the log, process-wide as the log is",
);
const PANIC_HOOK: Why = Why(
    "PANIC_HOOK",
    "the panic hook, or the driver's device-loss callback, reads it: neither has a receiver \
     to reach an owner, and the hook runs on whichever thread panicked",
);
const NO_RECEIVER: Why = Why(
    "NO_RECEIVER",
    "filled from outside the frame loop by calls with no receiver to reach an owner: the \
     Android activity's, and the browser's fetch callbacks",
);
const FFI_STATIC: Why = Why(
    "FFI_STATIC",
    "a static that Rust or a foreign interface requires: the global allocator, a static the \
     OS or the page defines",
);
// Reasons to remove one.
const OWNER_COPY: Why = Why(
    "OWNER_COPY",
    "a copy of an owner's state (a setting, the mod in use, the frame's HD switches) kept in \
     a global because its readers do not hold that owner: pass them the value or the owner",
);
const PLAY_STATE: Why = Why(
    "PLAY_STATE",
    "client state that play changes, kept in a global instead of in its owner",
);

/// The client's owner structs whose slots are scanned, by file: AppState's
/// slot types (the guard checks they stay in step with AppState), and
/// the owners that most code takes in their owner's place: the match's
/// per-match parts (input, presentation, sound and diagnostics), the
/// skirmish and multiplayer pages' shared state, and the saved Options
/// profile. Render resources such as `GpuContext` are leaves: owner types
/// that `RendererState` holds.
#[rustfmt::skip]
const CLIENT_OWNERS: &[(&str, &str)] = &[
    ("app/audio_runtime.rs", "AppAudioRuntime"),
    ("app/device_loss.rs", "DeviceLoss"),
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
    ("app/process_exit.rs", "ProcessExit"),
    ("app/process_random.rs", "ProcessRandom"),
    ("app/renderer_state.rs", "RendererState"),
    ("app/startup.rs", "Startup"),
    ("app/state/platform.rs", "PlatformState"),
    ("app/strings.rs", "Strings"),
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
    ("FrontendState", "campaign_art"),
    ("FrontendState", "campaign_score_art"),
    ("FrontendState", "campaign_score_page"),
    ("FrontendState", "choose_map_last_mode_row"),
    ("FrontendState", "coop_score_page"),
    ("FrontendState", "credits_roll"),
    ("FrontendState", "external_launch"),
    ("FrontendState", "external_launch_error"),
    ("FrontendState", "external_progress"),
    ("FrontendState", "frontend_rules"),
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
pub(super) fn assert_sorted<K: Ord + std::fmt::Debug>(
    keys: impl IntoIterator<Item = K>,
    list: &str,
) {
    let keys: Vec<K> = keys.into_iter().collect();
    for pair in keys.windows(2) {
        assert!(
            pair[0] < pair[1],
            "{list} is out of order or repeats at {:?}: keep it sorted, one line per entry",
            pair[1]
        );
    }
}

/// What a scan found by key (a file, or a file and layer), as (text, its
/// finds as (label, offset)), against exact pins by key: (each changed key
/// with its pin, its count and its finds as `label:line`; the lines to
/// paste). `fields` spells a key as its pin line starts.
pub(super) fn exact_pin_changes<K: Copy + Ord, L: std::fmt::Display>(
    found: &BTreeMap<K, (&str, Vec<(L, usize)>)>,
    pins: &[(K, usize)],
    fields: impl Fn(K) -> String,
) -> (Vec<String>, Vec<String>) {
    let pinned: BTreeMap<K, usize> = pins.iter().copied().collect();
    let keys: BTreeSet<K> = found.keys().chain(pinned.keys()).copied().collect();
    let mut changes = Vec::new();
    let mut lines = Vec::new();
    for key in keys {
        let pin = pinned.get(&key).copied().unwrap_or(0);
        let finds = found.get(&key);
        let count = finds.map_or(0, |(_, finds)| finds.len());
        if count == pin {
            continue;
        }
        let list = finds.map_or(String::new(), |(code, finds)| {
            let list: Vec<String> = finds
                .iter()
                .map(|(label, at)| format!("{label}:{}", line_of(code, *at)))
                .collect();
            list.join(", ")
        });
        let named = fields(key);
        changes.push(format!("{named}: {pin} -> {count} [{list}]"));
        lines.push(if count == 0 {
            format!("delete ({named}, {pin}),")
        } else {
            format!("    ({named}, {count}),")
        });
    }
    (changes, lines)
}

/// What a scan found by key (a file, or a file and kind), as its count and
/// what to show for it, against the two lists of pins with a reason that
/// `lists` names (a key pinned in one): (each changed key with its pin and
/// what was found; the lines to paste). `fields` spells a key as its pin
/// line starts.
fn reasoned_pin_changes<K: Copy + Ord + std::fmt::Debug>(
    found: &BTreeMap<K, (usize, String)>,
    lists: [(&str, &[(K, usize, &Why)]); 2],
    fields: impl Fn(K) -> String,
) -> (Vec<String>, Vec<String>) {
    let mut pinned: BTreeMap<K, (usize, &Why, &str)> = BTreeMap::new();
    for (list, pins) in lists {
        assert_sorted(pins.iter().map(|&(key, _, _)| key), list);
        for &(key, count, why) in pins {
            let earlier = pinned.insert(key, (count, why, list));
            assert!(
                earlier.is_none(),
                "{} is pinned twice: keep one line",
                fields(key)
            );
        }
    }
    let keys: BTreeSet<K> = found.keys().chain(pinned.keys()).copied().collect();
    let mut changes = Vec::new();
    let mut lines = Vec::new();
    for key in keys {
        let (count, what) = found
            .get(&key)
            .map_or((0, ""), |(count, what)| (*count, what.as_str()));
        let named = fields(key);
        match pinned.get(&key) {
            Some(&(pin, _, _)) if pin == count => {}
            Some(&(pin, why, list)) => {
                changes.push(format!(
                    "{named}: {pin} -> {count}{what} ({list}, {}: {})",
                    why.0, why.1
                ));
                lines.push(if count == 0 {
                    format!("delete from {list}: ({named}, {pin}, {}),", why.0)
                } else {
                    format!("{list}: ({named}, {count}, {}),", why.0)
                });
            }
            None => {
                changes.push(format!("{named}: 0 -> {count}{what}"));
                lines.push(format!(
                    "{} or {}: ({named}, {count}, WHY), with WHY one of the reasons below those \
                     lists, or a new one",
                    lists[0].0, lists[1].0
                ));
            }
        }
    }
    (changes, lines)
}

/// [`reasoned_pin_changes`] for statics found by file and kind, against pin
/// lists shaped as [`KEPT_STATICS`] and [`STATICS_TO_REMOVE`] are.
fn static_pin_changes(
    found: &BTreeMap<(&'static str, &'static str), (usize, String)>,
    kept: &[(&'static str, &'static str, usize, Why)],
    remove: &[(&'static str, &'static str, usize, Why)],
) -> (Vec<String>, Vec<String>) {
    let kept: Vec<_> = kept
        .iter()
        .map(|(file, kind, count, why)| ((*file, *kind), *count, why))
        .collect();
    let remove: Vec<_> = remove
        .iter()
        .map(|(file, kind, count, why)| ((*file, *kind), *count, why))
        .collect();
    reasoned_pin_changes(
        found,
        [
            ("KEPT_STATICS", kept.as_slice()),
            ("STATICS_TO_REMOVE", remove.as_slice()),
        ],
        |(file, kind)| format!("\"{file}\", \"{kind}\""),
    )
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
    let seeds = targets
        .iter()
        .map(|&target| Stand {
            name: target.to_string(),
            target,
            file: None,
        })
        .collect();
    followed_names(files, seeds, holders, |_, text, known| {
        let text = without_callbacks(text);
        known
            .iter()
            .find(|stand| !uses_of(&text, &stand.name).is_empty())
            .map(|stand| stand.target)
    })
}

/// Every name that stands for a callback over the whole client in `files`,
/// `app_state` being the names that stand for `AppState`: a type alias
/// whose type is or holds such a callback ([`is_callback_type`]), and a
/// `use .. as` rename of one, followed as [`standing_names`] follows names.
fn callback_names<'a>(files: &[(&'a str, &'a str)], app_state: &[Stand<'a>]) -> Vec<Stand<'a>> {
    followed_names(files, Vec::new(), false, |file, text, known| {
        let known: Vec<&str> = known.iter().map(|stand| stand.name.as_str()).collect();
        is_callback_type(text, &visible_names(app_state, file), &known).then_some("callback")
    })
}

/// `seeds` and every name in `files` that stands for one of their targets,
/// until none is new: a type alias whose type `stands_for` (given the file,
/// the type and the names known there) gives a target, a `use .. as` rename
/// of a known name, and with `holders`, a struct or enum whose body
/// `stands_for` gives one.
fn followed_names<'a>(
    files: &[(&'a str, &'a str)],
    seeds: Vec<Stand<'a>>,
    holders: bool,
    stands_for: impl Fn(&str, &str, &[&Stand<'a>]) -> Option<&'static str>,
) -> Vec<Stand<'a>> {
    let mut names = seeds;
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
            let scope = |at: usize| (!visibility_precedes(code, at)).then_some(file);
            for &(name, at, aliased) in aliases.iter().chain(items) {
                if let Some(target) = stands_for(file, aliased, &visible) {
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

/// The names in `names` that `file` can use, as text.
fn visible_names<'n>(names: &'n [Stand<'_>], file: &str) -> Vec<&'n str> {
    visible(names, file)
        .into_iter()
        .map(|stand| stand.name.as_str())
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
pub(super) fn offset_in(code: &str, part: &str) -> usize {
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
    let mut blank = vec![false; text.len()];
    for (at, _, close) in callback_signatures(text) {
        let mut end = close + 1;
        let rest = text[end..].trim_start();
        if rest.starts_with("->") {
            end = type_end(text, text.len() - rest.len() + 2);
        }
        blank[at..end].fill(true);
    }
    text.char_indices()
        .map(|(at, c)| if blank[at] { ' ' } else { c })
        .collect()
}

/// The `Fn`, `FnMut`, `FnOnce` and `fn` pointer signatures in `text`, in
/// order: the offsets of the keyword and of the parentheses around its
/// arguments.
fn callback_signatures(text: &str) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for keyword in ["Fn", "FnMut", "FnOnce", "fn"] {
        for at in identifier_positions(text, keyword) {
            let after = text[at + keyword.len()..].trim_start();
            let open = text.len() - after.len();
            if !after.starts_with('(') {
                continue;
            }
            if let Some(close) = closing(text, open, b'(', b')') {
                out.push((at, open, close));
            }
        }
    }
    out.sort_unstable();
    out
}

/// Where each callback signature in `text` starts whose own arguments name
/// one of `names`; a callback among its arguments does not make it one.
fn callbacks_over(text: &str, names: &[&str]) -> Vec<usize> {
    callback_signatures(text)
        .into_iter()
        .filter(|&(_, open, close)| {
            let arguments = without_callbacks(&text[open + 1..close]);
            names
                .iter()
                .any(|name| count_identifier(&arguments, name) > 0)
        })
        .map(|(at, _, _)| at)
        .collect()
}

/// Whether type text `ty` is or holds a callback over one of `names`: a
/// signature whose own arguments name one, or a name in `callbacks`
/// outside any signature's arguments.
fn is_callback_type(ty: &str, names: &[&str], callbacks: &[&str]) -> bool {
    if !callbacks_over(ty, names).is_empty() {
        return true;
    }
    let plain = without_callbacks(ty);
    callbacks
        .iter()
        .any(|name| count_identifier(&plain, name) > 0)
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

/// The `static` items in production text `code`, but those `thread_local!`
/// declares: (name, offset of `static`, kind), the kind as
/// [`client_statics_are_pinned_per_file_and_kind_with_a_reason`] reads it,
/// with `kinds` the names that stand for [`STATIC_KINDS`]. A static whose
/// name and type do not read so counts as `?`, of kind `other`.
fn client_statics<'c>(code: &'c str, kinds: &[&Stand<'_>]) -> Vec<(&'c str, usize, &'static str)> {
    let thread_locals: Vec<(usize, usize)> = identifier_positions(code, "thread_local")
        .into_iter()
        .filter_map(|at| {
            let body = code[at + "thread_local".len()..]
                .strip_prefix('!')?
                .trim_start();
            let open = code.len() - body.len();
            let close = match body.bytes().next()? {
                b'{' => b'}',
                b'(' => b')',
                b'[' => b']',
                _ => return None,
            };
            Some((open, closing(code, open, code.as_bytes()[open], close)?))
        })
        .collect();
    identifier_positions(code, "static")
        .into_iter()
        .filter(|&at| {
            (at == 0 || code.as_bytes()[at - 1] != b'\'')
                && !thread_locals
                    .iter()
                    .any(|&(open, close)| open < at && at < close)
        })
        .map(|at| match typed_binding(code, at + "static".len()) {
            Some((true, name, _)) => (name, at, "static mut"),
            Some((false, name, (start, end))) => (name, at, static_kind(&code[start..end], kinds)),
            None => ("?", at, "other"),
        })
        .collect()
}

/// The kind of a static of type `ty`: the first name in it that stands for
/// one of [`STATIC_KINDS`] by `kinds`, every atomic as `Atomic*`, else
/// `other`.
fn static_kind(ty: &str, kinds: &[&Stand<'_>]) -> &'static str {
    ty.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .find_map(|word| {
            if word.starts_with("Atomic") {
                return Some("Atomic*");
            }
            let target = kinds.iter().find(|stand| stand.name == word)?.target;
            Some(if target.starts_with("Atomic") {
                "Atomic*"
            } else {
                target
            })
        })
        .unwrap_or("other")
}

/// The binding that a `let`, `const` or `static` keyword ending at `from`
/// in `code` declares, when it is a name with a type: (whether it is `mut`,
/// its name, where its type starts and ends).
fn typed_binding(code: &str, from: usize) -> Option<(bool, &str, (usize, usize))> {
    let (start, mut name) = identifier_at(code, from)?;
    let mutable = name == "mut";
    let mut end = start + name.len();
    if mutable {
        let (start, after) = identifier_at(code, end)?;
        (name, end) = (after, start + after.len());
    }
    let ty = code[end..].trim_start().strip_prefix(':')?;
    if ty.starts_with(':') {
        return None;
    }
    let start = code.len() - ty.len();
    Some((mutable, name, (start, type_end(code, start))))
}

/// Where the expression that starts at `from` in `code` ends: at one of
/// `stops` outside brackets, or before the bracket that closes around it.
fn expression_end(code: &str, from: usize, stops: &[u8]) -> usize {
    let mut depth = 0usize;
    for (offset, b) in code[from..].bytes().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' if depth == 0 => return from + offset,
            b')' | b']' | b'}' => depth -= 1,
            _ if depth == 0 && stops.contains(&b) => return from + offset,
            _ => {}
        }
    }
    code.len()
}

/// What in production text `code` hands the whole client to code that runs
/// later, as [`app_state_closures_are_pinned_per_file`] counts it, with
/// `names` standing for `AppState`, `callbacks` for a callback over it and
/// `slots` the parameters that take one: each callback type as `callback`
/// and each closure as `closure`, with its offset, in order.
fn app_state_closures(
    code: &str,
    names: &[&str],
    callbacks: &[&str],
    slots: &BTreeMap<&str, Vec<(usize, bool)>>,
) -> Vec<(&'static str, usize)> {
    let mut out: Vec<(&'static str, usize)> = callbacks_over(code, names)
        .into_iter()
        .map(|at| ("callback", at))
        .collect();
    let (closures, parents) = closures(code);
    let bindings = callback_bindings(code, names, callbacks);
    for closure in &closures {
        let params = without_callbacks(closure.params);
        if names.iter().any(|name| count_identifier(&params, name) > 0)
            || expects_callback(code, closure, &parents, &bindings, slots)
        {
            out.push(("closure", closure.at));
        }
    }
    out.sort_unstable_by_key(|&(_, at)| at);
    out
}

/// What [`app_state_closures_are_pinned_per_file`] finds in `files` (path
/// from `src/`, production text).
pub(super) struct ClosureScan<'a> {
    /// The names of callback types over AppState it went through.
    pub(super) callbacks: Vec<String>,
    /// Each file's text and its closures and callback types over AppState,
    /// as (`closure` or `callback`, offset).
    pub(super) found: BTreeMap<&'a str, (&'a str, Vec<(&'static str, usize)>)>,
}

/// [`app_state_closures`] of each of `files` (path from `src/`, production
/// text), through the names that stand for AppState in any of them.
pub(super) fn closure_scan<'a>(files: &[(&'a str, &'a str)]) -> ClosureScan<'a> {
    let names = standing_names(files, &["AppState"], true);
    let callbacks = callback_names(files, &names);
    let slots = callback_slots(files, &names, &callbacks);
    let mut found = BTreeMap::new();
    for &(file, code) in files {
        let closures = app_state_closures(
            code,
            &visible_names(&names, file),
            &visible_names(&callbacks, file),
            &slots,
        );
        if !closures.is_empty() {
            found.insert(file, (code, closures));
        }
    }
    ClosureScan {
        callbacks: callbacks.into_iter().map(|stand| stand.name).collect(),
        found,
    }
}

/// [`closure_scan`] of the client's production files, once per test
/// process: this guard pins the closures, and the layer guard
/// (`client_layers.rs`) exempts the code inside them.
pub(super) fn client_closure_scan() -> &'static ClosureScan<'static> {
    static SCAN: OnceLock<ClosureScan<'static>> = OnceLock::new();
    SCAN.get_or_init(|| closure_scan(&client_files()))
}

/// Where each closure among `finds` (as [`app_state_closures`] lists them)
/// in `code` runs: from the `|` that opens its parameters to the end of its
/// body.
pub(super) fn closure_spans(code: &str, finds: &[(&str, usize)]) -> Vec<(usize, usize)> {
    finds
        .iter()
        .filter(|&&(kind, _)| kind == "closure")
        .filter_map(|&(_, at)| {
            let end = params_end(code, at + 1)?;
            Some((at, closure_body(code, end + 1).1))
        })
        .collect()
}

/// The parameters that take a callback over the whole client, by the name
/// a call uses: each `fn`'s, with whether the `fn` takes `self` (a method
/// call passes it before the arguments), and each tuple struct's and tuple
/// variant's fields, as (index, takes `self`). `names` stand for
/// `AppState`, and `callbacks` for a callback over it.
fn callback_slots<'a>(
    files: &[(&'a str, &'a str)],
    names: &[Stand<'a>],
    callbacks: &[Stand<'a>],
) -> BTreeMap<&'a str, Vec<(usize, bool)>> {
    let mut slots: BTreeMap<&'a str, Vec<(usize, bool)>> = BTreeMap::new();
    for &(file, code) in files {
        let (names, callbacks) = (visible_names(names, file), visible_names(callbacks, file));
        let mut add = |name: &'a str, types: Vec<&str>, takes_self: bool| {
            for (index, ty) in types.into_iter().enumerate() {
                if is_callback_type(ty, &names, &callbacks) {
                    slots.entry(name).or_default().push((index, takes_self));
                }
            }
        };
        for at in identifier_positions(code, "fn") {
            let Some(span) = fn_at(code, at) else {
                continue;
            };
            let params = split_top_level(span.params);
            let takes_self = params.first().is_some_and(|first| {
                first
                    .split(':')
                    .next()
                    .is_some_and(|pattern| count_identifier(pattern, "self") > 0)
            });
            let types = params
                .iter()
                .map(|param| param.split_once(':').map_or("", |(_, ty)| ty))
                .collect();
            add(span.name, types, takes_self);
        }
        for (name, fields) in tuple_fields(code) {
            add(name, fields, false);
        }
    }
    slots
}

/// The field types of each tuple struct and tuple variant in `code`, by the
/// name a call constructs it by.
fn tuple_fields(code: &str) -> Vec<(&str, Vec<&str>)> {
    let mut out = Vec::new();
    for (name, at, body) in type_items(code) {
        if body.is_empty() {
            continue;
        }
        if code.as_bytes()[offset_in(code, body) - 1] == b'(' {
            out.push((name, split_top_level(body)));
        } else if code[at..].starts_with("enum") {
            for variant in split_top_level(body) {
                let variant = without_attributes(variant);
                let Some((start, name)) = identifier_at(variant, 0) else {
                    continue;
                };
                let fields = variant[start + name.len()..].trim_start();
                if fields.starts_with('(') {
                    if let Some(close) = closing(fields, 0, b'(', b')') {
                        out.push((name, split_top_level(&fields[1..close])));
                    }
                }
            }
        }
    }
    out
}

/// `text` after its leading attributes.
fn without_attributes(text: &str) -> &str {
    let mut rest = text.trim_start();
    while rest.starts_with("#[") {
        let Some(close) = closing(rest, 1, b'[', b']') else {
            break;
        };
        rest = rest[close + 1..].trim_start();
    }
    rest
}

/// The values of the `let`, `const` and `static` bindings in `code` typed
/// as a callback over one of `names` or as a type that holds one (a handler
/// table): where each starts and ends.
fn callback_bindings(code: &str, names: &[&str], callbacks: &[&str]) -> Vec<(usize, usize)> {
    ["const", "let", "static"]
        .into_iter()
        .flat_map(|keyword| {
            identifier_positions(code, keyword)
                .into_iter()
                .map(move |at| at + keyword.len())
        })
        .filter_map(|from| {
            let (_, _, (start, end)) = typed_binding(code, from)?;
            (code.as_bytes().get(end) == Some(&b'=')
                && is_callback_type(&code[start..end], names, callbacks))
            .then(|| (end + 1, expression_end(code, end + 1, b";")))
        })
        .collect()
}

/// A closure with parameters in blanked `code`.
struct Closure<'c> {
    /// The offset of the `|` that opens its parameters.
    at: usize,
    params: &'c str,
    /// The bracket around it.
    around: Option<usize>,
    /// Where the body of the innermost closure around it starts.
    inside: Option<usize>,
}

/// The closures with parameters in blanked `code`, and each `(`, `[` and
/// `{` with the bracket around it, both in order.
fn closures(code: &str) -> (Vec<Closure<'_>>, Vec<(usize, Option<usize>)>) {
    let bytes = code.as_bytes();
    let mut found = Vec::new();
    let mut parents = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut bodies: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'(' | b'[' | b'{' => {
                parents.push((at, open.last().copied()));
                open.push(at);
            }
            b')' | b']' | b'}' => {
                open.pop();
            }
            b'|' if opens_closure(code, at) => {
                if let Some(end) = params_end(code, at + 1) {
                    while bodies.last().is_some_and(|&(_, stop)| stop <= at) {
                        bodies.pop();
                    }
                    found.push(Closure {
                        at,
                        params: &code[at + 1..end],
                        around: open.last().copied(),
                        inside: bodies.last().map(|&(start, _)| start),
                    });
                    bodies.push(closure_body(code, end + 1));
                    at = end;
                }
            }
            _ => {}
        }
        at += 1;
    }
    (found, parents)
}

/// Whether the `|` at `at` in blanked `code` opens a closure's parameters:
/// it starts an operand (after an opening bracket, a separator, `=`, a match
/// arm's `=>`, an attribute, `&`, `move`, `mut` or `return`), rather than
/// being the operator of an `|` or `||`.
fn opens_closure(code: &str, at: usize) -> bool {
    let bytes = code.as_bytes();
    if bytes.get(at + 1) == Some(&b'|') || (at > 0 && bytes[at - 1] == b'|') {
        return false;
    }
    let head = code[..at].trim_end();
    match head.as_bytes().last() {
        Some(b'(' | b'[' | b'{' | b',' | b';' | b'&') => true,
        Some(b'>') => head.ends_with("=>"),
        Some(b'=') => !["==", "!=", "<=", ">="]
            .iter()
            .any(|operator| head.ends_with(operator)),
        Some(b':') => !head.ends_with("::"),
        Some(b']') => {
            let mut depth = 0usize;
            head.bytes()
                .enumerate()
                .rev()
                .find(|&(_, b)| {
                    match b {
                        b']' => depth += 1,
                        b'[' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })
                .is_some_and(|(open, _)| head[..open].ends_with('#'))
        }
        _ => ident_before(head, head.len())
            .is_some_and(|word| ["move", "mut", "return"].contains(&word)),
    }
}

/// The offset of the `|` that closes closure parameters starting at `from`
/// in `code`, outside brackets.
fn params_end(code: &str, from: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut prev = 0u8;
    for (offset, b) in code[from..].bytes().enumerate() {
        match b {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if prev == b'-' => {}
            b')' | b']' | b'}' | b'>' => depth = depth.checked_sub(1)?,
            b'|' if depth == 0 => return Some(from + offset),
            _ => {}
        }
        prev = b;
    }
    None
}

/// Where the body of a closure whose parameters close before `from` in
/// `code` starts and ends: a block, after any return type, or an
/// expression up to the `,` or `;` after it.
fn closure_body(code: &str, from: usize) -> (usize, usize) {
    let rest = code[from..].trim_start();
    let start = code.len() - rest.len();
    if rest.starts_with("->") || rest.starts_with('{') {
        if let Some(open) = rest.find('{').map(|open| start + open) {
            let end = closing(code, open, b'{', b'}').map_or(code.len(), |close| close + 1);
            return (open, end);
        }
    }
    (start, expression_end(code, start, b",;"))
}

/// The bracket around the bracket that opens at `open`, from the list
/// [`closures`] makes.
fn parent_of(parents: &[(usize, Option<usize>)], open: usize) -> Option<usize> {
    let index = parents.binary_search_by_key(&open, |&(at, _)| at).ok()?;
    parents[index].1
}

/// Whether `closure` in `code` is written where a callback over the whole
/// client is expected. Out from it through `Box::new`, `Rc::new`,
/// `Arc::new`, `Some`, `Ok`, `Err`, tuples, arrays and blocks, it is the
/// argument of a call whose parameter there is in `slots`, or it is within
/// one of the binding values in `bindings`. Any other call, an index or the
/// body of a closure around it ends the walk.
fn expects_callback(
    code: &str,
    closure: &Closure<'_>,
    parents: &[(usize, Option<usize>)],
    bindings: &[(usize, usize)],
    slots: &BTreeMap<&str, Vec<(usize, bool)>>,
) -> bool {
    let value = bindings
        .iter()
        .filter(|&&(start, end)| start <= closure.at && closure.at < end)
        .map(|&(start, _)| start)
        .max();
    let (mut inner, mut around) = (closure.at, closure.around);
    while let Some(open) = around {
        if closure.inside.is_some_and(|body| open <= body) {
            return false;
        }
        if value.is_some_and(|start| open < start) {
            return true;
        }
        match code.as_bytes()[open] {
            b'(' => {
                let keywords = ["break", "if", "in", "let", "match", "return", "while"];
                if let Some(call) =
                    call_at(code, open).filter(|call| !keywords.contains(&call.name.as_str()))
                {
                    let wraps = match &call.kind {
                        CallKind::Assoc(ty) if call.name == "new" => {
                            ["Arc", "Box", "Rc"].contains(&ty.as_str())
                        }
                        _ => ["Err", "Ok", "Some"].contains(&call.name.as_str()),
                    };
                    if !wraps {
                        let index = argument_index(&code[open + 1..inner]);
                        let receiver = usize::from(call.kind == CallKind::Method);
                        return slots.get(call.name.as_str()).is_some_and(|params| {
                            params.iter().any(|&(param, takes_self)| {
                                param == index + receiver * usize::from(takes_self)
                            })
                        });
                    }
                }
            }
            b'[' if is_index(code, open) => return false,
            _ => {}
        }
        inner = open;
        around = parent_of(parents, open);
    }
    false
}

/// Whether the `[` at `open` in `code` indexes what precedes it, rather than
/// opening an array.
fn is_index(code: &str, open: usize) -> bool {
    let head = code[..open].trim_end();
    head.ends_with(|c: char| c.is_ascii_alphanumeric() || "_)]?".contains(c))
        && ident_before(head, head.len())
            .is_none_or(|word| !["in", "mut", "return"].contains(&word))
}

/// Which argument `before`, an argument list from its `(` up to that
/// argument, ends in: its count of commas outside brackets.
fn argument_index(before: &str) -> usize {
    let mut depth = 0usize;
    let mut index = 0;
    for b in before.bytes() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => index += 1,
            _ => {}
        }
    }
    index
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

#[test]
fn static_scan_reads_kinds_through_aliases_and_skips_thread_locals() {
    let source = r#"
use std::sync::Mutex as Lock;
use std::sync::atomic::{AtomicBool, AtomicU64 as Counter};
type Table = std::sync::OnceLock<Vec<u8>>;
static FLAG: AtomicBool = AtomicBool::new(false);
static COUNT: Counter = Counter::new(0);
pub(crate) static LOCKED: Lock<Vec<u8>> = Lock::new(Vec::new());
static TABLE: Table = Table::new();
static PAIRS: [(&str, std::sync::OnceLock<u8>); 1] = [("a", std::sync::OnceLock::new())];
static FLOAT: atomic_float::AtomicF32 = atomic_float::AtomicF32::new(0.0);
static mut RAW: u8 = 0;
static NAME: &'static str = "vera";
extern "C" { static environ: *const *const u8; }
fn local(text: &'static str) { static ONCE: std::sync::Once = std::sync::Once::new(); }
thread_local! { static SCRATCH: Vec<u8> = Vec::new(); }
// static COMMENTED: u8 = 0;
#[cfg(test)]
static FIXTURE: u8 = 0;
#[cfg(target_os = "android")]
static QUEUE: Lock<Vec<u8>> = Lock::new(Vec::new());
"#;
    let production = strip_test_items(source, &blank_comments_and_literals(source));
    let files = [("app/scan.rs", production.as_str())];
    let names = standing_names(&files, &STATIC_KINDS, false);
    let found: Vec<(&str, &str)> = client_statics(&production, &visible(&names, "app/scan.rs"))
        .into_iter()
        .map(|(name, _, kind)| (name, kind))
        .collect();
    assert_eq!(
        found,
        [
            ("FLAG", "Atomic*"),
            ("COUNT", "Atomic*"),
            ("LOCKED", "Mutex"),
            ("TABLE", "OnceLock"),
            ("PAIRS", "OnceLock"),
            ("FLOAT", "Atomic*"),
            ("RAW", "static mut"),
            ("NAME", "other"),
            ("environ", "other"),
            ("ONCE", "Once"),
            ("QUEUE", "Mutex"),
        ],
        "{production}"
    );
}

#[test]
fn static_pins_flag_new_and_stale_statics() {
    let found = BTreeMap::from([
        (("app/kept.rs", "OnceLock"), (2, " [A:3, B:4]".to_string())),
        (("app/new.rs", "Mutex"), (1, " [QUEUE:7]".to_string())),
    ]);
    let kept = [
        ("app/kept.rs", "OnceLock", 2, BUILT_ONCE),
        ("app/stale.rs", "Atomic*", 1, SERIAL),
    ];
    let (_, lines) = static_pin_changes(&found, &kept, &[]);
    assert_eq!(
        lines,
        [
            "KEPT_STATICS or STATICS_TO_REMOVE: (\"app/new.rs\", \"Mutex\", 1, WHY), with WHY \
             one of the reasons below those lists, or a new one",
            "delete from KEPT_STATICS: (\"app/stale.rs\", \"Atomic*\", 1, SERIAL),",
        ]
    );
}

#[test]
fn closure_scan_counts_callbacks_and_closures_over_app_state() {
    // Each line's trailing comment names what the scan counts on it.
    let source = r#"
pub(crate) type Then = Box<dyn FnOnce(&mut AppState)>; // callback
type Pair = (fn(&mut AppState), fn(&mut AppState, bool)); // callback callback
type Plain = fn(u8);
pub(crate) enum Step { Leave(u8, Then), Now(Then) }
pub(crate) struct Deferred(Then);
pub(crate) struct App { state: AppState }
fn leave(state: &mut AppState, kind: u8, then: impl FnOnce(&mut AppState) + 'static) {} // callback
fn begin(state: &mut AppState, then: Then) {}
impl Runner { fn queue(&mut self, then: Then) {} }
fn uses(state: &mut AppState, runner: &mut Runner, items: Vec<u8>) {
    leave(state, 1, |state| state.close()); // closure
    leave(state, 2, move |state| { // closure
        let ids: Vec<u8> = items.iter().map(|item| item + 1).collect();
        begin(state, Box::new(|state| state.open(ids))); // closure
    });
    Step::Now(Box::new(|state| state.open())); // closure
    Step::Leave(3, Box::new(move |state| state.open())); // closure
    Deferred(Box::new(|state| state.open())); // closure
    runner.queue(Box::new(|state| state.open())); // closure
    let typed = |state: &mut AppState| state.open(); // closure
    let held = |app: &mut App| app.run(); // closure
    let pointer = |run: fn(&mut AppState)| run; // callback
    let polls: &[fn(&mut AppState) -> Option<u8>] = &[ // callback
        #[cfg(target_os = "linux")]
        |state| state.recheck(), // closure
        |state| { // closure
            state.poll();
            None
        },
    ];
    let pair: Option<Pair> = match items.len() {
        0 => Some((|state| state.hover(), |state, down| state.press(down))), // closure closure
        _ => None,
    };
    let plain: Plain = |byte| ();
    let count = items.iter().filter(|item| **item > 0).count();
    let flags = items[0] | items[1];
    other(state, |state| state.open());
}
#[cfg(test)]
fn fixture(state: &mut AppState) { leave(state, 1, |state| state.open()); }
"#;
    let production = strip_test_items(source, &blank_comments_and_literals(source));
    let files = [("app/scan.rs", production.as_str())];
    let names = standing_names(&files, &["AppState"], true);
    let callbacks = callback_names(&files, &names);
    let mut callback_list = visible_names(&callbacks, "app/scan.rs");
    callback_list.sort_unstable();
    assert_eq!(callback_list, ["Pair", "Then"]);
    let slots = callback_slots(&files, &names, &callbacks);
    let found: Vec<(&str, usize)> = app_state_closures(
        &production,
        &visible_names(&names, "app/scan.rs"),
        &callback_list,
        &slots,
    )
    .into_iter()
    .map(|(kind, at)| (kind, line_of(&production, at)))
    .collect();
    let expected: Vec<(&str, usize)> = source
        .lines()
        .enumerate()
        .flat_map(|(index, line)| {
            let marks = line.split_once("// ").map_or("", |(_, marks)| marks);
            marks.split_whitespace().map(move |mark| (mark, index + 1))
        })
        .collect();
    assert_eq!(found, expected, "{production}");
}
