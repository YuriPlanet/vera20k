//! Guards for state shared across threads or changed through `&`: every
//! entry into the worker pool says what its tasks do about the shared cell
//! Dummy, simulation state behind a lock, a cell or an atomic is pinned with
//! its reason, and `Deref` stays for smart pointers and guards.
//!
//! The scans read production text: [`strip_test_items`] drops `#[cfg(test)]`
//! items and `#[cfg(any(test, feature = "test-support"))]` ones, since only
//! the client crate's dev-dependency turns test-support on and no game build
//! compiles those seams. Items gated otherwise stay scanned.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    ENGINE, blank_comments_and_literals, closing, count_identifier, engine_production_files,
    production_files_in, source_files, src_root, strip_test_items, test_gated_files,
};

/// Identifiers that enter the worker pool: the `sim::parallel` module (any
/// path to it names it), the entity store's pooled walks, rayon itself and
/// `std::thread`.
const POOL_ENTRIES: &[&str] = &[
    "parallel",
    "par_select",
    "par_map",
    "par_filter_map",
    "rayon",
    "thread",
];

/// Mentions of [`POOL_ENTRIES`] in production text `code`.
fn pool_entry_count(code: &str) -> usize {
    POOL_ENTRIES
        .iter()
        .map(|entry| count_identifier(code, entry))
        .sum()
}

/// Every engine or radar production file that enters the worker pool, with its count
/// of entry mentions and what its pooled tasks do about the shared cell
/// Dummy (`map::resolved_terrain::SharedCellDummy`). No pooled task writes
/// the Dummy's other words: every writer of them takes `&mut` of the grid,
/// an overlay, smudge or occupation owner or the Simulation, or runs at map
/// load on a Dummy no task holds, and a task holds only `&` borrows of the
/// world (`for_each_mut` hands out its own items).
const POOL_ENTRY_PINS: &[(&str, usize, &str)] = &[
    (
        "app/presentation/display_members.rs",
        1,
        "never stamps the Dummy: each run's Display members are filed from the \
         frame's records and stored coordinates, an anim's owner through \
         `object_get_coords`, which reads cells by index",
    ),
    (
        "app/presentation/frame.rs",
        3,
        "Display order and anim coordinates read captured positions. Scene queries are detached and a retired frame is dropped on the pool.",
    ),
    (
        "app/presentation/frame/records.rs",
        1,
        "Frame records use the isolated cell query held by the capture.",
    ),
    (
        "app/presentation/sidebar_render.rs",
        1,
        "never stamps the Dummy: the objects' loop-sound coordinates are stored \
         positions and `object_get_coords`, which reads cells by index",
    ),
    (
        "assets/mix_archive.rs",
        1,
        "never looks a cell up: a read-ahead thread touches a mapped file's pages",
    ),
    (
        "headless_scenario/ai_batch.rs",
        2,
        "batch workers launch independent benchmark processes and collect exit results. They never access a simulation or its cells.",
    ),
    (
        "map/rmg/build.rs",
        1,
        "never looks a cell up: Fair Starts' candidate maps generate on random-map \
         scratch before any terrain grid exists",
    ),
    (
        "net/udp.rs",
        7,
        "never looks a cell up: the LAN socket's I/O worker moves packets",
    ),
    (
        "render/radar/minimap.rs",
        1,
        "isolated: each worker lazily retains its own `NativeCellQuery::isolated`; \
         only updates whose cells and retained navigation identity cannot read or \
         stamp the Dummy enter the pool",
    ),
    (
        "sim/anim_class/parallel_anim.rs",
        1,
        "never looks a cell up: Phase 4b pure Anim evaluation reads only AnimStore, \
         PendingDeleteQueue, and AnimTypeRuntimeConfig, deferring cell/world anims",
    ),
    ("sim/base/lib.rs", 1, "re-exports the `parallel` module"),
    ("sim/execution/lib.rs", 1, "declares the `parallel` module"),
    (
        "sim/combat/greatest_threat.rs",
        1,
        "detached: `flat_scores` scores each candidate inside `detached_stamps` and \
         scores the list again one by one when any candidate stamped",
    ),
    (
        "sim/anim_class/store.rs",
        1,
        "Disjoint animation clock runs update local counters and ids without cell queries. \
         Events still run on the simulation thread.",
    ),
    (
        "sim/combat/parallel_bullets.rs",
        1,
        "detached: Phase 4a projectile flight and collision probing wraps every task \
         in `detached_stamps` and defers any bullet that stamped or targeted DummyCell",
    ),
    (
        "sim/combat/parallel_fire/changes.rs",
        1,
        "Each worker detaches the shared cell before planning cadence and firing. A stamp \
         forces the ordered visit.",
    ),
    (
        "sim/entity_store/walks.rs",
        6,
        "Defines the three parallel entity walks. The paired picture columns read the same components.",
    ),
    (
        "sim/entity_store/indexes.rs",
        1,
        "The debug membership check reads held animations only.",
    ),
    (
        "sim/entity_store/ground_motion.rs",
        1,
        "Only disjoint entity rows, their local motion and precomputed updates are \
         accessed. There is no map input.",
    ),
    (
        "sim/entity_store/rest.rs",
        1,
        "mark_resting_after_pass reads entity rows and types. The Behind indicator \
         reads a real bridge deck via `native_fixed_cell_index` and ground via \
         `ground_fields_at`. Both return None off the map without stamping the Dummy.",
    ),
    (
        "sim/ext_modules/offline_async.rs",
        11,
        "never looks a cell up: an off-thread guest reads an owned snapshot of what its seat \
         sees and hands back proposals the game thread checks",
    ),
    (
        "sim/ext_modules/offline_async/external_bridge.rs",
        6,
        "never looks a cell up: the bridge threads move the same snapshots and proposals \
         through a program's pipes",
    ),
    (
        "sim/ext_modules/offline_async/player_worker.rs",
        1,
        "never looks a cell up: wakes the Copilot's worker",
    ),
    (
        "sim/house_threat.rs",
        1,
        "detached: each threat contribution runs inside `detached_stamps`, and the \
         census walks one by one when any stamped",
    ),
    (
        "sim/houses.rs",
        1,
        "each worker clones one house for the presentation copy without looking up a cell",
    ),
    ("sim/mod.rs", 1, "declares the `parallel` module"),
    (
        "sim/movement/foot_approach.rs",
        1,
        "detached: parallel `ApproachBatch` ring-search precompute wraps every task \
         in `detached_stamps` and drops any task that stamped",
    ),
    (
        "sim/movement/parallel_pass/stream.rs",
        1,
        "A worker checks every movement decision in scope_stamps and defers the visit if \
         it stamped a cell.",
    ),
    (
        "sim/movement/path_batch.rs",
        1,
        "Each batched search is detached. Concurrent actor work is covered by world/actor_pass.rs.",
    ),
    (
        "sim/movement/path_schedule.rs",
        3,
        "The worker selects route requests from ordered registrations and cursors alone. \
         Parallel slot-range enlist reads the same immutable registrations and slot map \
         and writes only its own scratch. Map synchronization stays on the caller.",
    ),
    (
        "sim/parallel.rs",
        15,
        "the pool builder configures worker stacks and names, pool_threads \
         reports the pool size, and tasks run at their pinned callers",
    ),
    (
        "sim/pathfinding/lib.rs",
        1,
        "re-exports `parallel` from vera20k-sim-base",
    ),
    (
        "sim/pathfinding/zone_build.rs",
        2,
        "never looks a cell up: zone rows build over plain arrays, and the bridge \
         redirect reads cells with `cell()`, which answers `None` off the map",
    ),
    (
        "sim/secret_lab.rs",
        1,
        "never looks a cell up: the filter reads each building's type in the rules",
    ),
    (
        "sim/replay/archive.rs",
        2,
        "never looks a cell up: the thread compresses a match's packed minutes, \
         which hold no reference to the world",
    ),
    (
        "sim/snapshot.rs",
        1,
        "never looks a cell up: the layout trace decodes made-up values on a \
         thread of its own, for its stack",
    ),
    (
        "sim/particles/gas/flight.rs",
        2,
        "Vertical motion reads regular interior indices only. Destination probes track \
         detached touches and fall back to the ordered visit.",
    ),
    (
        "sim/particles/smoke.rs",
        1,
        "Each system prepares its local members inside detached_touches. A touch retains \
         the full ordered visit.",
    ),
    (
        "sim/pathfinding/zone_map_history.rs",
        3,
        "Workers project missing movement rows from stored arrays and hash zone, block \
         and component data by index. Neither task queries the fallback cell.",
    ),
    (
        "sim/team_script_vm/parallel_team.rs",
        1,
        "Recruit indexing reads object and team fields without looking up cells.",
    ),
    (
        "sim/team_script_vm/parallel_team/pages.rs",
        1,
        "Team centers and patrol scans run in separate detached scopes on the same \
         worker. A stamped answer falls back to the ordered turn.",
    ),
    (
        "sim/vera_commander/mod.rs",
        1,
        "detached: each due house's commander analysis runs inside \
         `terrain.detach_cell_dummy()` unconditionally on an immutable \
         `&Simulation` and commits results serially in house order",
    ),
    (
        "sim/vera_commander/view.rs",
        1,
        "Each worker detaches the terrain dummy while reading its part of the survey. \
         Reports and force totals are published in stable slot order.",
    ),
    (
        "sim/vision/planes.rs",
        1,
        "never looks a cell up: a plane's waiting writes are interior ones, \
         applied with no `NativeCellQuery`",
    ),
    (
        "sim/world/display_registry.rs",
        1,
        "Layer sorting reads submission order and stored coordinates. Attached effects resolve owners by ID.",
    ),
    (
        "sim/world/actor_pass.rs",
        1,
        "Actor admission and target scans run with detached stamp tracking. A shared-cell \
         write leaves the actor for ordered evaluation.",
    ),
    (
        "sim/world/expiry_listeners.rs",
        2,
        "never looks a cell up: re-reads the ids an object record names",
    ),
    (
        "sim/world/presentation.rs",
        1,
        "The caller forks the shared cell before workers copy stores or drop the previous frame. \
         No task looks up a cell.",
    ),
    (
        "sim/world/substrate.rs",
        1,
        "Workers copy draw records and synchronize occupancy by index without looking up a cell.",
    ),
    (
        "sim/world/world_hash.rs",
        5,
        "Navigation reads only stored zone rows and the graph. The part, House, fog and \
         entity workers and retained-Dummy scans read coordinates and fixed cell indices. \
         The calling thread hashes the shared dummy itself.",
    ),
    (
        "sim/world/world_map.rs",
        1,
        "The copy synchronizes changed grid storage by index and forks the terrain's own fallback \
         cell without querying or stamping the live one.",
    ),
    (
        "util/crash/windows.rs",
        2,
        "never looks a cell up: the Windows crash helper only moves process/thread \
         handles, minidump buffers and crash reports",
    ),
    (
        "util/diagnostics/events.rs",
        4,
        "never looks a cell up: the system-event background thread and its \
         subprocess pipe readers only read external command output",
    ),
    (
        "util/discord_ipc.rs",
        1,
        "the Discord worker sleeps between nonblocking reads of a local reply and never reads the map or any cell",
    ),
    (
        "util/logging.rs",
        17,
        "never looks a cell up: the log-writer thread formats lines and rolls the \
         log file over; other threads only enqueue records",
    ),
    (
        "util/observability.rs",
        9,
        "never looks a cell up: the watchdog thread reads heartbeat atomics and \
         writes stall diagnostics",
    ),
    (
        "util/content_crypt.rs",
        2,
        "never looks a cell up: threads read the content decoder's handoff from \
         standard input and write it to a child process's standard input",
    ),
    (
        "util/mod_library.rs",
        1,
        "never looks a cell up: a mod's download pauses between its tries",
    ),
    (
        "util/mod_package.rs",
        1,
        "never looks a cell up: an install waits while a program has one of its files open",
    ),
];

#[test]
fn pool_entries_say_how_their_tasks_treat_the_cell_dummy() {
    let roots = [ENGINE, &["render/radar/", "app/presentation/"]].concat();
    let found: BTreeMap<&str, usize> = production_files_in(&roots)
        .into_iter()
        .map(|(file, production)| (file, pool_entry_count(production)))
        .filter(|&(_, count)| count > 0)
        .collect();
    assert_pins(
        &found,
        POOL_ENTRY_PINS,
        "A pooled task may look a cell up only inside `SharedCellDummy::detached` \
         (or `detached_stamps`) or through `NativeCellQuery::isolated`, and must \
         never write the Dummy's other words; see the `SharedCellDummy` doc in \
         src/map/resolved_terrain/native_cell.rs. Pin the file with its entry count \
         and the reason its tasks keep that rule.",
    );
}

/// The game draw reads the live world whenever no world copy stands
/// (`SimHost::presentation`), and a lookup that misses stamps the Dummy,
/// which is simulation state: a peer that draws a frame and one that does
/// not would part. `render_game` holds the process's Dummy detached from its
/// first statement, so whatever the draw looks up on its thread stays
/// private to it.
#[test]
fn the_game_draw_holds_the_process_dummy_detached() {
    const DETACH: &str = "let _drawing = state.process_assets.shared_cell_dummy.detach();";
    let files = production_files_in(&["app/presentation/render/mod.rs"]);
    let (_, text) = files.first().expect("the game draw's file");
    let draw = &text[text.find("pub fn render_game<").expect("render_game")..];
    let opens = draw
        .find(") -> Result<GameRenderOutput> {")
        .expect("its body");
    let body = &draw[opens..];
    let first = body
        .lines()
        .skip(1)
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("//"))
        .expect("a statement");
    assert_eq!(
        first, DETACH,
        "render_game must open with the process Dummy's detached run; see the \
         `SharedCellDummy` doc in src/map/resolved_terrain/native_cell.rs"
    );
}

/// The questions asked of the live world just before a tick is lent (the
/// placement preview, the cursor's kept answers, the frame for the draws
/// beside the tick) hold the process's Dummy detached as the draw does, and
/// let it go before the world leaves.
#[test]
fn the_questions_before_a_lend_hold_the_process_dummy_detached() {
    const DETACH: &str = "let asking = state.process_assets.shared_cell_dummy.detach();";
    let files = production_files_in(&["app/match_runtime/sim_tick_driver.rs"]);
    let (_, text) = files.first().expect("the tick driver");
    let opens = text.find(DETACH).expect("the questions' detached run");
    let closes = opens + text[opens..].find("drop(asking);").expect("its end");
    let asked = &text[opens..closes];
    for question in [
        "update_building_placement_preview(",
        "answer_kept_questions(",
        "request_frame_data(",
        "prepare_lend(",
    ] {
        assert!(asked.contains(question), "{question} is asked detached");
    }
    assert!(
        !asked.contains("lend_prepared("),
        "the world leaves after the run ends"
    );
    assert!(
        text[closes..].contains("lend_prepared("),
        "the world is lent after the run"
    );
}

/// Client presentation, radar, and input code must never construct a canonical
/// `NativeCellQuery` directly: any missing-cell lookup would stamp the
/// simulation's shared fallback cell on only the local peer.
#[test]
fn app_and_render_never_construct_canonical_cell_queries() {
    let violations: Vec<&str> = production_files_in(&["app/", "render/"])
        .into_iter()
        .filter(|(_, production)| {
            blank_comments_and_literals(production).contains("NativeCellQuery::canonical")
        })
        .map(|(file, _)| file)
        .collect();
    assert!(
        violations.is_empty(),
        "use NativeCellQuery::isolated in client/render code instead of canonical: {violations:#?}"
    );
}

/// Extract a balanced `{ ... }` block from comment-and-literal-blanked source
/// starting at the byte offset of its opening `{`.
fn extract_braced_block(clean: &str, open_brace: usize) -> &str {
    assert_eq!(clean.as_bytes()[open_brace], b'{');
    let mut depth = 0usize;
    for (offset, ch) in clean[open_brace..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &clean[open_brace..=open_brace + offset];
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced braces starting at offset {open_brace}");
}

/// First non-empty statement line immediately inside a balanced `{ ... }` block
/// (from comment-and-literal-blanked source).
fn first_block_stmt(block: &str) -> &str {
    block[1..block.len() - 1]
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .expect("non-empty block body")
}

/// Byte offset of `needle` at the top level (`depth == 1`) of a balanced
/// `{ ... }` block (never matching inside nested blocks or comments).
fn top_level_offset(block: &str, needle: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (offset, ch) in block.char_indices() {
        if depth == 1 && block[offset..].starts_with(needle) {
            return Some(offset);
        }
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// Live in-game cursor, mouse, gameplay key, post-tick local input policy,
/// laser tracking, and client UI-module passes read the live world on only the
/// local peer, so each holds the process's fallback cell detached just as
/// `render_game` and pre-lend queries do.
#[test]
fn in_game_input_and_local_passes_hold_the_process_dummy_detached() {
    const INPUT_DETACH: &str = "let _input = state.process_assets.shared_cell_dummy.detach();";
    const LASER_DETACH: &str = "let _laser = state.process_assets.shared_cell_dummy.detach();";
    const UI_MOD_DETACH: &str = "let _ui_modules = process_assets.shared_cell_dummy.detach();";

    let input_files = production_files_in(&["app/input_driver.rs"]);
    let (_, raw_input) = input_files.first().expect("app/input_driver.rs");
    let input_clean = blank_comments_and_literals(raw_input);

    let cursor_sig = input_clean
        .find("pub(crate) fn handle_cursor_moved_in_game(")
        .expect("cursor fn");
    let cursor_open = cursor_sig + input_clean[cursor_sig..].find('{').expect("cursor open");
    let cursor_body = extract_braced_block(&input_clean, cursor_open);
    assert_eq!(
        first_block_stmt(cursor_body),
        INPUT_DETACH,
        "handle_cursor_moved_in_game must open with shared_cell_dummy.detach()"
    );

    let mouse_sig = input_clean
        .find("fn handle_mouse_input_inner(")
        .expect("mouse fn");
    let mouse_open = mouse_sig + input_clean[mouse_sig..].find('{').expect("mouse open");
    let mouse_body = extract_braced_block(&input_clean, mouse_open);
    let ui_btn_call = mouse_body
        .find("crate::app::ui_modules::pointer_button(")
        .expect("ui_modules::pointer_button call");
    let detached_before_ui_btn = mouse_body[..ui_btn_call]
        .rfind("state.process_assets.shared_cell_dummy.detached(|| {")
        .expect("ui_modules::pointer_button must run detached");
    let ui_btn_block = extract_braced_block(
        mouse_body,
        detached_before_ui_btn
            + mouse_body[detached_before_ui_btn..]
                .find('{')
                .expect("detached closure brace"),
    );
    assert!(
        ui_btn_block.contains("crate::app::ui_modules::pointer_button("),
        "ui_modules::pointer_button must remain inside shared_cell_dummy.detached(...)"
    );
    let skirmish_pos = top_level_offset(
        mouse_body,
        "if skirmish_spawn_mouse(state, button, pressed)",
    )
    .expect("top-level skirmish_spawn_mouse gate");
    let mouse_detach = top_level_offset(mouse_body, INPUT_DETACH)
        .expect("top-level detach in handle_mouse_input_inner");
    let tactical_pos = mouse_body
        .find("tactical_mouse(")
        .expect("tactical_mouse dispatch");
    assert!(
        skirmish_pos < mouse_detach && mouse_detach < tactical_pos,
        "handle_mouse_input_inner must detach at top level after skirmish_spawn_mouse and before tactical_mouse"
    );

    let key_sig = input_clean
        .find("pub(crate) fn in_game_key_edge(")
        .expect("key fn");
    let key_open = key_sig + input_clean[key_sig..].find('{').expect("key open");
    let key_body = extract_braced_block(&input_clean, key_open);
    let chat_pos = top_level_offset(
        key_body,
        "if beacon_shortcut.is_none() && chat_key_edge(state, &edge)",
    )
    .expect("top-level chat_key_edge gate");
    let key_detach =
        top_level_offset(key_body, INPUT_DETACH).expect("top-level detach in in_game_key_edge");
    let hotkey_pos = key_body
        .find("handle_hotkey_pressed(")
        .expect("handle_hotkey_pressed dispatch");
    assert!(
        chat_pos < key_detach && key_detach < hotkey_pos,
        "in_game_key_edge must detach at top level after chat_key_edge and before handle_hotkey_pressed"
    );

    let tick_files = production_files_in(&["app/match_runtime/sim_tick_driver.rs"]);
    let (_, raw_tick) = tick_files
        .first()
        .expect("app/match_runtime/sim_tick_driver.rs");
    let tick_clean = blank_comments_and_literals(raw_tick);

    let laser_arm = tick_clean
        .find("LifecycleOutput::LaserUpdate")
        .expect("LaserUpdate lifecycle arm");
    let laser_open = laser_arm
        + tick_clean[laser_arm..]
            .find("=> {")
            .expect("laser arm body")
        + 3;
    let laser_body = extract_braced_block(&tick_clean, laser_open);
    assert_eq!(
        first_block_stmt(laser_body),
        LASER_DETACH,
        "LifecycleOutput::LaserUpdate must open with shared_cell_dummy.detach()"
    );
    assert!(
        laser_body.contains("laser_tracking_update("),
        "laser_tracking_update must stay inside the detached LaserUpdate arm"
    );

    let planning_pass = tick_clean
        .find("crate::app::input::planning_mode::frame_pass(")
        .expect("post-tick planning_mode::frame_pass");
    let post_tick_if = tick_clean[..planning_pass]
        .rfind("if frame_committed {")
        .expect("post-tick if frame_committed block");
    let post_tick_open = post_tick_if + tick_clean[post_tick_if..].find('{').expect("if brace");
    let post_tick_block = extract_braced_block(&tick_clean, post_tick_open);
    assert_eq!(
        first_block_stmt(post_tick_block),
        INPUT_DETACH,
        "post-tick local input policy block must open with shared_cell_dummy.detach()"
    );
    for pass in [
        "crate::app::input::planning_mode::frame_pass(",
        "crate::app::input::ferry::frame_pass(",
        "crate::app::input::guard_zone::frame_pass(",
        "crate::app::input::auto_repair::frame_pass(",
        "crate::app::input::primary_rotation::frame_pass(",
    ] {
        assert!(
            post_tick_block.contains(pass),
            "{pass} must stay inside the detached post-tick frame_committed block"
        );
    }

    let frame_files = production_files_in(&["app/frame.rs"]);
    let (_, raw_frame) = frame_files.first().expect("app/frame.rs");
    let frame_clean = blank_comments_and_literals(raw_frame);
    let ui_detach = frame_clean
        .find(UI_MOD_DETACH)
        .expect("ui_modules detach in app/frame.rs");
    let ui_block_open = frame_clean[..ui_detach]
        .rfind('{')
        .expect("ui_modules block opening brace");
    let ui_block = extract_braced_block(&frame_clean, ui_block_open);
    assert_eq!(
        first_block_stmt(ui_block),
        UI_MOD_DETACH,
        "ui_modules render/command block must open with shared_cell_dummy.detach()"
    );
    assert!(
        ui_block.contains("crate::app::ui_modules::render_frame("),
        "ui_modules::render_frame must stay inside the detached ui_modules block"
    );
    assert!(
        ui_block.contains("crate::app::in_game_dispatch::run_button_command("),
        "module command dispatch must stay inside the detached ui_modules block"
    );
}

/// Client modules read the live world, so a pass gives them the frame they are
/// owed after it takes the last tick back and before it lends the next: with
/// every tick lent, no picture finds the world home.
#[test]
fn a_pass_runs_owed_client_modules_before_it_lends_a_tick() {
    let files = production_files_in(&["app/frame.rs"]);
    let (_, text) = files.first().expect("app/frame.rs");
    let once = &text[text
        .find("fn service_match_runtime_once(")
        .expect("one service pass")..];
    let at = |call: &str| once.find(call).unwrap_or_else(|| panic!("{call}"));
    let modules = at("ui_modules::FrameCall::BeforeTick");
    assert!(at("sim_tick_driver::finish_threaded_frame(") < modules);
    assert!(modules < at("sim_tick_driver::advance_in_game_runtime("));
    // A picture is what leaves a frame owed.
    assert!(text.contains("ui_modules::FrameCall::Picture"));
}

/// Every client startup path that installs `AppState` onto `App` must store a
/// live `guard_canonical_writes()` token on `App::canonical_dummy_guard` inside
/// its `InitializationStep::Ready` arm before installing `AppState`, so any
/// unattached live fallback-cell write fails in debug builds and is dropped in
/// release builds.
#[test]
fn client_app_arms_the_canonical_dummy_write_guard() {
    let compact = |source: &str| -> String {
        source
            .chars()
            .filter(|ch| !ch.is_ascii_whitespace())
            .collect::<String>()
            .replace(",)", ")")
    };

    let mut state_install_files: Vec<&str> = production_files_in(&["app/"])
        .into_iter()
        .filter(|(_, raw)| {
            let stripped = compact(&blank_comments_and_literals(raw));
            stripped.contains(".state=Some(")
        })
        .map(|(file, _)| file)
        .collect();
    state_install_files.sort_unstable();
    assert_eq!(
        state_install_files,
        vec!["app/handler.rs", "app/headless.rs"],
        "any new AppState installation path in src/app/ must also arm App::canonical_dummy_guard"
    );

    for (path, guard_assign, state_assign) in [
        (
            "app/handler.rs",
            "self.canonical_dummy_guard=Some(state.process_assets.shared_cell_dummy.guard_canonical_writes());",
            "self.state=Some(state);",
        ),
        (
            "app/headless.rs",
            "app.canonical_dummy_guard=Some(state.process_assets.shared_cell_dummy.guard_canonical_writes());",
            "app.state=Some(*state);",
        ),
    ] {
        let files = production_files_in(&[path]);
        let (_, raw) = files.first().expect(path);
        let clean = blank_comments_and_literals(raw);
        let ready = clean
            .find("InitializationStep::Ready(")
            .unwrap_or_else(|| panic!("{path} missing InitializationStep::Ready arm"));
        let arm_open = ready
            + clean[ready..]
                .find("=> {")
                .unwrap_or_else(|| panic!("{path} missing InitializationStep::Ready arm block"))
            + 3;
        let arm_compact = compact(extract_braced_block(&clean, arm_open));
        let guard_pos = top_level_offset(&arm_compact, guard_assign).unwrap_or_else(|| {
            panic!("{path} must store guard_canonical_writes() on canonical_dummy_guard at top level of InitializationStep::Ready")
        });
        let state_pos = top_level_offset(&arm_compact, state_assign).unwrap_or_else(|| {
            panic!("{path} missing top-level {state_assign} in InitializationStep::Ready")
        });
        assert!(
            guard_pos < state_pos,
            "{path} must arm canonical_dummy_guard before installing AppState"
        );
    }
}

/// `found` (file -> count) against `pins` (file, count, reason).
fn assert_pins(found: &BTreeMap<&str, usize>, pins: &[(&str, usize, &str)], rule: &str) {
    let pinned: BTreeMap<&str, usize> =
        pins.iter().map(|&(file, count, _)| (file, count)).collect();
    let over: Vec<String> = found
        .iter()
        .filter(|&(file, count)| pinned.get(file).is_none_or(|pin| count > pin))
        .map(|(file, count)| format!("(\"{file}\", {count}, ...)"))
        .collect();
    let stale: Vec<String> = pinned
        .iter()
        .filter(|&(file, pin)| found.get(file).is_none_or(|count| count < pin))
        .map(|(file, pin)| format!("{file}: pinned {pin}, found {:?}", found.get(file)))
        .collect();
    assert!(
        over.is_empty(),
        "new or grown site(s), unpinned: {over:#?}\n{rule}"
    );
    assert!(
        stale.is_empty(),
        "stale pin(s): {stale:#?}\nLower or delete the pin so the guard tightens."
    );
}

/// Mentions of each kind of shared mutable state in production text `code`:
/// locks, `RefCell`, `std::cell::Cell`, `thread_local!` and every `Atomic*`
/// type, wherever it appears (a static, a field, a local or an import).
fn shared_state_counts(code: &str) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::new();
    for kind in ["Mutex", "RwLock", "RefCell", "thread_local"] {
        counts.insert(kind, count_identifier(code, kind));
    }
    counts.insert("Atomic*", count_identifier_prefix(code, "Atomic"));
    counts.insert("Cell", std_cell_count(code));
    counts.retain(|_, count| *count > 0);
    counts
}

/// Identifiers in `code` that start with `prefix`.
fn count_identifier_prefix(code: &str, prefix: &str) -> usize {
    let bytes = code.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    code.match_indices(prefix)
        .filter(|&(at, _)| at == 0 || !is_ident(bytes[at - 1]))
        .count()
}

/// How many [`std_cell_uses`] `code` has.
fn std_cell_count(code: &str) -> usize {
    std_cell_uses(code).len()
}

/// Where each use of `std::cell::Cell` starts in `code`: a `Cell` followed
/// by `<` or by `::` and a lowercase item (`Cell::new`, `Cell::get`), a
/// `Cell` named by a `cell::` path, or one in a `cell::{..}` import group. A
/// `TargetKind::Cell(..)` variant, or `Cell::Real` through an alias of
/// `NativeCellIdentity`, is none of these.
pub(super) fn std_cell_uses(code: &str) -> Vec<usize> {
    let bytes = code.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let groups: Vec<(usize, usize)> = code
        .match_indices("cell::{")
        .filter_map(|(at, _)| {
            let open = at + "cell::".len();
            closing(code, open, b'{', b'}').map(|close| (open, close))
        })
        .collect();
    code.match_indices("Cell")
        .map(|(at, _)| at)
        .filter(|&at| {
            let end = at + "Cell".len();
            if (at > 0 && is_ident(bytes[at - 1])) || bytes.get(end).is_some_and(|&b| is_ident(b)) {
                return false;
            }
            let after = code[end..].trim_start();
            let item = after.strip_prefix("::").map(str::trim_start);
            after.starts_with('<')
                || item.is_some_and(|item| !item.starts_with(|c: char| c.is_ascii_uppercase()))
                || code[..at].trim_end().ends_with("cell::")
                || groups.iter().any(|&(open, close)| open < at && at < close)
        })
        .collect()
}

/// Every production use in simulation state code (`sim/`, `rules/`, `map/`)
/// of a lock, `RefCell`, `std::cell::Cell`, `thread_local!` or an atomic,
/// by file, with its count of mentions and why that state is shared or
/// changed through `&`. `sim/parallel.rs`, the pool itself, is not scanned.
const SHARED_STATE_PINS: &[(&str, usize, &str)] = &[
    (
        "map/resolved_terrain.rs",
        5,
        "imports the atomic word types `SharedCellDummy` is made of",
    ),
    (
        "map/resolved_terrain/native_cell.rs",
        31,
        "`SharedCellDummy`, native's one aliased fallback CellClass: lookups through \
         `&` stamp it, pooled/client stamps go to a thread-local copy (`detached`), \
         and the client thread guards canonical writes behind `attach_canonical`; \
         see its doc",
    ),
    (
        "map/resolved_terrain/recalc_catalog.rs",
        2,
        "transient lock-free `RecalcNoopTable` atomic cell memo on `TerrainCells`; \
         cleared on terrain mutation or clone and never saved or hashed",
    ),
    (
        "map/rmg/build.rs",
        1,
        "one generation's VERA urban draw stream, shared by its two closures",
    ),
    (
        "map/source.rs",
        2,
        "the mod folder in use, a process setting each start sets; not scenario state",
    ),
    (
        "map/source/cache/browser_pins.rs",
        2,
        "the map cache's weak pins on files in use, shared by every loader",
    ),
    (
        "rules/ares_switch.rs",
        4,
        "this thread's reader recorder: every INI reader lookup reports its key and \
         the kind of reader that asked, about 3,600 calls that take only the section; \
         its scope guards are `!Send` and `ares_switch_tests` keeps threads out of \
         `src/rules`",
    ),
    (
        "rules/art_data.rs",
        2,
        "a process-unique serial per AnimType config layout, never hashed or saved, so a \
         handle is never read against another layout",
    ),
    (
        "rules/art_problems.rs",
        3,
        "the loading and rendering threads collect art diagnostics for the in-game message \
         list, which the UI drains after load",
    ),
    (
        "rules/ruleset.rs",
        2,
        "a process-unique serial per RuleSet, never hashed or saved",
    ),
    (
        "rules/voxel_asset_catalog/lazy_model.rs",
        4,
        "the browser build's decode cache of one declared model: admission's \
         skeleton until binding ends, then the full decode its first draw makes; \
         the digest and sizes the simulation reads are fixed at binding",
    ),
    (
        "sim/base/ai_observation.rs",
        4,
        "opt-in headless AI observer's per-thread capture and last-outcome map; drained \
         between ticks and never read by simulation state, saves, RNG or hashes",
    ),
    (
        "sim/ext_modules/ingress.rs",
        3,
        "the bounded mailbox of an off-thread guest's proposals and receipts; the \
         game thread takes what is ready at its safe point and never waits for it",
    ),
    (
        "sim/ext_modules/offline_async.rs",
        17,
        "the latest snapshot, stop flags, checkpoint and counters shared with an \
         off-thread guest; its orders reach the match only through the mailbox, and a \
         save is refused while the guest is mid-exchange",
    ),
    (
        "sim/ext_modules/offline_async/external_bridge.rs",
        2,
        "a process-unique session number for the bridge program, never hashed or saved",
    ),
    (
        "sim/frame_profile.rs",
        4,
        "the opt-in frame profiler's clock for the running object pass; wall time \
         that no simulation state reads",
    ),
    (
        "sim/game_entity/legacy_bomb_wire.rs",
        11,
        "old save migration scratch shared by serde field callbacks on the decoding thread; the snapshot takes the decoded bombs before play",
    ),
    (
        "sim/game_entity/legacy_miner_wire.rs",
        6,
        "old save migration scratch shared by serde field callbacks on the decoding thread; the snapshot takes the decoded miners before play",
    ),
    (
        "sim/game_entity/legacy_slave_wire.rs",
        6,
        "old save migration scratch shared by serde field callbacks on the decoding thread; the snapshot takes the decoded managers before play",
    ),
    (
        "sim/game_entity/legacy_spawn_wire.rs",
        6,
        "old save migration scratch shared by serde field callbacks on the decoding thread; the snapshot takes the decoded spawn managers before play",
    ),
    (
        "sim/game_entity/save_order.rs",
        8,
        "scoped serde field adapters on the save thread. Only the hot row owns a live timer",
    ),
    (
        "sim/intern.rs",
        2,
        "a process-unique serial per interner, never hashed or saved",
    ),
    (
        "sim/movement/approach_oracle_seam.rs",
        4,
        "test oracle: a test installs supplied approach returns in a thread-local; \
         `vera20k-sim-movement-core` mounts the module only for tests and \
         test-support, a gate on its `lib.rs` declaration this scan cannot follow",
    ),
    (
        "sim/movement/foot_path.rs",
        3,
        "one search's own-cell mark, approach and last real cell: A* and path finishing \
         hold the entry's marker overlay by `&` across every class question, \
         so the entry is shared, never lent `&mut`",
    ),
    (
        "sim/movement/fresh_oracle_seam.rs",
        4,
        "test oracle: a test installs supplied fresh-track answers in a thread-local; \
         mounted only for tests and test-support like `approach_oracle_seam`",
    ),
    (
        "sim/movement/path_batch.rs",
        2,
        "A search owns its stop flag. Its read-only expansion callback marks only that flag.",
    ),
    (
        "sim/pathfinding/core.rs",
        9,
        "this thread's A* workspace and search-step count: scratch reset before each \
         search, never hashed",
    ),
    (
        "sim/pathfinding/zone_hierarchy.rs",
        6,
        "the precheck memo path-batch workers share, whose answers are exact whatever \
         order fills it, and this thread's precheck scratch",
    ),
    (
        "sim/ra2_all02_diagnostic.rs",
        6,
        "the RA2 Mode ALL02S trace's written-once flag and its last line, so it logs a \
         change once; log output only, which no simulation state reads",
    ),
    (
        "sim/rng.rs",
        4,
        "`MainRng`, the app's process cell of the unsynced stream outside the hash \
         and saves, drawn on the main and audio output threads; the simulation owns \
         its Main as a plain `SimRng`",
    ),
    (
        "sim/vera_commander/model.rs",
        4,
        "this thread's Lanchester battle scratch: reset before each fight, never hashed",
    ),
    (
        "sim/vera_commander/route.rs",
        4,
        "this thread's commander route A* scratch: generation-stamped and reset before \
         each search, never hashed",
    ),
    (
        "sim/world/world_hash.rs",
        2,
        "an invocation-local monotone OR of dummy references across disjoint digest jobs. \
         Read after join, it only determines whether to include the saved coordinate",
    ),
    (
        "sim/world/entry_facts.rs",
        10,
        "workers publish cell and blocker facts for one immutable world. A bitset \
         tracks blockers with timers. Each chain answer and its generation fit \
         in one atomic word. All tables are local scratch, discarded on load",
    ),
    (
        "sim/world/hash_profile.rs",
        6,
        "the opt-in `unit-ai-split` benchmark counters for `state_hash`, read only by \
         `sim-bench`; wall time that no simulation state reads",
    ),
    (
        "sim/world/per_cell_profile.rs",
        10,
        "the opt-in `unit-ai-split` benchmark counters for `per_cell_process`, read \
         only by `sim-bench`; wall time and call counts that no simulation state reads",
    ),
    (
        "sim/world/unit_ai_profile.rs",
        6,
        "the opt-in `unit-ai-split` benchmark counters for per-object AI visits, read \
         only by `sim-bench`; wall time that no simulation state reads",
    ),
];

#[test]
fn simulation_state_behind_locks_cells_or_atomics_is_pinned() {
    let mut kinds = BTreeMap::new();
    let found: BTreeMap<&str, usize> = engine_production_files()
        .into_iter()
        .filter(|(file, _)| {
            ["sim/", "rules/", "map/"]
                .iter()
                .any(|root| file.starts_with(root))
                && *file != "sim/parallel.rs"
        })
        .filter_map(|(file, production)| {
            let counts = shared_state_counts(production);
            let total = counts.values().sum::<usize>();
            kinds.insert(file, counts);
            (total > 0).then_some((file, total))
        })
        .collect();
    kinds.retain(|_, counts| !counts.is_empty());
    assert_pins(
        &found,
        SHARED_STATE_PINS,
        &format!(
            "Simulation state has one owner and is changed through `&mut`. If this \
             is a real exception, add the pin with its reason.\nMentions by kind: {kinds:#?}"
        ),
    );
}

/// The types whose `Deref` (and `DerefMut`) impls stand: smart pointers and
/// guards, which own or borrow exactly their target and add no field a
/// caller reads through the deref. (type, file, reason).
const DEREF_TYPES: &[(&str, &str, &str)] = &[
    (
        "SharedBytes",
        "assets/mix_archive.rs",
        "a file's bytes holding a share of their storage, read as `[u8]`",
    ),
    (
        "UdpReadGuard",
        "net/udp.rs",
        "a projection of the LAN I/O owner's mutex guard",
    ),
    (
        "UdpWriteGuard",
        "net/udp.rs",
        "a projection of the LAN I/O owner's mutex guard; its drop wakes the I/O worker",
    ),
    (
        "LazyModel",
        "rules/voxel_asset_catalog/lazy_model.rs",
        "the browser build's lazily decoded model, read as `Model` as a `LazyLock` is",
    ),
    (
        "StashedLocomotor",
        "sim/movement/locomotion/piggyback.rs",
        "an owning box of the one nested locomotor, read only",
    ),
    (
        "FrameChannel",
        "sim/world/frame_channel.rs",
        "read-only slice view of one frame's facts",
    ),
    (
        "HumanPlayerClients",
        "sim/world/shroud_refresh.rs",
        "no client, one or a shared list, read as one slice of clients",
    ),
    (
        "ModFolder",
        "util/mod_package.rs",
        "a mod folder's path, which owns the prepared directory it names while it lives",
    ),
    (
        "Sparse",
        "util/sparse.rs",
        "an out-of-line `T` that reads a shared default until its first write",
    ),
    (
        "Synced",
        "util/synced.rs",
        "a change-tracking cell: `deref_mut` marks the value for the presentation copy",
    ),
    (
        "DerivedCache",
        "util/synced.rs",
        "a `OnceLock` whose clone starts empty; it forwards the lock",
    ),
    (
        "HandoffQueue",
        "render/frame_handoff.rs",
        "a guard: reaching the GPU queue waits for the frame on its way to the driver",
    ),
    (
        "RecordsMut",
        "app/scenario_catalog.rs",
        "a mutation guard over the catalogue's records; its drop re-projects the menu",
    ),
];

#[test]
fn deref_impls_are_smart_pointers_or_guards() {
    let src_root = super::src_root();
    let files = source_files(&src_root);
    let gated = test_gated_files(files);
    let found: BTreeSet<(String, &str)> = files
        .iter()
        .filter(|file| !gated.contains(&file.rel))
        .filter_map(|file| Some((file.rel.as_str(), file.production.as_deref()?)))
        .flat_map(|(rel, production)| {
            deref_impl_types(production)
                .into_iter()
                .map(move |ty| (ty, rel))
        })
        .collect();
    let allowed: BTreeSet<(String, &str)> = DEREF_TYPES
        .iter()
        .map(|&(ty, file, _)| (ty.to_string(), file))
        .collect();
    let unexpected: Vec<_> = found.difference(&allowed).collect();
    let stale: Vec<_> = allowed.difference(&found).collect();
    assert!(
        unexpected.is_empty(),
        "`Deref`/`DerefMut` impls outside the allow-list: {unexpected:?}\n\
         Deref is for smart pointers and guards, not for reaching another type's \
         fields as if inherited: name the field (`x.part.field`) or give the owner \
         an operation. A new smart pointer or guard goes in DEREF_TYPES with its reason."
    );
    assert!(stale.is_empty(), "stale DEREF_TYPES entr(ies): {stale:?}");
}

/// Pathfinding internals that consumers never name directly. Zone state goes
/// through `sim::pathfinding::zone`; terrain/movement costs and path smoothing
/// go through the re-exports at `sim::pathfinding`'s root.
const PRIVATE_PATHFINDING_MODULES: &[&str] = &[
    "zone_build",
    "zone_hierarchy",
    "zone_incremental",
    "zone_map",
    "zone_search",
    "path_smooth",
    "drive_distance",
    "passability",
    "terrain_speed",
];

fn next_path_token<'a>(code: &'a str, cursor: &mut usize) -> Option<&'a str> {
    loop {
        let rest = code.get(*cursor..)?;
        let first = rest.chars().next()?;
        if first.is_whitespace() {
            *cursor += first.len_utf8();
            continue;
        }
        if first.is_alphabetic() || first == '_' {
            let mut end = first.len_utf8();
            for ch in rest[first.len_utf8()..].chars() {
                if ch.is_alphanumeric() || ch == '_' {
                    end += ch.len_utf8();
                } else {
                    break;
                }
            }
            *cursor += end;
            return Some(&rest[..end]);
        }
        if rest.starts_with("::") {
            *cursor += 2;
            return Some("::");
        }
        *cursor += first.len_utf8();
        return Some(&rest[..first.len_utf8()]);
    }
}

/// Internal pathfinding module names reached through `pathfinding::...`,
/// including module imports and grouped `use` trees.
fn private_pathfinding_modules_in(code: &str) -> BTreeSet<&'static str> {
    let mut found = BTreeSet::new();
    let mut cursor = 0;
    while let Some(token) = next_path_token(code, &mut cursor) {
        if token != "pathfinding" || next_path_token(code, &mut cursor) != Some("::") {
            continue;
        }
        match next_path_token(code, &mut cursor) {
            Some("{") => {
                let mut depth = 1usize;
                let mut entry_start = true;
                while let Some(token) = next_path_token(code, &mut cursor) {
                    match token {
                        "{" => {
                            depth += 1;
                            entry_start = false;
                        }
                        "}" => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                            entry_start = false;
                        }
                        "," if depth == 1 => entry_start = true,
                        _ if depth == 1 && entry_start => {
                            if let Some(&module) = PRIVATE_PATHFINDING_MODULES
                                .iter()
                                .find(|&&module| module == token)
                            {
                                found.insert(module);
                            }
                            entry_start = false;
                        }
                        _ => {}
                    }
                }
            }
            Some(module) => {
                if let Some(&module) = PRIVATE_PATHFINDING_MODULES
                    .iter()
                    .find(|&&candidate| candidate == module)
                {
                    found.insert(module);
                }
            }
            _ => {}
        }
    }
    found
}

/// Pathfinding's internal modules stay private; every other module reaches
/// pathfinding through the declared `sim::pathfinding` root and `zone`
/// surface.
#[test]
fn pathfinding_zone_consumers_use_the_declared_zone_surface() {
    let files = source_files(src_root());
    let gated = test_gated_files(files);
    let mut offenders = Vec::new();
    for file in files {
        if file.rel.starts_with("sim/pathfinding/") || gated.contains(&file.rel) {
            continue;
        }
        let Some(code) = file.production.as_deref() else {
            continue;
        };
        for module in private_pathfinding_modules_in(code) {
            offenders.push(format!("{}: {module}", file.rel));
        }
    }
    assert!(
        offenders.is_empty(),
        "pathfinding internals used outside `sim::pathfinding`: {offenders:?}\n\
         Use the declared `sim::pathfinding` root or `sim::pathfinding::zone` surface \
         instead of an internal module path."
    );
}

#[test]
fn pathfinding_surface_guard_reads_direct_grouped_and_allowed_paths() {
    let direct = private_pathfinding_modules_in(
        "use crate::sim::pathfinding::zone_map; fn f() { let _ = crate::sim::pathfinding::terrain_speed::X; }",
    );
    assert!(direct.contains("zone_map"));
    assert!(direct.contains("terrain_speed"));
    let grouped = private_pathfinding_modules_in(
        "use crate::sim::pathfinding::{PathGrid, passability::LandType, zone_search::{search}};",
    );
    assert!(grouped.contains("passability"));
    assert!(grouped.contains("zone_search"));
    let allowed = private_pathfinding_modules_in(
        "use crate::sim::pathfinding::zone::{ZoneGrid, ZoneId};\
         use crate::sim::pathfinding::map_drive_distances;\
         use crate::map::zone_build::component;",
    );
    assert!(allowed.is_empty(), "unexpected hits: {allowed:?}");
}

/// The engine boxes no iterator behind `IntoIterator`: a `for` loop over it
/// would allocate and dispatch through a vtable per element. Name the
/// concrete iterator type instead.
#[test]
fn engine_into_iterators_are_not_boxed() {
    let boxed: Vec<&str> = engine_production_files()
        .into_iter()
        .filter(|(_, production)| boxes_into_iter(production))
        .map(|(file, _)| file)
        .collect();
    assert!(
        boxed.is_empty(),
        "`type IntoIter = Box<dyn ..>` in engine code: {boxed:?}\n\
         Name the concrete iterator (for example `Flatten<slice::Iter<'a, Vec<T>>>`)."
    );
}

fn boxes_into_iter(code: &str) -> bool {
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains("typeIntoIter=Box<dyn") || compact.contains("typeIntoIter=std::boxed::Box<dyn")
}

/// The implementing type of each `impl .. Deref for T` and `impl .. DerefMut
/// for T` in blanked `code`, also through a renamed import (`use
/// std::ops::Deref as D`).
fn deref_impl_types(code: &str) -> Vec<String> {
    let bytes = code.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut traits = vec!["Deref".to_string(), "DerefMut".to_string()];
    let words: Vec<&str> = code.split_whitespace().collect();
    for window in words.windows(3) {
        if let [name, "as", alias] = window
            && matches!(name.rsplit("::").next(), Some("Deref" | "DerefMut"))
        {
            let alias: String = alias
                .bytes()
                .take_while(|&b| is_ident(b))
                .map(char::from)
                .collect();
            traits.push(alias);
        }
    }
    let mut out = Vec::new();
    for (at, _) in code.match_indices("impl") {
        let end = at + "impl".len();
        if (at > 0 && is_ident(bytes[at - 1]))
            || !bytes
                .get(end)
                .is_some_and(|&b| b.is_ascii_whitespace() || b == b'<')
        {
            continue;
        }
        let mut header_start = end + code[end..].len() - code[end..].trim_start().len();
        if code[header_start..].starts_with('<') {
            let Some(close) = closing(code, header_start, b'<', b'>') else {
                continue;
            };
            header_start = close + 1;
        }
        // The header runs to the first `{` or `;` outside brackets; an
        // `impl Trait` in a signature closes an enclosing bracket first.
        let mut depth = 0i32;
        let mut prev = 0u8;
        let mut header_end = None;
        for (offset, b) in code[header_start..].bytes().enumerate() {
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
                    header_end = Some(header_start + offset);
                    break;
                }
                _ => {}
            }
            prev = b;
        }
        let Some(header_end) = header_end else {
            continue;
        };
        let header = code[header_start..header_end]
            .split_whitespace()
            .collect::<Vec<_>>();
        let Some(for_at) = header.iter().position(|&word| word == "for") else {
            continue;
        };
        let trait_path = header[..for_at].join(" ");
        let trait_name = trait_path
            .split('<')
            .next()
            .unwrap_or("")
            .rsplit("::")
            .next()
            .unwrap_or("")
            .trim();
        if !traits.iter().any(|name| name == trait_name) {
            continue;
        }
        let ty = header[for_at + 1..].join(" ");
        let ty = ty.split(" where").next().unwrap_or("").trim();
        let ty = ty.trim_start_matches('&').trim_start();
        let ty = match ty.strip_prefix('\'') {
            Some(lifetime) => {
                lifetime.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_')
            }
            None => ty,
        };
        let ty = ty.trim_start();
        let ty = ty.strip_prefix("mut ").unwrap_or(ty);
        // The type's own name: before its generics, after its path.
        let name = ty.split('<').next().unwrap_or("").rsplit("::").next();
        out.push(name.unwrap_or("").trim().to_string());
    }
    out
}

#[test]
fn pool_entry_scan_counts_renamed_and_imported_entries() {
    let source = r#"
use crate::sim::parallel as pool;
use std::thread::spawn as go;
// parallel::map(&items, work) in a comment is no entry
fn a() { pool::map(&items, |item| item.len()); }
fn b() { rayon::join(|| (), || ()); }
fn c(store: &EntityStore) { store.par_filter_map(|id, entity| Some(id)); }
fn d() { let parallel_ai_queues = 1; reserve_parallel(); }
#[cfg(test)]
fn e() { std::thread::scope(|scope| ()); }
"#;
    let production = strip_test_items(source, &blank_comments_and_literals(source));
    // `parallel`, `thread`, `rayon` and `par_filter_map`.
    assert_eq!(pool_entry_count(&production), 4, "{production}");
}

#[test]
fn shared_state_scan_counts_evading_spellings() {
    let source = r#"
use std::cell::RefCell as R;
use std::cell::{Cell as C, OnceCell};
static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
struct S { seen: core::cell::Cell<bool>, last: Option<AtomicI64> }
fn f() { let m = std::sync::Mutex::<u8>::new(0); let l: RwLock<u8>; }
thread_local! { static T: u8 = 0; }
fn g(target: TargetKind) { let _ = TargetKind::Cell(1, 2); let _ = Cell::Real(3); R::new(0); }
// let commented = Mutex::new(0);
#[cfg(any(test, feature = "test-support"))]
static SEAM: std::sync::Mutex<u8> = std::sync::Mutex::new(0);
"#;
    let production = strip_test_items(source, &blank_comments_and_literals(source));
    let counts = shared_state_counts(&production);
    let expected = BTreeMap::from([
        ("Atomic*", 3),
        ("Cell", 2),
        ("Mutex", 1),
        ("RefCell", 1),
        ("RwLock", 1),
        ("thread_local", 1),
    ]);
    assert_eq!(counts, expected, "{production}");
}

#[test]
fn deref_scan_reads_multiline_renamed_and_generic_impls() {
    let source = r#"
use std::ops::DerefMut as Dm;
impl<T>
    Deref
    for Spread<T> { type Target = T; }
impl Dm for Renamed { }
impl<T: SparseDefault> DerefMut for Sparse<T> { }
impl<'a, T: Clone> std::ops::Deref for &'a Borrowed<'a, T> where T: Copy { }
impl<T: Deref> Display for Wrapper<T> { }
fn takes(x: impl Deref<Target = u8>) { }
impl std::fmt::Debug for Plain { }
"#;
    let code = blank_comments_and_literals(source);
    assert_eq!(
        deref_impl_types(&code),
        ["Spread", "Renamed", "Sparse", "Borrowed"]
    );
    assert!(boxes_into_iter(
        "impl X for Y { type IntoIter =\n    Box<dyn Iterator<Item = u8>>; }"
    ));
    assert!(!boxes_into_iter(
        "type IntoIter = std::iter::Flatten<std::slice::Iter<'a, Vec<T>>>;"
    ));
}
