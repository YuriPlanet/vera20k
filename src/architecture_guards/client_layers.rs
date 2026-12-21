//! The client's layers, and a ratchet that keeps code from naming a layer
//! above its own while the client untangle chains remove the names lower
//! code gives higher code today.
//!
//! Calls go one way: code names its own layer and the layers below it. Code
//! that needs something done higher up returns the request as data for its
//! caller to apply, and code that needs a value from higher up takes it from
//! its caller. The layers, top to bottom ([`Layer`] says what each holds):
//!
//! 1. entry: the process roots, `App`, the frame loop, the window handler,
//!    the containers, the rebuild steps and the appliers of returned steps;
//! 2. capture: offline capture harnesses and replay video (`tactical_capture`,
//!    `replay_video`, and later `shell_capture`), sitting strictly below entry
//!    via narrow host seams;
//! 3. navigation: the shell navigator;
//! 3. pages: the shell and result pages, the updater, the shell and in-game
//!    menu draws and the loading screen;
//! 4. menus: the in-game menus;
//! 5. presentation: presentation, the HUD, UI modules, flow screens and
//!    debug overlays;
//! 6. input: in-game input;
//! 7. messages: HUD messages, chat and taunts;
//! 8. services: the LAN service, the WOL connection and the external spawn;
//! 9. match: the match session and its siblings, and the network setup
//!    vocabulary;
//! 10. leaf: one-job owners and shared vocabulary;
//! 11. render, 12. ui, 13. audio and 14. i18n: their folders.
//!
//! The tests:
//!
//! - [`client_files_have_a_layer`]: [`CLIENT_LAYERS`] gives every client file
//!   its layer.
//! - [`client_layer_items_are_defined`]: [`LAYER_ITEMS`] places the items of
//!   files that hold code of several layers, and each entry names an item.
//! - [`client_code_names_only_its_layer_and_below`]: [`LAYER_PINS`] pins the
//!   names of higher layers each file's code gives today, so a new one fails
//!   and the pins only fall.
//!
//! Code names something through a `use`; a path (`module::f`, `Type::f`,
//! `crate::`, `super::`, `self::`) resolved through the module tree (file
//! paths and `#[path]`) and the `use` bindings, globs and re-exports to the
//! file that defines it; a bare name a `use` or glob binds; `App::f` and
//! `Self::f`, resolved through the type's inherent functions to the file
//! that defines `f`; and `self.f(..)` inside `impl App`. In a file of several
//! layers, a bare name of the file's own items counts too. Other method
//! calls are not followed: a text scan does not know the receiver's type.
//! Exempt are the code inside a closure over `AppState`, which
//! `app_state_closures_are_pinned_per_file` pins per file, and the
//! [`EXEMPT_NAMES`] those closures are boxed as. The scan reads production
//! text as the other guards do (`strip_test_items`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::client_owners::{
    assert_sorted, client_closure_scan, client_files, closure_scan, closure_spans,
    exact_pin_changes, offset_in,
};
use super::{
    blank_comments_and_literals, closing, fn_at, impl_block_paths, is_ident_byte, source_files,
    strip_test_items, trait_blocks,
};

/// The client's layers, top to bottom. Code names its own layer and the
/// layers below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Layer {
    /// The process roots, `App`, the frame loop, the window handler and its
    /// routing by screen, the containers (`AppState`, `FrontendState`,
    /// `MatchState`), the steps that rebuild several owners at once
    /// (starting, leaving or restoring a match, loading), the appliers of the
    /// steps lower code returns, and the captures and tools that drive the
    /// whole client as the frame loop does.
    Entry,
    /// Offline capture and replay-video harnesses driving the client through
    /// narrow host seams strictly below `Layer::Entry`.
    Capture,
    /// The shell navigator: route, slides, exit and the quit cascade.
    Navigation,
    /// The shell pages, result pages, the updater, every shell draw, the
    /// in-game menu draws, the loading screen and the shell's step
    /// vocabulary (`ClientStep`).
    Pages,
    /// The in-game menus: pause, options, diplomacy, sound, surrender,
    /// abort, connection, restate, the saves dialog and the network-failure
    /// modal.
    Menus,
    /// Presentation and the HUD, UI modules, the chrono, radar and commander
    /// screens, and the debug overlays.
    Presentation,
    /// In-game input: commands, the camera, watching, superweapon selection
    /// and the dev command handler.
    Input,
    /// HUD messages, chat and taunts.
    Messages,
    /// The LAN service, the WOL connection and the external spawn transports.
    Services,
    /// The match session and its siblings (sim host, sim tick, network
    /// match, beacons, narrative sync, scenario pause, match audio,
    /// diagnostics and bootstrap), and the network setup vocabulary.
    Match,
    /// One-job owners and shared vocabulary: settings, the config,
    /// diagnostics, the platform and the OS glue it holds or calls (the quit
    /// guard, the macOS pointer), renderer, audio runtime, strings, process
    /// assets, rules parts, the external launch, the process leaves, mods,
    /// maps, the movie player, the credits roll and the Movies & Credits
    /// page's state, shell layout, multiplayer, `types.rs` and the browser
    /// glue.
    Leaf,
    /// `render/` and the browser GPU files it calls.
    Render,
    /// `ui/`: view models.
    Ui,
    /// `audio/`.
    Audio,
    /// `i18n/`.
    I18n,
}

/// Each client file's layer, by path prefix under `src/`: a file takes the
/// layer of its longest prefix. A prefix is a folder (`app/input/`), a file
/// (`app/frame.rs`), or a module's file and folder at once (`app/lan_service`
/// places `app/lan_service.rs` and `app/lan_service/`). The layer is where
/// the file's code belongs once the chains land; [`LAYER_ITEMS`] places the
/// items of a file that holds code of several. A new file or folder takes
/// its layer here, a chain that moves a file moves its entry, and an entry
/// that places no file goes ([`client_files_have_a_layer`]).
#[rustfmt::skip]
const CLIENT_LAYERS: &[(&str, Layer)] = &[
    ("app/", Layer::Leaf),
    ("app/browser_lifecycle.rs", Layer::Entry),
    ("app/campaign_defeat.rs", Layer::Entry),
    ("app/campaign_victory.rs", Layer::Entry),
    ("app/campaign_victory_plan.rs", Layer::Pages),
    ("app/cheat_panel/", Layer::Leaf),
    ("app/cheat_panel_runtime.rs", Layer::Input),
    ("app/chrono_screen.rs", Layer::Presentation),
    ("app/commander_feedback.rs", Layer::Presentation),
    ("app/cooperative_round.rs", Layer::Pages),
    ("app/debug_tools.rs", Layer::Input),
    ("app/device_loss.rs", Layer::Entry),
    ("app/diagnostics/debug_overlays.rs", Layer::Presentation),
    ("app/diagnostics/mod.rs", Layer::Entry),
    ("app/diagnostics/replay_video/", Layer::Capture),
    ("app/diagnostics/shell_capture", Layer::Capture),
    ("app/diagnostics/tactical_capture/", Layer::Capture),
    ("app/external_launch.rs", Layer::Leaf),
    ("app/frame.rs", Layer::Entry),
    ("app/frontend/", Layer::Pages),
    ("app/frontend/credits_roll.rs", Layer::Leaf),
    ("app/frontend/desktop_options", Layer::Entry),
    ("app/frontend/fullscreen_movie.rs", Layer::Leaf),
    ("app/frontend/launch.rs", Layer::Entry),
    ("app/frontend/movies_page.rs", Layer::Leaf),
    ("app/frontend/quit_cascade.rs", Layer::Navigation),
    ("app/frontend/shell_art.rs", Layer::Leaf),
    ("app/frontend/shell_layout.rs", Layer::Leaf),
    ("app/frontend/shell_pass.rs", Layer::Leaf),
    ("app/frontend/shell_transition.rs", Layer::Navigation),
    ("app/frontend/skirmish_session", Layer::Leaf),
    ("app/frontend/spawn_ini.rs", Layer::Services),
    ("app/frontend/startup_options.rs", Layer::Leaf),
    ("app/frontend/startup_splash.rs", Layer::Leaf),
    ("app/frontend/state.rs", Layer::Entry),
    ("app/frontend_layer/", Layer::Pages),
    ("app/graphics_lost.rs", Layer::Entry),
    ("app/graphics_recovery.rs", Layer::Entry),
    ("app/handler", Layer::Entry),
    ("app/headless.rs", Layer::Entry),
    ("app/hidden_run.rs", Layer::Entry),
    ("app/in_game.rs", Layer::Entry),
    ("app/in_game_dispatch", Layer::Entry),
    ("app/initialize.rs", Layer::Entry),
    ("app/input/", Layer::Input),
    ("app/input/abort.rs", Layer::Menus),
    ("app/input/briefing_diplomacy.rs", Layer::Menus),
    ("app/input/chat.rs", Layer::Messages),
    ("app/input/chrome_input.rs", Layer::Presentation),
    ("app/input/command_bar_input.rs", Layer::Presentation),
    ("app/input/connection.rs", Layer::Menus),
    ("app/input/coop_score.rs", Layer::Pages),
    ("app/input/dialog_page.rs", Layer::Menus),
    ("app/input/diplomacy.rs", Layer::Menus),
    ("app/input/hotkeys", Layer::Leaf),
    ("app/input/ime.rs", Layer::Entry),
    ("app/input/in_game_options.rs", Layer::Menus),
    ("app/input/in_game_shell_layout.rs", Layer::Menus),
    ("app/input/keyboard.rs", Layer::Menus),
    ("app/input/layout_edit.rs", Layer::Presentation),
    ("app/input/mac_pointer.rs", Layer::Leaf),
    ("app/input/menus_state.rs", Layer::Menus),
    ("app/input/messages.rs", Layer::Messages),
    ("app/input/multiplayer_setup.rs", Layer::Pages),
    ("app/input/pause_menu.rs", Layer::Menus),
    ("app/input/precedence.rs", Layer::Entry),
    ("app/input/restate.rs", Layer::Menus),
    ("app/input/sidebar_eva.rs", Layer::Leaf),
    ("app/input/sound.rs", Layer::Menus),
    ("app/input/superweapon_cameo.rs", Layer::Presentation),
    ("app/input/surrender.rs", Layer::Menus),
    ("app/input/taunt.rs", Layer::Messages),
    ("app/input/tooltips.rs", Layer::Presentation),
    ("app/input_driver.rs", Layer::Entry),
    ("app/input_layer/", Layer::Input),
    ("app/lan_service", Layer::Services),
    ("app/lan_service_driver/", Layer::Entry),
    ("app/loading/", Layer::Entry),
    ("app/loading/campaign_presentation.rs", Layer::Pages),
    ("app/loading/composition.rs", Layer::Pages),
    ("app/loading/progress_row.rs", Layer::Pages),
    ("app/loading/progress_state.rs", Layer::Pages),
    ("app/loading/pump/screen.rs", Layer::Entry),
    ("app/loading/render", Layer::Pages),
    ("app/map_picture_session.rs", Layer::Entry),
    ("app/match_audio.rs", Layer::Match),
    ("app/match_bootstrap.rs", Layer::Match),
    ("app/match_diagnostics.rs", Layer::Match),
    ("app/match_hold.rs", Layer::Entry),
    ("app/match_layer/", Layer::Match),
    ("app/match_protocol/", Layer::Match),
    ("app/match_runtime/", Layer::Match),
    ("app/match_runtime/frame_effects.rs", Layer::Entry),
    ("app/match_runtime/frame_pacer.rs", Layer::Leaf),
    ("app/match_runtime/narrative_driver.rs", Layer::Entry),
    ("app/match_runtime/network_failure.rs", Layer::Menus),
    ("app/match_runtime/network_match_driver.rs", Layer::Entry),
    ("app/match_runtime/redraw_gate.rs", Layer::Leaf),
    ("app/match_runtime/restore.rs", Layer::Entry),
    ("app/match_runtime/sim_tick_driver.rs", Layer::Entry),
    ("app/match_runtime/stage_result.rs", Layer::Pages),
    ("app/match_runtime/state.rs", Layer::Entry),
    ("app/match_runtime/super_selection.rs", Layer::Input),
    ("app/match_runtime/telemetry.rs", Layer::Leaf),
    ("app/match_runtime/watching.rs", Layer::Input),
    ("app/menus_driver.rs", Layer::Entry),
    ("app/menus_layer/", Layer::Menus),
    ("app/mobile_hud.rs", Layer::Presentation),
    ("app/mod.rs", Layer::Entry),
    ("app/network_goodbye.rs", Layer::Entry),
    ("app/new_mod.rs", Layer::Pages),
    ("app/online_driver/", Layer::Entry),
    ("app/online_layer/", Layer::Navigation),
    ("app/persistence/commands.rs", Layer::Entry),
    ("app/persistence/launcher_apply.rs", Layer::Entry),
    ("app/persistence/mod.rs", Layer::Entry),
    ("app/persistence/resource_load.rs", Layer::Entry),
    ("app/presentation/", Layer::Presentation),
    ("app/presentation/sidebar_surface.rs", Layer::Leaf),
    ("app/presentation_layer/", Layer::Presentation),
    ("app/radar_movie.rs", Layer::Presentation),
    ("app/random_map_file.rs", Layer::Entry),
    ("app/redraw_policy.rs", Layer::Entry),
    ("app/services_layer/", Layer::Services),
    ("app/services_protocol.rs", Layer::Services),
    ("app/shell_campaign.rs", Layer::Pages),
    ("app/shell_capture_driver.rs", Layer::Entry),
    ("app/shell_capture_layer/", Layer::Capture),
    ("app/shell_cursor_context.rs", Layer::Entry),
    ("app/shell_driver.rs", Layer::Entry),
    ("app/shell_driver/", Layer::Entry),
    ("app/shell_lan.rs", Layer::Pages),
    ("app/shell_load_saved_game.rs", Layer::Pages),
    ("app/shell_main_menu.rs", Layer::Pages),
    ("app/shell_maps.rs", Layer::Pages),
    ("app/shell_menu.rs", Layer::Pages),
    ("app/shell_mod_import.rs", Layer::Pages),
    ("app/shell_mods.rs", Layer::Pages),
    ("app/shell_movies_credits.rs", Layer::Pages),
    ("app/shell_network_setup", Layer::Pages),
    ("app/shell_network_setup/agreement.rs", Layer::Match),
    ("app/shell_play_profiles.rs", Layer::Pages),
    ("app/shell_random_map.rs", Layer::Pages),
    ("app/shell_saved_games.rs", Layer::Menus),
    ("app/shell_saved_seeds.rs", Layer::Pages),
    ("app/shell_skirmish.rs", Layer::Pages),
    ("app/shell_skirmish_setups.rs", Layer::Pages),
    ("app/shell_skirmish_team_menus.rs", Layer::Pages),
    ("app/shell_wol", Layer::Pages),
    ("app/shell_wol/live_service", Layer::Services),
    ("app/shell_wol/lobby_phrases.rs", Layer::Services),
    ("app/shell_wol_driver/", Layer::Entry),
    ("app/sidebar_projection.rs", Layer::Presentation),
    ("app/spawn_launch.rs", Layer::Entry),
    ("app/spawn_probe.rs", Layer::Entry),
    ("app/spawn_room.rs", Layer::Services),
    ("app/start_probe.rs", Layer::Entry),
    ("app/state.rs", Layer::Entry),
    ("app/tactical_capture_layer/", Layer::Capture),
    ("app/telemetry_capture.rs", Layer::Entry),
    ("app/telemetry_map_view.rs", Layer::Entry),
    ("app/ui_modules/", Layer::Presentation),
    ("app/updater/", Layer::Pages),
    ("asset_tools/", Layer::Entry),
    ("audio/", Layer::Audio),
    ("bin/", Layer::Entry),
    ("entry.rs", Layer::Entry),
    ("i18n/", Layer::I18n),
    ("lib.rs", Layer::Entry),
    ("main.rs", Layer::Entry),
    ("render/", Layer::Render),
    ("subtitle_preview.rs", Layer::Entry),
    ("touch_hud.rs", Layer::Leaf),
    ("ui/", Layer::Ui),
    ("web.rs", Layer::Entry),
    ("web/", Layer::Leaf),
    ("web/loop_wake.rs", Layer::Entry),
    ("web/retail_reader.rs", Layer::Entry),
    ("web/sim_worker.rs", Layer::Render),
];

/// Items of files that hold code of several layers, with their layer: (file,
/// item, layer). The item is a module-level item, or a function of
/// `impl App`, by name, or a type's function as `Type::name`; a type's entry
/// places its functions too. Code inside a placed function or item sits in
/// its layer, and so does the name of it. In a file with entries, bare names
/// of the file's own items count too, since a placed item may sit below
/// them. A chain that moves an item out of such a file, or splits it,
/// deletes its entries ([`client_layer_items_are_defined`]).
#[rustfmt::skip]
const LAYER_ITEMS: &[(&str, &str, Layer)] = &[];

/// Names code of any layer may name, by the file that defines them.
const EXEMPT_NAMES: &[(&str, &str)] = &[];

/// Every client file has a layer: a prefix in [`CLIENT_LAYERS`] covers it,
/// as [`client_files`] fails on a file in no listed root. Every prefix is
/// some file's longest, so the table holds no dead entry.
#[test]
fn client_files_have_a_layer() {
    assert_sorted(
        CLIENT_LAYERS.iter().map(|&(prefix, _)| prefix),
        "CLIENT_LAYERS",
    );
    let mut used = BTreeSet::new();
    let mut unplaced = Vec::new();
    for (file, _) in client_files() {
        match longest_prefix(CLIENT_LAYERS, file) {
            Some((prefix, _)) => {
                used.insert(prefix);
            }
            None => unplaced.push(file),
        }
    }
    let unused: Vec<&str> = CLIENT_LAYERS
        .iter()
        .map(|&(prefix, _)| prefix)
        .filter(|prefix| !used.contains(prefix))
        .collect();
    assert!(
        unplaced.is_empty() && unused.is_empty(),
        "client files no prefix of CLIENT_LAYERS covers: {unplaced:#?}\n\
         prefixes that are no file's longest: {unused:#?}\n\
         Give a new file or folder the layer its code belongs to once the chains land, in \
         CLIENT_LAYERS (src/architecture_guards/client_layers.rs), and delete a prefix that \
         places no file."
    );
}

/// Every [`LAYER_ITEMS`] entry places something: its file defines the item
/// (a module-level item or a function of `impl App` by name, or a type's
/// function as `Type::name`), and the item sits in another layer than its
/// file. An entry goes when a chain moves its item out or splits its file.
#[test]
fn client_layer_items_are_defined() {
    assert_sorted(
        LAYER_ITEMS.iter().map(|&(file, item, _)| (file, item)),
        "LAYER_ITEMS",
    );
    let files: HashMap<&str, &str> = client_files().into_iter().collect();
    let mut stale = Vec::new();
    for &(file, item, layer) in LAYER_ITEMS {
        let Some(&code) = files.get(file) else {
            stale.push(format!("{file}: not a client file"));
            continue;
        };
        if !read_module(file, code, "").defines(item) {
            stale.push(format!("{file}: defines no `{item}`"));
        } else if longest_prefix(CLIENT_LAYERS, file).map(|(_, own)| own) == Some(layer) {
            stale.push(format!(
                "{file}: `{item}` sits in its file's layer, {layer:?}"
            ));
        }
    }
    assert!(
        stale.is_empty(),
        "LAYER_ITEMS entries that place nothing:\n{}\n\
         Delete each, or name the item as its file defines it now: a module-level item or a \
         function of `impl App` by name, or a type's function as `Type::name`.",
        stale.join("\n")
    );
}

/// The client's code names only its own layer and the ones below it, but for
/// the names [`LAYER_PINS`] pins: what counts as naming is in the module
/// doc. A new name of a higher layer fails, and so does a pin above its
/// count, so the pins only fall as the chains convert the files.
#[test]
fn client_code_names_only_its_layer_and_below() {
    let src_root = super::src_root();
    let sources: HashMap<&str, &str> = source_files(&src_root)
        .iter()
        .map(|file| (file.rel.as_str(), file.source.as_str()))
        .collect();
    let files: Vec<(&str, &str, &str)> = client_files()
        .into_iter()
        .map(|(rel, code)| (rel, code, sources[rel]))
        .collect();
    let placement = Placement::new(CLIENT_LAYERS, LAYER_ITEMS, EXEMPT_NAMES);
    let tree = Tree::new(&files, &placement);
    let refs = tree.upward_refs();
    let found = tree.names(&refs, &client_closure_scan().found);
    assert_sorted(
        LAYER_PINS.iter().map(|&(file, layer, _)| (file, layer)),
        "LAYER_PINS",
    );
    if let Some(failure) = layer_pin_failure(&found, LAYER_PINS) {
        panic!("{failure}");
    }
}

/// The ratchet: per client file and layer above the file's own, the count of
/// distinct names its code gives that layer (items, `Type::f` functions and
/// modules), exactly. Names, not places: naming a function again, in the
/// same function or in both halves of one split in two, moves no pin, while
/// a new name does. A chain lowers the pins of the files it converts and
/// deletes those it empties, by the lines the failure prints.
#[rustfmt::skip]
const LAYER_PINS: &[(&str, Layer, usize)] = &[];

/// The failure [`client_code_names_only_its_layer_and_below`] reports for
/// the names `found` (by file and layer) against `pins`, if they differ.
fn layer_pin_failure(
    found: &BTreeMap<(&str, Layer), (&str, Vec<(String, usize)>)>,
    pins: &[(&str, Layer, usize)],
) -> Option<String> {
    let pins: Vec<((&str, Layer), usize)> = pins
        .iter()
        .map(|&(file, layer, count)| ((file, layer), count))
        .collect();
    let (changes, lines) = exact_pin_changes(found, &pins, |(file, layer)| {
        format!("\"{file}\", Layer::{layer:?}")
    });
    (!changes.is_empty()).then(|| {
        format!(
            "names of a layer above the file's own, by file and that layer \
             (pinned -> found [name:line]):\n{}\n\
             More: code names a layer above its own. Return the request as data, or take the \
             value from your caller; the module doc of src/architecture_guards/client_layers.rs \
             names the layers.\n\
             Fewer, or a file gone: lower or delete the pin, so the ratchet keeps them out.\n\
             Lines for LAYER_PINS (sorted by file and layer):\n{}",
            changes.join("\n"),
            lines.join("\n")
        )
    })
}

/// Where code sits: each file at the layer of its longest prefix in a table
/// shaped as [`CLIENT_LAYERS`], and the items a table shaped as
/// [`LAYER_ITEMS`] places.
struct Placement {
    files: &'static [(&'static str, Layer)],
    /// The placed items by file, as (type or "", name).
    items: HashMap<&'static str, HashMap<(&'static str, &'static str), Layer>>,
    /// Names code of any layer may name, as [`EXEMPT_NAMES`].
    exempt: &'static [(&'static str, &'static str)],
}

impl Placement {
    fn new(
        files: &'static [(&'static str, Layer)],
        items: &'static [(&'static str, &'static str, Layer)],
        exempt: &'static [(&'static str, &'static str)],
    ) -> Self {
        let mut placed: HashMap<&str, HashMap<(&str, &str), Layer>> = HashMap::new();
        for &(file, item, layer) in items {
            let (ty, name) = item.split_once("::").unwrap_or(("", item));
            placed.entry(file).or_default().insert((ty, name), layer);
        }
        Placement {
            files,
            items: placed,
            exempt,
        }
    }

    /// The layer of the file at `rel`: its longest prefix's.
    fn file(&self, rel: &str) -> Option<Layer> {
        longest_prefix(self.files, rel).map(|(_, layer)| layer)
    }

    /// The layer an entry gives function or item `name` of the file at
    /// `rel`, defined in an `impl` block of type `ty`: the entry for
    /// `ty::name`; the one for `name`, if it is no other type's than `App`;
    /// or the type's.
    fn item(&self, rel: &str, name: &str, ty: Option<&str>) -> Option<Layer> {
        let placed = self.items.get(rel)?;
        let own = ty.and_then(|ty| placed.get(&(ty, name)));
        let named = || {
            ty.is_none_or(|ty| ty == "App")
                .then(|| placed.get(&("", name)))
                .flatten()
        };
        let typed = || ty.and_then(|ty| placed.get(&("", ty)));
        own.or_else(named).or_else(typed).copied()
    }
}

/// The longest prefix of `rel` in `table`, with its layer.
fn longest_prefix(
    table: &'static [(&'static str, Layer)],
    rel: &str,
) -> Option<(&'static str, Layer)> {
    table
        .iter()
        .filter(|&&(prefix, _)| rel.starts_with(prefix))
        .max_by_key(|&&(prefix, _)| prefix.len())
        .copied()
}

/// What a module-level item is, as the scan reads it.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A `struct`, `enum`, `union`, `trait` or `type`: a path through it
    /// names an associated item.
    Type,
    /// A `mod` item, whose name names its module.
    Mod,
    /// A free `fn`, a `const` or a `static`.
    Other,
}

/// The keywords of the module-level items the scan reads, besides `fn`.
const ITEM_KEYWORDS: [&str; 8] = [
    "const", "enum", "mod", "static", "struct", "trait", "type", "union",
];

/// Rust's keywords, which no name stands for.
const KEYWORDS: &[&str] = &[
    "Self", "abstract", "as", "async", "await", "become", "box", "break", "const", "continue",
    "crate", "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "union", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// One client file, as the scan reads it.
struct Module<'a> {
    rel: &'a str,
    /// Its production text.
    code: &'a str,
    /// Its module-level items (outside `fn`, `impl` and `trait` bodies), the
    /// first of each name.
    items: HashMap<&'a str, Kind>,
    /// Where each module-level type, constant and static starts and ends.
    spans: Vec<(usize, usize, &'a str)>,
    /// Its `fn`s with a body, in order.
    fns: Vec<Func<'a>>,
    /// Its `impl` blocks, in order.
    impls: Vec<Block<'a>>,
    /// Each leaf of its `use` trees: its path, the name it binds (`None` for
    /// a glob) and the offset of its last segment.
    uses: Vec<(Vec<&'a str>, Option<&'a str>, usize)>,
    /// Where each `use` declaration starts and ends, in order.
    use_spans: Vec<(usize, usize)>,
    /// The modules its `#[path]` attributes declare: each one's name and
    /// file.
    remaps: Vec<(&'a str, String)>,
}

/// A `fn` with a body.
struct Func<'a> {
    name: &'a str,
    /// The offsets of its `fn` keyword and its name.
    start: usize,
    name_at: usize,
    /// The offsets of its body's braces.
    open: usize,
    close: usize,
    /// The innermost `fn` around it.
    outer: Option<usize>,
    /// The innermost `impl` block around it.
    owner: Option<usize>,
    /// Whether it is an associated function of `owner`, rather than one
    /// inside the body of another.
    method: bool,
}

/// An `impl` block.
struct Block<'a> {
    /// Its self type's path, and the path's last segment.
    path: &'a str,
    name: &'a str,
    /// Whether it implements a trait.
    of_trait: bool,
    /// The offsets of its body's braces.
    open: usize,
    close: usize,
}

impl Module<'_> {
    /// Whether the module defines `item` as a [`LAYER_ITEMS`] entry names
    /// it: a module-level item or a function of `impl App` by name, or a
    /// type's function as `Type::name`.
    fn defines(&self, item: &str) -> bool {
        let function_of = |ty: &str, name: &str| {
            self.fns.iter().any(|func| {
                func.method
                    && func.name == name
                    && func.owner.is_some_and(|owner| self.impls[owner].name == ty)
            })
        };
        match item.split_once("::") {
            Some((ty, name)) => function_of(ty, name),
            None => {
                self.items.get(item).is_some_and(|&kind| kind != Kind::Mod)
                    || function_of("App", item)
            }
        }
    }
}

/// The items, functions, `impl` blocks and `use` trees of the file at `rel`,
/// read from its production text `code`, and its `#[path]` attributes, read
/// from `source`.
fn read_module<'a>(rel: &'a str, code: &'a str, source: &'a str) -> Module<'a> {
    let bytes = code.as_bytes();
    let impls: Vec<Block<'a>> = impl_block_paths(code)
        .into_iter()
        .map(|(path, of_trait, open, close)| {
            let path = path.trim_start_matches('&').trim();
            Block {
                path,
                name: path.rsplit("::").next().unwrap_or("").trim(),
                of_trait,
                open,
                close,
            }
        })
        .collect();
    let mut fns: Vec<Func<'a>> = Vec::new();
    let mut keywords = Vec::new();
    let mut around: Vec<usize> = Vec::new();
    for (at, word) in identifiers(code) {
        if word != "fn" {
            if word == "use" || ITEM_KEYWORDS.contains(&word) {
                keywords.push((at, word));
            }
            continue;
        }
        let Some(span) = fn_at(code, at) else {
            continue;
        };
        let Some(body) = span.body else {
            continue;
        };
        let open = offset_in(code, body) - 1;
        while around.last().is_some_and(|&outer| fns[outer].close < at) {
            around.pop();
        }
        let outer = around.last().copied();
        let owner = impls
            .iter()
            .enumerate()
            .filter(|(_, block)| block.open < at && at < block.close)
            .max_by_key(|(_, block)| block.open)
            .map(|(index, _)| index);
        let method = owner
            .is_some_and(|owner| outer.is_none_or(|outer| fns[outer].open < impls[owner].open));
        around.push(fns.len());
        fns.push(Func {
            name: span.name,
            start: at,
            name_at: offset_in(code, span.name),
            open,
            close: open + 1 + body.len(),
            outer,
            owner,
            method,
        });
    }
    // The bodies module-level items are outside of, merged to the outermost.
    let mut bodies: Vec<(usize, usize)> = fns
        .iter()
        .map(|func| (func.open, func.close))
        .chain(impls.iter().map(|block| (block.open, block.close)))
        .chain(trait_blocks(code))
        .collect();
    bodies.sort_unstable();
    let mut outermost: Vec<(usize, usize)> = Vec::new();
    for (open, close) in bodies {
        match outermost.last_mut() {
            Some(last) if open < last.1 => last.1 = last.1.max(close),
            _ => outermost.push((open, close)),
        }
    }
    let in_body = |at: usize| {
        let index = outermost.partition_point(|&(open, _)| open < at);
        index > 0 && at < outermost[index - 1].1
    };
    let mut items = HashMap::new();
    for func in &fns {
        if func.owner.is_none() && !in_body(func.start) {
            items.entry(func.name).or_insert(Kind::Other);
        }
    }
    let mut spans = Vec::new();
    let mut uses = Vec::new();
    let mut use_spans: Vec<(usize, usize)> = Vec::new();
    for (at, word) in keywords {
        let after = at + word.len();
        if word == "use" {
            if use_spans.last().is_some_and(|&(_, end)| at < end) {
                continue;
            }
            let Some(semicolon) = code[after..].find(';') else {
                continue;
            };
            let tree = &code[after..after + semicolon];
            if skip_space(code, after) == after || tree.trim_start().starts_with('<') {
                continue;
            }
            use_spans.push((at, after + semicolon + 1));
            uses.extend(use_leaves(tree, after));
            continue;
        }
        // `'static` is a lifetime, and `const fn` a function.
        if in_body(at) || (at > 0 && bytes[at - 1] == b'\'') {
            continue;
        }
        let name_at = skip_space(code, after);
        let Some(name) = ident_at(code, name_at).filter(|_| name_at > after) else {
            continue;
        };
        if word == "const" && ["async", "extern", "fn", "unsafe"].contains(&name) {
            continue;
        }
        let kind = match word {
            "mod" => Kind::Mod,
            "const" | "static" => Kind::Other,
            _ => Kind::Type,
        };
        items.entry(name).or_insert(kind);
        if kind != Kind::Mod {
            spans.push((at, item_end(code, name_at + name.len()), name));
        }
    }
    Module {
        rel,
        code,
        items,
        spans,
        fns,
        impls,
        uses,
        use_spans,
        remaps: path_attributes(rel, source),
    }
}

/// Each identifier in blanked `code` with its offset: a whole run of
/// identifier bytes that does not start with a digit (`1u8` is a number).
fn identifiers(code: &str) -> impl Iterator<Item = (usize, &str)> {
    let bytes = code.as_bytes();
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < bytes.len() {
            let start = at;
            if !is_ident_byte(bytes[at]) {
                at += 1;
                continue;
            }
            while at < bytes.len() && is_ident_byte(bytes[at]) {
                at += 1;
            }
            if !bytes[start].is_ascii_digit() {
                return Some((start, &code[start..at]));
            }
        }
        None
    })
}

/// The identifier that starts at `at` in `code`, if one does.
fn ident_at(code: &str, at: usize) -> Option<&str> {
    let rest = code.as_bytes().get(at..)?;
    let len = rest.iter().take_while(|&&b| is_ident_byte(b)).count();
    (len > 0 && !rest[0].is_ascii_digit()).then(|| &code[at..at + len])
}

/// The offset of the first byte at or after `from` in `code` that is not
/// whitespace.
fn skip_space(code: &str, from: usize) -> usize {
    code.len() - code[from..].trim_start().len()
}

/// What follows a name.
#[derive(PartialEq)]
enum Next {
    /// `(`, also after a turbofish: a call.
    Call,
    /// `!`, but not `!=`: a macro.
    Macro,
    Other,
}

/// What follows the name that ends at `end` in `code`.
fn next_after(code: &str, end: usize) -> Next {
    let bytes = code.as_bytes();
    let mut at = skip_space(code, end);
    if code[at..].starts_with("::") {
        let open = skip_space(code, at + 2);
        if bytes.get(open) == Some(&b'<') {
            if let Some(close) = closing(code, open, b'<', b'>') {
                at = skip_space(code, close + 1);
            }
        }
    }
    match bytes.get(at) {
        Some(b'(') => Next::Call,
        Some(b'!') if bytes.get(at + 1) != Some(&b'=') => Next::Macro,
        _ => Next::Other,
    }
}

/// Where the item whose header goes on at `from` in `code` ends: at its `;`
/// or at the brace that closes its body.
fn item_end(code: &str, from: usize) -> usize {
    let bytes = code.as_bytes();
    let mut depth = 0i32;
    for at in from..bytes.len() {
        match bytes[at] {
            b'(' | b'[' | b'<' => depth += 1,
            b'>' if matches!(bytes[at - 1], b'-' | b'=') => {}
            b')' | b']' | b'>' => depth -= 1,
            b';' if depth <= 0 => return at,
            b'{' if depth <= 0 => return closing(code, at, b'{', b'}').unwrap_or(code.len()),
            _ => {}
        }
    }
    code.len()
}

/// The leaves of the `use` tree `text`, which starts at offset `base` of its
/// file: each one's path, the name it binds (`None` for a glob) and the
/// offset of its last segment.
fn use_leaves(text: &str, base: usize) -> Vec<(Vec<&str>, Option<&str>, usize)> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let len = if bytes[at..].starts_with(b"::") {
            2
        } else if b"{},*".contains(&bytes[at]) {
            1
        } else {
            ident_at(text, at).map_or(0, str::len)
        };
        if len == 0 {
            at += 1;
            continue;
        }
        tokens.push((base + at, &text[at..at + len]));
        at += len;
    }
    let mut leaves = Vec::new();
    use_subtree(&tokens, &mut 0, Vec::new(), &mut leaves);
    leaves.retain(|(path, _, _)| !path.is_empty());
    leaves
}

/// Reads the `use` tree at token `next` of `tokens`, under the path `path`,
/// into `leaves`.
fn use_subtree<'a>(
    tokens: &[(usize, &'a str)],
    next: &mut usize,
    mut path: Vec<&'a str>,
    leaves: &mut Vec<(Vec<&'a str>, Option<&'a str>, usize)>,
) {
    let peek = |next: usize| tokens.get(next).map(|&(_, token)| token);
    while let Some(&(at, token)) = tokens.get(*next) {
        match token {
            "{" => {
                *next += 1;
                while peek(*next).is_some_and(|token| token != "}") {
                    use_subtree(tokens, next, path.clone(), leaves);
                    if peek(*next) == Some(",") {
                        *next += 1;
                    }
                }
                *next += 1;
                return;
            }
            "*" => {
                *next += 1;
                leaves.push((path, None, at));
                return;
            }
            "," | "}" => return,
            "::" => *next += 1,
            name => {
                *next += 1;
                if peek(*next) == Some("::") {
                    path.push(name);
                    continue;
                }
                let mut bind = if name == "self" {
                    path.last().copied()
                } else {
                    path.push(name);
                    Some(name)
                };
                if peek(*next) == Some("as") {
                    bind = peek(*next + 1);
                    *next += 2;
                }
                if let Some(bind) = bind {
                    leaves.push((path, Some(bind), at));
                }
                return;
            }
        }
    }
}

/// The modules `#[path = ".."] mod name;` declares in `source`, the file at
/// `rel`: each one's name and file (path from `src/`).
fn path_attributes<'a>(rel: &str, source: &'a str) -> Vec<(&'a str, String)> {
    let dir = rel.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut out = Vec::new();
    for (at, attribute) in source.match_indices("#[path") {
        let Some(rest) = source[at + attribute.len()..]
            .trim_start()
            .strip_prefix('=')
        else {
            continue;
        };
        let Some((target, rest)) = rest
            .trim_start()
            .strip_prefix('"')
            .and_then(|rest| rest.split_once('"'))
        else {
            continue;
        };
        let Some(mut rest) = rest.strip_prefix(']').map(str::trim_start) else {
            continue;
        };
        if let Some(after) = rest.strip_prefix("pub") {
            let after = match after.strip_prefix('(').map(|inner| inner.split_once(')')) {
                None => after,
                Some(Some((scope, after)))
                    if !scope.is_empty() && scope.bytes().all(|b| b.is_ascii_lowercase()) =>
                {
                    after
                }
                Some(_) => continue,
            };
            let trimmed = after.trim_start();
            if trimmed.len() == after.len() {
                continue;
            }
            rest = trimmed;
        }
        let Some(after) = rest.strip_prefix("mod") else {
            continue;
        };
        let name_rest = after.trim_start();
        let len = name_rest.bytes().take_while(|&b| is_ident_byte(b)).count();
        if name_rest.len() == after.len()
            || len == 0
            || target.is_empty()
            || !name_rest[len..].trim_start().starts_with(';')
        {
            continue;
        }
        let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
        for part in target.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                part => parts.push(part),
            }
        }
        out.push((&name_rest[..len], parts.join("/")));
    }
    out
}

/// A module's path from the crate root, by its file's path from `src/`.
fn module_path(rel: &str) -> Vec<&str> {
    let mut path: Vec<&str> = rel.strip_suffix(".rs").unwrap_or(rel).split('/').collect();
    if path
        .last()
        .is_some_and(|last| ["lib", "mod"].contains(last))
    {
        path.pop();
    }
    path
}

/// The innermost `fn` of `module` around offset `at`, from its keyword to
/// its closing brace.
fn fn_around(module: &Module<'_>, at: usize) -> Option<usize> {
    let mut index = module
        .fns
        .partition_point(|func| func.start <= at)
        .checked_sub(1)?;
    while module.fns[index].close < at {
        index = module.fns[index].outer?;
    }
    Some(index)
}

/// `f` of each of `items`, in order, on several threads.
fn on_threads<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(items.len()).max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else {
                            break done;
                        };
                        done.push((index, f(item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("layer scan worker"))
            .collect()
    });
    done.sort_unstable_by_key(|&(index, _)| index);
    done.into_iter().map(|(_, result)| result).collect()
}

/// What a name stands for.
#[derive(Clone, Copy, PartialEq)]
enum Res<'a> {
    /// A module, by its file.
    Module(usize),
    /// An item: the file that defines it, and its name.
    Item(usize, &'a str),
}

/// What a name names, as the pins count it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Label<'a> {
    /// An item, by its name.
    Item(&'a str),
    /// A type's associated function: the type's name and its own.
    Method(&'a str, &'a str),
    /// A module, by its file.
    Module(usize),
}

/// What a place names: the file of the code it names, that code's layer, and
/// the name.
type Target<'a> = (usize, Layer, Label<'a>);

/// A place where a module's code names a layer above the code's own.
struct Ref<'a> {
    at: usize,
    layer: Layer,
    file: usize,
    label: Label<'a>,
}

/// The client's module tree, and what each module's names stand for.
struct Tree<'a> {
    modules: Vec<Module<'a>>,
    /// Each module's path from the crate root, after `#[path]` remaps, its
    /// parent and its child modules.
    paths: Vec<Vec<&'a str>>,
    parents: Vec<Option<usize>>,
    children: Vec<HashMap<&'a str, usize>>,
    /// The `use` leaf that binds each name of each module (the last one), and
    /// each module's globs.
    bindings: Vec<HashMap<&'a str, usize>>,
    globs: Vec<Vec<usize>>,
    /// The names each module's bindings and globs bring in.
    imported: Vec<HashSet<&'a str>>,
    /// The type of each module's `impl` blocks, as (the file that defines
    /// it, its name).
    selves: Vec<Vec<(usize, &'a str)>>,
    /// The file of each inherent associated function, by (the file that
    /// defines its type, the type's name, its name). Rust allows one per
    /// name and type, so the file is exact.
    methods: HashMap<(usize, &'a str, &'a str), usize>,
    /// The crate root, the `app` module and `App`.
    root: Option<usize>,
    app_module: Option<usize>,
    app: Option<(usize, &'a str)>,
    /// Each module's layer, and whether `placement` places items of it.
    layers: Vec<Layer>,
    mixed: Vec<bool>,
    placement: &'a Placement,
}

impl<'a> Tree<'a> {
    /// The tree of `files` (path from `src/`, production text, source).
    fn new(files: &[(&'a str, &'a str, &'a str)], placement: &'a Placement) -> Self {
        let modules = on_threads(files, |&(rel, code, source)| read_module(rel, code, source));
        let mut order: Vec<usize> = (0..modules.len()).collect();
        order.sort_unstable_by_key(|&m| modules[m].rel);
        let by_rel: HashMap<&str, usize> = modules
            .iter()
            .enumerate()
            .map(|(m, module)| (module.rel, m))
            .collect();
        let mut paths: Vec<Vec<&'a str>> = modules
            .iter()
            .map(|module| module_path(module.rel))
            .collect();
        let mut remaps = Vec::new();
        for &m in &order {
            for (name, target) in &modules[m].remaps {
                if let Some(&file) = by_rel.get(target.as_str()) {
                    remaps.push((m, file, *name));
                }
            }
        }
        // A remapped module's own `#[path]` children follow it.
        for _ in 0..8 {
            let mut changed = false;
            for &(m, file, name) in &remaps {
                let mut path = paths[m].clone();
                path.push(name);
                if paths[file] != path {
                    paths[file] = path;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let by_path: HashMap<Vec<&'a str>, usize> =
            order.iter().map(|&m| (paths[m].clone(), m)).collect();
        let mut parents = vec![None; modules.len()];
        let mut children = vec![HashMap::new(); modules.len()];
        for (m, path) in paths.iter().enumerate() {
            if let Some((name, parent)) = path.split_last() {
                if let Some(&parent) = by_path.get(parent) {
                    parents[m] = Some(parent);
                    children[parent].insert(*name, m);
                }
            }
        }
        let mut bindings = Vec::with_capacity(modules.len());
        let mut globs = Vec::with_capacity(modules.len());
        for module in &modules {
            let mut bound = HashMap::new();
            let mut globbed = Vec::new();
            for (index, &(_, bind, _)) in module.uses.iter().enumerate() {
                match bind {
                    Some(name) => {
                        bound.insert(name, index);
                    }
                    None => globbed.push(index),
                }
            }
            bindings.push(bound);
            globs.push(globbed);
        }
        let layers = modules
            .iter()
            .map(|module| placement.file(module.rel).unwrap_or(Layer::Leaf))
            .collect();
        let mixed = modules
            .iter()
            .map(|module| placement.items.contains_key(module.rel))
            .collect();
        let root = by_path.get(&Vec::new()).copied();
        let app_module = by_path.get(&vec!["app"]).copied();
        let mut tree = Tree {
            modules,
            paths,
            parents,
            children,
            bindings,
            globs,
            imported: Vec::new(),
            selves: Vec::new(),
            methods: HashMap::new(),
            root,
            app_module,
            app: None,
            layers,
            mixed,
            placement,
        };
        tree.app = app_module
            .filter(|&m| tree.modules[m].items.get("App") == Some(&Kind::Type))
            .map(|m| (m, "App"));
        let mut globbed = vec![None; tree.modules.len()];
        tree.imported = (0..tree.modules.len())
            .map(|m| {
                let mut names: HashSet<&'a str> = tree.bindings[m].keys().copied().collect();
                names.extend(tree.glob_names(m, &mut globbed));
                names
            })
            .collect();
        tree.selves = tree
            .modules
            .iter()
            .enumerate()
            .map(|(m, module)| {
                module
                    .impls
                    .iter()
                    .map(|block| tree.self_type(m, block))
                    .collect()
            })
            .collect();
        let mut methods = HashMap::new();
        for &m in &order {
            for func in &tree.modules[m].fns {
                let Some(owner) = func.owner.filter(|_| func.method) else {
                    continue;
                };
                if !tree.modules[m].impls[owner].of_trait {
                    let (file, ty) = tree.selves[m][owner];
                    methods.entry((file, ty, func.name)).or_insert(m);
                }
            }
        }
        tree.methods = methods;
        tree
    }

    /// The names module `m`'s globs bring in: the items, bindings and child
    /// modules of each module a glob names, and what that module's own globs
    /// bring in. `done` keeps each module's, and an empty set while it is
    /// being read, which ends a cycle.
    fn glob_names(&self, m: usize, done: &mut Vec<Option<HashSet<&'a str>>>) -> HashSet<&'a str> {
        if let Some(names) = &done[m] {
            return names.clone();
        }
        done[m] = Some(HashSet::new());
        let mut names = HashSet::new();
        for &glob in &self.globs[m] {
            let Some((Res::Module(module), _)) = self.resolve(m, &self.modules[m].uses[glob].0, 0)
            else {
                continue;
            };
            names.extend(self.modules[module].items.keys().copied());
            names.extend(self.bindings[module].keys().copied());
            names.extend(self.children[module].keys().copied());
            names.extend(self.glob_names(module, done));
        }
        done[m] = Some(names.clone());
        names
    }

    /// The type an `impl` block of module `m` implements, as (the file that
    /// defines it, its name): its path resolved, or the block's own file and
    /// name where the path names no client type.
    fn self_type(&self, m: usize, block: &Block<'a>) -> (usize, &'a str) {
        let path: Vec<&'a str> = block.path.split("::").map(str::trim).collect();
        match self.resolve(m, &path, 0) {
            Some((Res::Item(file, name), _)) => (file, name),
            _ => (m, block.name),
        }
    }

    /// What `name` stands for in module `m`: an item it defines (not a
    /// `mod`), a child module, what a `use` binds it to, or what a glob
    /// brings in.
    fn member(&self, m: usize, name: &str, depth: usize) -> Option<Res<'a>> {
        if depth > 14 {
            return None;
        }
        let module = &self.modules[m];
        if let Some((&item, &kind)) = module.items.get_key_value(name) {
            if kind != Kind::Mod {
                return Some(Res::Item(m, item));
            }
        }
        if let Some(&child) = self.children[m].get(name) {
            return Some(Res::Module(child));
        }
        if let Some(&leaf) = self.bindings[m].get(name) {
            return self
                .resolve(m, &module.uses[leaf].0, depth + 1)
                .map(|(res, _)| res);
        }
        self.globs[m].iter().find_map(|&glob| {
            match self.resolve(m, &module.uses[glob].0, depth + 1)? {
                (Res::Module(globbed), _) => self.member(globbed, name, depth + 1),
                (Res::Item(..), _) => None,
            }
        })
    }

    /// Where the path `path` from module `m` starts: the module `crate`,
    /// `self` or `super` names, or what `lookup` finds for its first name;
    /// with the segments after that.
    fn path_start<'p>(
        &self,
        m: usize,
        path: &'p [&'a str],
        lookup: impl FnOnce(&'a str) -> Option<Res<'a>>,
    ) -> Option<(Res<'a>, &'p [&'a str])> {
        let (&first, rest) = path.split_first()?;
        match first {
            "crate" => Some((Res::Module(self.root?), rest)),
            "self" => Some((Res::Module(m), rest)),
            "super" => {
                let supers = path
                    .iter()
                    .take_while(|&&segment| segment == "super")
                    .count();
                let mut module = m;
                for _ in 0..supers {
                    module = self.parents[module]?;
                }
                Some((Res::Module(module), &path[supers..]))
            }
            "Self" => None,
            name => Some((lookup(name)?, rest)),
        }
    }

    /// What `rest` names from `start`: through modules to an item, with the
    /// segment after the item (an associated item's name).
    fn walk(
        &self,
        mut res: Res<'a>,
        rest: &[&'a str],
        depth: usize,
    ) -> Option<(Res<'a>, Option<&'a str>)> {
        for &segment in rest {
            match res {
                Res::Module(module) => res = self.member(module, segment, depth + 1)?,
                Res::Item(..) => return Some((res, Some(segment))),
            }
        }
        Some((res, None))
    }

    /// What the path `path` names from module `m`, with the segment after
    /// the item it reaches, if any.
    fn resolve(
        &self,
        m: usize,
        path: &[&'a str],
        depth: usize,
    ) -> Option<(Res<'a>, Option<&'a str>)> {
        if depth > 14 {
            return None;
        }
        let (start, rest) = self.path_start(m, path, |name| self.member(m, name, depth + 1))?;
        self.walk(start, rest, depth)
    }

    /// What a resolved name names: a module (but the crate root and `app`,
    /// which hold everything), or an item, or through a type, its inherent
    /// function `assoc`.
    fn target(&self, res: Res<'a>, assoc: Option<&'a str>) -> Option<Target<'a>> {
        match res {
            Res::Module(m) => (Some(m) != self.root && Some(m) != self.app_module)
                .then(|| (m, self.layers[m], Label::Module(m))),
            Res::Item(file, name) => {
                let is_type = self.modules[file].items.get(name) == Some(&Kind::Type);
                if let Some(function) = assoc.filter(|_| is_type) {
                    if let Some(&at) = self.methods.get(&(file, name, function)) {
                        let layer = self.item_layer(at, function, Some(name));
                        return Some((at, layer, Label::Method(name, function)));
                    }
                }
                Some((file, self.item_layer(file, name, None), Label::Item(name)))
            }
        }
    }

    /// The layer of function or item `name` of module `m`, defined in an
    /// `impl` block of type `ty`.
    fn item_layer(&self, m: usize, name: &str, ty: Option<&str>) -> Layer {
        if !self.mixed[m] {
            return self.layers[m];
        }
        self.placement
            .item(self.modules[m].rel, name, ty)
            .unwrap_or(self.layers[m])
    }

    /// The layer of the code at offset `at` of module `m`: its file's, or in
    /// a file whose items are placed, that of the `fn` or item around it.
    fn layer_at(&self, m: usize, at: usize) -> Layer {
        let module = &self.modules[m];
        if !self.mixed[m] {
            return self.layers[m];
        }
        if let Some(index) = fn_around(module, at) {
            let func = &module.fns[index];
            let ty = func.owner.map(|owner| module.impls[owner].name);
            return self.item_layer(m, func.name, ty);
        }
        match module
            .spans
            .iter()
            .find(|&&(start, end, _)| start <= at && at <= end)
        {
            Some(&(_, _, name)) => self.item_layer(m, name, None),
            None => self.layers[m],
        }
    }

    /// The type of the `impl` block around offset `at` of module `m`, through
    /// the `fn` around it.
    fn enclosing_type(&self, m: usize, at: usize) -> Option<(usize, &'a str)> {
        let module = &self.modules[m];
        if let Some(index) = fn_around(module, at) {
            return module.fns[index].owner.map(|owner| self.selves[m][owner]);
        }
        if module
            .spans
            .iter()
            .any(|&(start, end, _)| start <= at && at <= end)
        {
            return None;
        }
        let owner = module
            .impls
            .iter()
            .position(|block| block.open <= at && at <= block.close)?;
        Some(self.selves[m][owner])
    }

    /// [`Tree::member`] of module `m`, kept in `cache`.
    fn cached(
        &self,
        m: usize,
        name: &'a str,
        cache: &mut HashMap<&'a str, Option<Res<'a>>>,
    ) -> Option<Res<'a>> {
        *cache.entry(name).or_insert_with(|| self.member(m, name, 0))
    }

    /// The places where each module's code names a layer above the code's
    /// own, by module.
    fn upward_refs(&self) -> Vec<Vec<Ref<'a>>> {
        let modules: Vec<usize> = (0..self.modules.len()).collect();
        on_threads(&modules, |&m| self.module_refs(m))
    }

    /// The places where module `m`'s code names a layer above the code's
    /// own.
    fn module_refs(&self, m: usize) -> Vec<Ref<'a>> {
        let module = &self.modules[m];
        let mut refs = Vec::new();
        if self.layers[m] == Layer::Entry && !self.mixed[m] {
            return refs;
        }
        let mut record = |at: usize, target: Option<Target<'a>>| {
            if let Some((file, layer, label)) = target {
                if layer < self.layer_at(m, at) {
                    refs.push(Ref {
                        at,
                        layer,
                        file,
                        label,
                    });
                }
            }
        };
        for (path, _, at) in &module.uses {
            let target = self
                .resolve(m, path, 0)
                .and_then(|(res, assoc)| self.target(res, assoc));
            record(*at, target);
        }
        let code = module.code;
        let bytes = code.as_bytes();
        let in_use = |at: usize| {
            let index = module.use_spans.partition_point(|&(start, _)| start < at);
            index > 0 && at < module.use_spans[index - 1].1
        };
        let mut cache = HashMap::new();
        let mut path: Vec<&'a str> = Vec::new();
        let mut path_end = 0;
        for (at, word) in identifiers(code) {
            let before = at.checked_sub(1).map_or(b' ', |before| bytes[before]);
            let end = at + word.len();
            // A path, read whole: names joined by `::`.
            if at >= path_end && !b":.'#".contains(&before) {
                path.clear();
                path.push(word);
                let mut last = end;
                loop {
                    let colons = skip_space(code, last);
                    if !code[colons..].starts_with("::") {
                        break;
                    }
                    let next = skip_space(code, colons + 2);
                    let Some(segment) = ident_at(code, next) else {
                        break;
                    };
                    path.push(segment);
                    last = next + segment.len();
                }
                if path.len() > 1 {
                    path_end = last;
                    if !in_use(at) && next_after(code, last) != Next::Macro {
                        record(at, self.path_target(m, at, &path, &mut cache));
                    }
                }
            }
            if !b":.'#$".contains(&before) && !in_use(at) {
                record(at, self.bare_target(m, at, word, &mut cache));
            }
            if word == "self" && before != b'.' {
                record(at, self.self_call(m, at, end));
            }
        }
        refs
    }

    /// What the path `path` at offset `at` of module `m` names. `App::f` and
    /// `Self::f` name the inherent function `f` of `App` or of the type of
    /// the `impl` block around them, or nothing.
    fn path_target(
        &self,
        m: usize,
        at: usize,
        path: &[&'a str],
        cache: &mut HashMap<&'a str, Option<Res<'a>>>,
    ) -> Option<Target<'a>> {
        if let &[ty @ ("Self" | "App"), name] = path {
            let (file, ty) = if ty == "Self" {
                self.enclosing_type(m, at)?
            } else {
                match self.cached(m, ty, cache)? {
                    Res::Item(file, ty) => (file, ty),
                    Res::Module(_) => return None,
                }
            };
            let &defined = self.methods.get(&(file, ty, name))?;
            let layer = self.item_layer(defined, name, Some(ty));
            return Some((defined, layer, Label::Method(ty, name)));
        }
        let (start, rest) = self.path_start(m, path, |name| self.cached(m, name, cache))?;
        let (res, assoc) = self.walk(start, rest, 0)?;
        self.target(res, assoc)
    }

    /// What the bare name `word` at offset `at` of module `m` names: an item
    /// a `use` or glob brings in, or in a file whose items are placed, one of
    /// its own too, which a lower-case name names only where it is called.
    fn bare_target(
        &self,
        m: usize,
        at: usize,
        word: &'a str,
        cache: &mut HashMap<&'a str, Option<Res<'a>>>,
    ) -> Option<Target<'a>> {
        let module = &self.modules[m];
        let imported = self.imported[m].contains(word);
        let own = module.items.contains_key(word);
        let wanted = if self.mixed[m] {
            imported || own
        } else {
            imported && !own
        };
        if !wanted || KEYWORDS.contains(&word) {
            return None;
        }
        let code = module.code;
        let end = at + word.len();
        if !imported
            && word.starts_with(|c: char| c.is_ascii_lowercase())
            && next_after(code, end) != Next::Call
        {
            return None;
        }
        // A path's head, a macro, or the name of the `fn` it defines.
        let after = skip_space(code, end);
        let bytes = code.as_bytes();
        if code[after..].starts_with("::")
            || (bytes.get(after) == Some(&b'!') && bytes.get(after + 1) != Some(&b'='))
            || fn_around(module, at).is_some_and(|index| module.fns[index].name_at == at)
        {
            return None;
        }
        match self.cached(m, word, cache)? {
            Res::Item(file, name) => {
                Some((file, self.item_layer(file, name, None), Label::Item(name)))
            }
            Res::Module(_) => None,
        }
    }

    /// The inherent function of `App` that `self.f(..)`, whose `self` spans
    /// `at..end` of module `m`, calls inside an `impl App` block.
    fn self_call(&self, m: usize, at: usize, end: usize) -> Option<Target<'a>> {
        let code = self.modules[m].code;
        let bytes = code.as_bytes();
        let dot = skip_space(code, end);
        if bytes.get(dot) != Some(&b'.') {
            return None;
        }
        let name_at = skip_space(code, dot + 1);
        let name = ident_at(code, name_at)?;
        let open = skip_space(code, name_at + name.len());
        let turbofish =
            code[open..].starts_with("::") && bytes.get(skip_space(code, open + 2)) == Some(&b'<');
        if bytes.get(open) != Some(&b'(') && !turbofish {
            return None;
        }
        let app = self.app?;
        if self.enclosing_type(m, at)? != app {
            return None;
        }
        let &defined = self.methods.get(&(app.0, app.1, name))?;
        let layer = self.item_layer(defined, name, Some(app.1));
        Some((defined, layer, Label::Method(app.1, name)))
    }

    /// The names each module's code gives the layers above it, by file and
    /// layer, with the first place of each, from `refs` ([`Tree::upward_refs`])
    /// outside the closures over AppState `closures` lists by file (as
    /// [`closure_scan`] finds them) and but for the exempt names.
    fn names(
        &self,
        refs: &[Vec<Ref<'a>>],
        closures: &BTreeMap<&str, (&str, Vec<(&str, usize)>)>,
    ) -> BTreeMap<(&'a str, Layer), (&'a str, Vec<(String, usize)>)> {
        let mut found = BTreeMap::new();
        for (m, refs) in refs.iter().enumerate() {
            let module = &self.modules[m];
            let spans = closures
                .get(module.rel)
                .map_or(Vec::new(), |(code, finds)| closure_spans(code, finds));
            let mut first: BTreeMap<(Layer, usize, Label<'a>), usize> = BTreeMap::new();
            for named in refs {
                let exempt = match named.label {
                    Label::Item(name) => self
                        .placement
                        .exempt
                        .contains(&(self.modules[named.file].rel, name)),
                    _ => false,
                };
                if exempt
                    || spans
                        .iter()
                        .any(|&(start, end)| start < named.at && named.at < end)
                {
                    continue;
                }
                let at = first
                    .entry((named.layer, named.file, named.label))
                    .or_insert(named.at);
                *at = (*at).min(named.at);
            }
            let mut by_layer: BTreeMap<Layer, Vec<(usize, String, usize)>> = BTreeMap::new();
            for ((layer, file, label), at) in first {
                by_layer
                    .entry(layer)
                    .or_default()
                    .push((file, self.label(label), at));
            }
            for (layer, names) in by_layer {
                let mut list: Vec<(String, usize)> = names
                    .iter()
                    .map(|(file, label, at)| {
                        let shared = names.iter().filter(|(_, other, _)| other == label).count();
                        let label = if shared > 1 {
                            format!("{label} in {}", self.modules[*file].rel)
                        } else {
                            label.clone()
                        };
                        (label, *at)
                    })
                    .collect();
                list.sort_by_key(|&(_, at)| at);
                found.insert((module.rel, layer), (module.code, list));
            }
        }
        found
    }

    /// How a failure shows `label`.
    fn label(&self, label: Label<'a>) -> String {
        match label {
            Label::Item(name) => name.to_string(),
            Label::Method(ty, name) => format!("{ty}::{name}"),
            Label::Module(m) => self.paths[m].join("::"),
        }
    }
}

/// A small client for the guard's own tests: `App` and `AppState` at the
/// entry layer in `app/mod.rs`, entry steps in another `impl App` block in
/// `app/steps.rs`, a page in `app/page.rs` and a service in
/// `app/service.rs`. The page's `impl App` block names three entry steps,
/// once each way, and defers a fourth in a closure over `AppState`; the
/// service calls a page function.
const FIXTURE: &[(&str, &str)] = &[
    (
        "app/mod.rs",
        "pub mod page;\npub mod service;\npub mod steps;\n\npub struct App;\npub struct AppState;\n",
    ),
    (
        "app/page.rs",
        "use super::{App, AppState};\n\
         \n\
         pub fn refresh() {}\n\
         \n\
         impl App {\n\
         \x20   fn redraw(&mut self) {\n\
         \x20       Self::start_match(self);\n\
         \x20       App::stop(self);\n\
         \x20       self.resume();\n\
         \x20       self.redraw_rest();\n\
         \x20   }\n\
         \n\
         \x20   fn redraw_rest(&mut self) {}\n\
         }\n\
         \n\
         pub fn defer(state: &mut AppState, later: &mut Vec<Box<dyn FnOnce(&mut AppState)>>) {\n\
         \x20   later.push(Box::new(|state: &mut AppState| App::finish(state)));\n\
         }\n",
    ),
    (
        "app/service.rs",
        "pub fn poll() {\n    crate::app::page::refresh();\n}\n",
    ),
    (
        "app/steps.rs",
        "use super::{App, AppState};\n\
         \n\
         impl App {\n\
         \x20   pub fn start_match(&mut self) {}\n\
         \x20   pub fn stop(&mut self) {}\n\
         \x20   pub fn resume(&mut self) {}\n\
         \x20   pub fn finish(state: &mut AppState) {}\n\
         }\n",
    ),
    ("lib.rs", "pub mod app;\n"),
];

/// [`FIXTURE`]'s layers.
const FIXTURE_LAYERS: &[(&str, Layer)] = &[
    ("app/mod.rs", Layer::Entry),
    ("app/page.rs", Layer::Pages),
    ("app/service.rs", Layer::Services),
    ("app/steps.rs", Layer::Entry),
    ("lib.rs", Layer::Entry),
];

/// What the scan finds in `sources` (path from `src/`, source text) placed
/// by [`FIXTURE_LAYERS`]: the names of higher layers by file and layer, and
/// the failure [`layer_pin_failure`] reports for them against `pins`.
fn fixture_scan(
    sources: &[(&'static str, String)],
    pins: &[(&str, Layer, usize)],
) -> (BTreeMap<(String, Layer), Vec<String>>, Option<String>) {
    let production: Vec<String> = sources
        .iter()
        .map(|(_, source)| strip_test_items(source, &blank_comments_and_literals(source)))
        .collect();
    let files: Vec<(&str, &str, &str)> = sources
        .iter()
        .zip(&production)
        .map(|((rel, source), code)| (*rel, code.as_str(), source.as_str()))
        .collect();
    let texts: Vec<(&str, &str)> = files.iter().map(|&(rel, code, _)| (rel, code)).collect();
    let closures = closure_scan(&texts);
    let placement = Placement::new(FIXTURE_LAYERS, &[], EXEMPT_NAMES);
    let tree = Tree::new(&files, &placement);
    let found = tree.names(&tree.upward_refs(), &closures.found);
    let failure = layer_pin_failure(&found, pins);
    let names = found
        .into_iter()
        .map(|((file, layer), (_, names))| {
            let names = names.into_iter().map(|(name, _)| name).collect();
            ((file.to_string(), layer), names)
        })
        .collect();
    (names, failure)
}

/// [`FIXTURE`] as (path from `src/`, source text).
fn fixture_sources() -> Vec<(&'static str, String)> {
    FIXTURE
        .iter()
        .map(|&(rel, source)| (rel, source.to_string()))
        .collect()
}

/// [`FIXTURE`]'s pins.
const FIXTURE_PINS: &[(&str, Layer, usize)] = &[
    ("app/page.rs", Layer::Entry, 5),
    ("app/service.rs", Layer::Pages, 1),
];

/// A new name of a higher layer fails with what to do and the line to
/// paste: the fixture's pins pass, and without the service's pin, its call
/// of a page function fails.
#[test]
fn layer_scan_fails_on_a_new_upward_call() {
    assert_eq!(fixture_scan(&fixture_sources(), FIXTURE_PINS).1, None);
    let (_, failure) = fixture_scan(&fixture_sources(), &FIXTURE_PINS[..1]);
    let failure = failure.expect("a new name of a higher layer fails");
    assert!(
        failure.contains("\"app/service.rs\", Layer::Pages: 0 -> 1 [refresh:2]")
            && failure.contains("Return the request as data, or take the value from your caller")
            && failure.contains("\n    (\"app/service.rs\", Layer::Pages, 1),"),
        "{failure}"
    );
}

/// A pin above its count, and one of a file with no such names, fail with
/// the lines to paste.
#[test]
fn layer_scan_fails_on_a_stale_pin() {
    let pins = [
        ("app/gone.rs", Layer::Entry, 2),
        ("app/page.rs", Layer::Entry, 6),
        ("app/service.rs", Layer::Pages, 1),
    ];
    let (_, failure) = fixture_scan(&fixture_sources(), &pins);
    let failure = failure.expect("a pin above its count fails");
    assert!(
        failure.contains("lower or delete the pin")
            && failure.contains("\ndelete (\"app/gone.rs\", Layer::Entry, 2),")
            && failure.contains("\n    (\"app/page.rs\", Layer::Entry, 5),"),
        "{failure}"
    );
}

/// `Self::f(..)`, `App::f(..)` and `self.f(..)` in the page's `impl App`
/// block name the entry steps in the file that defines them, while its call
/// of its own function names nothing.
#[test]
fn layer_scan_resolves_app_methods_to_their_file() {
    let (names, _) = fixture_scan(&fixture_sources(), FIXTURE_PINS);
    assert_eq!(
        names[&("app/page.rs".to_string(), Layer::Entry)],
        [
            "App",
            "AppState",
            "App::start_match",
            "App::stop",
            "App::resume"
        ]
    );
}

/// The page's call of an entry step inside a closure over `AppState` is
/// exempt, and the same call outside one counts.
#[test]
fn layer_scan_exempts_closures_over_app_state() {
    let deferred = "later.push(Box::new(|state: &mut AppState| App::finish(state)));";
    let direct: Vec<(&str, String)> = fixture_sources()
        .into_iter()
        .map(|(rel, source)| (rel, source.replace(deferred, "App::finish(state);")))
        .collect();
    let (kept, _) = fixture_scan(&fixture_sources(), FIXTURE_PINS);
    let (direct, _) = fixture_scan(&direct, FIXTURE_PINS);
    let page = ("app/page.rs".to_string(), Layer::Entry);
    assert!(
        !kept[&page].contains(&"App::finish".to_string()),
        "{kept:?}"
    );
    assert!(
        direct[&page].contains(&"App::finish".to_string()),
        "{direct:?}"
    );
}

fn assert_manifest_excludes_deps(manifest_rel: &str, forbidden: &[&str]) {
    let manifest_path = super::src_root().join(manifest_rel);
    let manifest = std::fs::read_to_string(&manifest_path)
        .unwrap_or_else(|err| panic!("read {}: {err}", manifest_path.display()));
    let mut section = String::new();
    let mut in_dep_table = false;
    for (idx, raw) in manifest.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            let parts: Vec<&str> = section.split('.').map(str::trim).collect();
            let dep_table = |s: &str| {
                matches!(
                    s,
                    "dependencies" | "dev-dependencies" | "build-dependencies"
                )
            };
            in_dep_table = parts.iter().any(|part| dep_table(part));
            // Check dotted dependency subtable name: e.g. `[dependencies.vera20k-core]`
            if let Some(pos) = parts.iter().position(|part| dep_table(part))
                && let Some(&subkey) = parts.get(pos + 1)
            {
                let subkey = subkey.trim_matches('"').trim_matches('\'');
                assert!(
                    !forbidden.contains(&subkey),
                    "{}:{} declares forbidden dependency `{subkey}` in [{section}]",
                    manifest_path.display(),
                    idx + 1,
                );
            }
            continue;
        }
        if !in_dep_table {
            continue;
        }
        if let Some((lhs, rhs)) = line.split_once('=') {
            let key = lhs.trim().trim_matches('"').trim_matches('\'');
            if key == "package" {
                let pkg = rhs.trim().trim_matches('"').trim_matches('\'');
                assert!(
                    !forbidden.contains(&pkg),
                    "{}:{} renames forbidden dependency `{pkg}` in [{section}]",
                    manifest_path.display(),
                    idx + 1,
                );
            } else {
                assert!(
                    !forbidden.contains(&key),
                    "{}:{} declares forbidden dependency `{key}` in [{section}]",
                    manifest_path.display(),
                    idx + 1,
                );
                // Check inline table rename: `foo = { package = "vera20k-core", ... }`
                if let Some(rest) = rhs.split("package").nth(1)
                    && let Some((_, val)) = rest.split_once('=')
                {
                    let pkg = val
                        .split([',', '}'])
                        .next()
                        .unwrap_or("")
                        .trim()
                        .trim_matches('"')
                        .trim_matches('\'');
                    assert!(
                        !forbidden.contains(&pkg),
                        "{}:{} renames forbidden dependency `{pkg}` in [{section}]",
                        manifest_path.display(),
                        idx + 1,
                    );
                }
            }
        }
    }
}

/// `vera20k-app-tactical-capture` stays independent of `vera20k-app-services`,
/// `vera20k-app-online`, and the full `vera20k-core` facade (its layer ranks
/// above `Navigation` and `Services`, so the upward layer check alone would not
/// block a future dependency on them).
#[test]
fn tactical_capture_manifest_excludes_services_online_and_core() {
    assert_manifest_excludes_deps(
        "app/tactical_capture_layer/Cargo.toml",
        &["vera20k-app-services", "vera20k-app-online", "vera20k-core"],
    );
}

/// `vera20k-app-shell-capture` stays independent of the full `vera20k-core`
/// facade and sibling `vera20k-app-tactical-capture` crate.
#[test]
fn shell_capture_manifest_excludes_core_and_tactical_capture() {
    assert_manifest_excludes_deps(
        "app/shell_capture_layer/Cargo.toml",
        &["vera20k-core", "vera20k-app-tactical-capture"],
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DependencyKind {
    Production,
    Development,
    Build,
}

/// One dependency entry declared by a manifest's dependency tables. `target`
/// is the `[target.<cfg>]` table context (`None` for unconditional tables), so
/// the same dependency key in different target tables stays separate.
/// `package` is an explicit Cargo rename; `workspace` marks a
/// `workspace = true` inheritance resolved from `[workspace.dependencies]`,
/// and `workspace_path` is the inherited path when the workspace declaration
/// provides one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProductionDependency {
    kind: DependencyKind,
    target: Option<String>,
    key: String,
    package: Option<String>,
    path: Option<String>,
    workspace: bool,
    workspace_path: Option<String>,
}

impl ProductionDependency {
    fn new(kind: DependencyKind, target: Option<String>, key: &str) -> Self {
        Self {
            kind,
            target,
            key: key.to_string(),
            package: None,
            path: None,
            workspace: false,
            workspace_path: None,
        }
    }
}

fn strip_toml_comment(raw: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, ch) in raw.char_indices() {
        if let Some(q) = quote {
            if q == '"' && !escaped && ch == '\\' {
                escaped = true;
                continue;
            }
            if !escaped && ch == q {
                quote = None;
            }
            escaped = false;
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '#' {
            return &raw[..i];
        }
    }
    raw
}

fn toml_value_is_balanced(text: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut depth = 0i32;
    for ch in text.chars() {
        if let Some(q) = quote {
            if q == '"' && !escaped && ch == '\\' {
                escaped = true;
                continue;
            }
            if !escaped && ch == q {
                quote = None;
            }
            escaped = false;
        } else {
            match ch {
                '"' | '\'' => quote = Some(ch),
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                _ => {}
            }
        }
    }
    depth <= 0 && quote.is_none()
}

/// Manifest lines with comments removed and multi-line inline tables/arrays
/// joined, so dependency entries are parsed as complete statements.
fn logical_manifest_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut pending = String::new();
    for raw in text.lines() {
        let line = strip_toml_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if !pending.is_empty() {
            pending.push(' ');
        }
        pending.push_str(line);
        if toml_value_is_balanced(&pending) {
            lines.push(std::mem::take(&mut pending));
        }
    }
    if !pending.is_empty() {
        lines.push(pending);
    }
    lines
}

fn unquote_toml_key(segment: &str) -> String {
    let text = segment.trim();
    if text.len() >= 2
        && ((text.starts_with('"') && text.ends_with('"'))
            || (text.starts_with('\'') && text.ends_with('\'')))
    {
        text[1..text.len() - 1].to_string()
    } else {
        text.to_string()
    }
}

fn toml_string_value(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.len() >= 2
        && ((text.starts_with('"') && text.ends_with('"'))
            || (text.starts_with('\'') && text.ends_with('\'')))
    {
        Some(text[1..text.len() - 1].to_string())
    } else {
        None
    }
}

/// Split a dotted key/section path on dots outside quoted segments.
fn split_dotted_key(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if let Some(q) = quote {
            if q == '"' && !escaped && ch == '\\' {
                escaped = true;
                continue;
            }
            if !escaped && ch == q {
                quote = None;
            }
            escaped = false;
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '.' {
            parts.push(unquote_toml_key(&text[start..i]));
            start = i + 1;
        }
    }
    parts.push(unquote_toml_key(&text[start..]));
    parts.retain(|part| !part.is_empty());
    parts
}

fn split_top_level<'a>(text: &'a str, separator: char) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut depth = 0i32;
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if let Some(q) = quote {
            if q == '"' && !escaped && ch == '\\' {
                escaped = true;
                continue;
            }
            if !escaped && ch == q {
                quote = None;
            }
            escaped = false;
        } else {
            match ch {
                '"' | '\'' => quote = Some(ch),
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                c if c == separator && depth == 0 => {
                    parts.push(&text[start..i]);
                    start = i + c.len_utf8();
                }
                _ => {}
            }
        }
    }
    parts.push(&text[start..]);
    parts
}

fn split_toml_assignment(text: &str) -> Option<(&str, &str)> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut depth = 0i32;
    for (i, ch) in text.char_indices() {
        if let Some(q) = quote {
            if q == '"' && !escaped && ch == '\\' {
                escaped = true;
                continue;
            }
            if !escaped && ch == q {
                quote = None;
            }
            escaped = false;
        } else {
            match ch {
                '"' | '\'' => quote = Some(ch),
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                '=' if depth == 0 => return Some((&text[..i], &text[i + 1..])),
                _ => {}
            }
        }
    }
    None
}

/// Table header parts; array tables (`[[bin]]`) yield an empty path so their
/// entries are ignored by dependency parsing.
fn parse_toml_table_header(line: &str) -> Option<Vec<String>> {
    let text = line.trim();
    if text.starts_with("[[") && text.ends_with("]]") {
        return Some(Vec::new());
    }
    if text.starts_with('[') && text.ends_with(']') {
        return Some(split_dotted_key(&text[1..text.len() - 1]));
    }
    None
}

fn parse_toml_assignment(line: &str) -> Option<(Vec<String>, String)> {
    let (lhs, rhs) = split_toml_assignment(line)?;
    Some((split_dotted_key(lhs), rhs.trim().to_string()))
}

fn parse_inline_table_entries(raw: &str) -> Vec<(Vec<String>, String)> {
    let text = raw.trim();
    let Some(inner) = text
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
    else {
        return Vec::new();
    };
    split_top_level(inner, ',')
        .into_iter()
        .filter_map(|field| {
            let (lhs, rhs) = split_toml_assignment(field)?;
            let key_path = split_dotted_key(lhs);
            (!key_path.is_empty()).then(|| (key_path, rhs.trim().to_string()))
        })
        .collect()
}

fn parse_inline_table_fields(raw: &str) -> Vec<(String, String)> {
    parse_inline_table_entries(raw)
        .into_iter()
        .map(|(key_path, value)| (key_path.join("."), value))
        .collect()
}

/// Flatten an inline table value into leaf assignments, combining each
/// nested field with the assignment's full TOML path. An empty inline table
/// stays a leaf so an empty dependency entry is still seen by the guard.
fn flatten_inline_table_assignment(full_path: &[String], rhs: &str) -> Vec<(Vec<String>, String)> {
    let entries = parse_inline_table_entries(rhs);
    if entries.is_empty() {
        return vec![(full_path.to_vec(), rhs.trim().to_string())];
    }
    let mut flat = Vec::new();
    for (key_path, value) in entries {
        let mut child = full_path.to_vec();
        child.extend(key_path);
        if parse_inline_table_entries(&value).is_empty() {
            flat.push((child, value));
        } else {
            flat.extend(flatten_inline_table_assignment(&child, &value));
        }
    }
    flat
}

fn apply_dependency_field(dep: &mut ProductionDependency, field: &str, raw: &str) {
    match field {
        "path" => dep.path = toml_string_value(raw),
        "package" => dep.package = toml_string_value(raw),
        "workspace" => dep.workspace = raw.trim() == "true",
        _ => {}
    }
}

fn apply_dependency_fields(dep: &mut ProductionDependency, fields: &[String], rhs: &str) {
    if fields.is_empty() {
        for (field, value) in parse_inline_table_fields(rhs) {
            apply_dependency_field(dep, &field, &value);
        }
    } else {
        let field = fields.join(".");
        apply_dependency_field(dep, &field, rhs);
    }
}

fn dependency_table_kind(name: &str) -> Option<DependencyKind> {
    match name {
        "dependencies" => Some(DependencyKind::Production),
        "dev-dependencies" => Some(DependencyKind::Development),
        "build-dependencies" => Some(DependencyKind::Build),
        _ => None,
    }
}

/// The kind, target context and dependency key of a `[dependencies.<name>]`
/// or `[target.<cfg>.dependencies.<name>]` table (and the dev/build variants).
fn dependency_table_key(parts: &[String]) -> Option<(DependencyKind, Option<String>, String)> {
    match parts {
        [deps, name] => dependency_table_kind(deps).map(|kind| (kind, None, name.clone())),
        [target, cfg, deps, name] if target == "target" => {
            dependency_table_kind(deps).map(|kind| (kind, Some(cfg.clone()), name.clone()))
        }
        _ => None,
    }
}

fn dependency_entry_mut<'a>(
    deps: &'a mut BTreeMap<(DependencyKind, Option<String>, String), ProductionDependency>,
    kind: DependencyKind,
    target: Option<String>,
    key: &str,
) -> &'a mut ProductionDependency {
    deps.entry((kind, target.clone(), key.to_string()))
        .or_insert_with(|| ProductionDependency::new(kind, target, key))
}

/// A whole dependency table written as a top-level inline map, e.g.
/// `dependencies = { foo = { path = "../foo" }, serde = "1" }`.
fn apply_inline_dependency_map(
    deps: &mut BTreeMap<(DependencyKind, Option<String>, String), ProductionDependency>,
    kind: DependencyKind,
    target: Option<String>,
    rhs: &str,
) {
    for (key, spec) in parse_inline_table_fields(rhs) {
        let dep = dependency_entry_mut(deps, kind, target.clone(), &key);
        apply_dependency_fields(dep, &[], &spec);
    }
}

/// Handle one manifest assignment against its full TOML path (the current
/// table header plus the dotted key). This accepts table headers, root dotted
/// keys, nested dotted subtables (for example `[workspace]` plus
/// `dependencies.foo = ...`, or `[target.<cfg>]` plus `dev-dependencies.foo`)
/// and whole-table inline maps (`dependencies = { foo = ... }`).
fn apply_dependency_assignment(
    deps: &mut BTreeMap<(DependencyKind, Option<String>, String), ProductionDependency>,
    full_path: &[String],
    rhs: &str,
) {
    if full_path.is_empty() {
        return;
    }
    if full_path[0] == "target" {
        if full_path.len() < 3 {
            return;
        }
        let Some(kind) = dependency_table_kind(&full_path[2]) else {
            return;
        };
        let target = full_path[1].clone();
        match full_path.len() {
            3 => apply_inline_dependency_map(deps, kind, Some(target), rhs),
            4 => {
                let dep = dependency_entry_mut(deps, kind, Some(target), &full_path[3]);
                apply_dependency_fields(dep, &[], rhs);
            }
            _ => {
                let dep = dependency_entry_mut(deps, kind, Some(target), &full_path[3]);
                apply_dependency_fields(dep, &full_path[4..], rhs);
            }
        }
        return;
    }
    let Some(kind) = dependency_table_kind(&full_path[0]) else {
        return;
    };
    match full_path.len() {
        1 => apply_inline_dependency_map(deps, kind, None, rhs),
        2 => {
            let dep = dependency_entry_mut(deps, kind, None, &full_path[1]);
            apply_dependency_fields(dep, &[], rhs);
        }
        _ => {
            let dep = dependency_entry_mut(deps, kind, None, &full_path[1]);
            apply_dependency_fields(dep, &full_path[2..], rhs);
        }
    }
}

/// Dependencies from all dependency tables, including dev and build tables and
/// their target/cfg variants, in table-header, nested dotted-subtable, root
/// dotted and whole-table inline-map forms.
fn parse_dependencies(manifest: &str) -> Vec<ProductionDependency> {
    let mut deps: BTreeMap<(DependencyKind, Option<String>, String), ProductionDependency> =
        BTreeMap::new();
    let mut section: Vec<String> = Vec::new();
    let mut in_array_table = false;
    for statement in logical_manifest_lines(manifest) {
        if let Some(parts) = parse_toml_table_header(&statement) {
            in_array_table = statement.trim_start().starts_with("[[");
            section = parts;
            if !in_array_table && let Some((kind, target, key)) = dependency_table_key(&section) {
                deps.entry((kind, target.clone(), key.clone()))
                    .or_insert_with(|| ProductionDependency::new(kind, target, &key));
            }
            continue;
        }
        if in_array_table {
            continue;
        }
        let Some((key_path, rhs)) = parse_toml_assignment(&statement) else {
            continue;
        };
        let mut full_path = section.clone();
        full_path.extend(key_path);
        for (path, value) in flatten_inline_table_assignment(&full_path, &rhs) {
            apply_dependency_assignment(&mut deps, &path, &value);
        }
    }
    deps.into_values().collect()
}

/// Production dependencies from `[dependencies]`, `[dependencies.<name>]`,
/// `[target.<cfg>.dependencies]`, `[target.<cfg>.dependencies.<name>]` and
/// their top-level dotted equivalents. Dev and build dependency tables
/// (including target/cfg variants) are excluded, as are `[workspace.dependencies]`
/// tables in the root manifest.
fn parse_production_dependencies(manifest: &str) -> Vec<ProductionDependency> {
    parse_dependencies(manifest)
        .into_iter()
        .filter(|dep| dep.kind == DependencyKind::Production)
        .collect()
}

fn parse_non_production_dependencies(manifest: &str) -> Vec<ProductionDependency> {
    parse_dependencies(manifest)
        .into_iter()
        .filter(|dep| dep.kind != DependencyKind::Production)
        .collect()
}

fn workspace_dependency_entry_mut<'a>(
    entries: &'a mut BTreeMap<String, ProductionDependency>,
    key: &str,
) -> &'a mut ProductionDependency {
    entries
        .entry(key.to_string())
        .or_insert_with(|| ProductionDependency::new(DependencyKind::Production, None, key))
}

fn apply_workspace_dependency_assignment(
    entries: &mut BTreeMap<String, ProductionDependency>,
    full_path: &[String],
    rhs: &str,
) {
    if full_path.len() < 2 || full_path[0] != "workspace" || full_path[1] != "dependencies" {
        return;
    }
    match full_path.len() {
        2 => {
            for (key, spec) in parse_inline_table_fields(rhs) {
                let dep = workspace_dependency_entry_mut(entries, &key);
                apply_dependency_fields(dep, &[], &spec);
            }
        }
        3 => {
            let dep = workspace_dependency_entry_mut(entries, &full_path[2]);
            apply_dependency_fields(dep, &[], rhs);
        }
        _ => {
            let dep = workspace_dependency_entry_mut(entries, &full_path[2]);
            apply_dependency_fields(dep, &full_path[3..], rhs);
        }
    }
}

/// Workspace-level dependencies from `[workspace.dependencies]`,
/// `[workspace.dependencies.<name>]`, `[workspace]` plus dotted
/// `dependencies.<name>`, root dotted `workspace.dependencies.<name>` and
/// whole-table inline maps, keyed by dependency name.
fn parse_workspace_dependencies(
    workspace_manifest: &str,
) -> BTreeMap<String, ProductionDependency> {
    let mut entries: BTreeMap<String, ProductionDependency> = BTreeMap::new();
    let mut section: Vec<String> = Vec::new();
    let mut in_array_table = false;
    for statement in logical_manifest_lines(workspace_manifest) {
        if let Some(parts) = parse_toml_table_header(&statement) {
            in_array_table = statement.trim_start().starts_with("[[");
            section = parts;
            if !in_array_table
                && section.len() == 3
                && section[0] == "workspace"
                && section[1] == "dependencies"
            {
                workspace_dependency_entry_mut(&mut entries, &section[2]);
            }
            continue;
        }
        if in_array_table {
            continue;
        }
        let Some((key_path, rhs)) = parse_toml_assignment(&statement) else {
            continue;
        };
        let mut full_path = section.clone();
        full_path.extend(key_path);
        for (path, value) in flatten_inline_table_assignment(&full_path, &rhs) {
            apply_workspace_dependency_assignment(&mut entries, &path, &value);
        }
    }
    entries
}

/// Workspace-level path dependencies from `[workspace.dependencies]`, keyed
/// by dependency name.
fn parse_workspace_dependency_paths(workspace_manifest: &str) -> BTreeMap<String, String> {
    parse_workspace_dependencies(workspace_manifest)
        .into_iter()
        .filter_map(|(key, dep)| dep.path.map(|path| (key, path)))
        .collect()
}

/// Resolve production path dependencies to manifest directories. Direct
/// `path` values are relative to `manifest_dir`; `workspace = true` paths come
/// from `[workspace.dependencies]` and are relative to `workspace_dir`.
fn resolve_production_path_dependencies(
    manifest: &str,
    workspace_paths: &BTreeMap<String, String>,
    manifest_dir: &std::path::Path,
    workspace_dir: &std::path::Path,
) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    for dep in parse_production_dependencies(manifest) {
        if let Some(path) = &dep.path {
            paths.push(manifest_dir.join(path));
        } else if dep.workspace {
            let inherited = workspace_paths.get(&dep.key).or_else(|| {
                dep.package
                    .as_deref()
                    .and_then(|package| workspace_paths.get(package))
            });
            if let Some(path) = inherited {
                paths.push(workspace_dir.join(path));
            }
        }
    }
    paths
}

fn production_dependency_names(deps: &[ProductionDependency]) -> Vec<String> {
    let mut names = Vec::new();
    for dep in deps {
        names.push(dep.key.clone());
        if let Some(package) = &dep.package {
            names.push(package.clone());
        }
    }
    names
}

fn internal_production_dependency_violations(
    deps: &[ProductionDependency],
    allowed: &[&str],
) -> Vec<String> {
    let mut violations = BTreeSet::new();
    for dep in deps {
        let mut internal_names = BTreeSet::new();
        if dep.key.starts_with("vera20k-") {
            internal_names.insert(dep.key.as_str());
        }
        if let Some(package) = dep
            .package
            .as_deref()
            .filter(|package| package.starts_with("vera20k-"))
        {
            internal_names.insert(package);
        }
        if internal_names.is_empty() {
            continue;
        }
        let has_path = dep.path.is_some() || dep.workspace_path.is_some();
        for name in internal_names {
            if !allowed.contains(&name) || !has_path {
                violations.insert(name.to_string());
            }
        }
    }
    violations.into_iter().collect()
}

/// Resolve the package name and inherited path of a `workspace = true`
/// dependency from the workspace manifest, so a renamed workspace dependency
/// is checked under its real crate name and only accepts a workspace path.
fn resolve_workspace_dependency_fields(
    deps: &mut [ProductionDependency],
    workspace_manifest: &str,
) {
    let workspace_deps = parse_workspace_dependencies(workspace_manifest);
    for dep in deps {
        if !dep.workspace {
            continue;
        }
        let inherited = workspace_deps.get(&dep.key).or_else(|| {
            dep.package
                .as_deref()
                .and_then(|package| workspace_deps.get(package))
        });
        let Some(inherited) = inherited else {
            continue;
        };
        let package = inherited.package.clone();
        let path = inherited.path.clone();
        if dep.package.is_none() {
            dep.package = package;
        }
        dep.workspace_path = path;
    }
}

fn manifest_dependencies(manifest_rel: &str, production: bool) -> Vec<ProductionDependency> {
    let manifest_path = super::src_root().join(manifest_rel);
    let manifest = std::fs::read_to_string(&manifest_path)
        .unwrap_or_else(|err| panic!("read {}: {err}", manifest_path.display()));
    let mut deps = if production {
        parse_production_dependencies(&manifest)
    } else {
        parse_non_production_dependencies(&manifest)
    };
    if deps.iter().any(|dep| dep.workspace) {
        let workspace_manifest = workspace_root_manifest(&manifest_path);
        let workspace_text = std::fs::read_to_string(&workspace_manifest)
            .unwrap_or_else(|err| panic!("read {}: {err}", workspace_manifest.display()));
        resolve_workspace_dependency_fields(&mut deps, &workspace_text);
    }
    deps
}

fn manifest_production_dependencies(manifest_rel: &str) -> Vec<ProductionDependency> {
    manifest_dependencies(manifest_rel, true)
}

fn manifest_dev_and_build_dependencies(manifest_rel: &str) -> Vec<ProductionDependency> {
    manifest_dependencies(manifest_rel, false)
}

/// Production dependencies declared by a manifest: `[dependencies]`,
/// `[dependencies.<name>]` and `[target.<cfg>.dependencies]`, never dev or
/// build dependencies.
fn manifest_production_deps(manifest_rel: &str) -> Vec<String> {
    production_dependency_names(&manifest_production_dependencies(manifest_rel))
}

fn assert_manifest_production_excludes_deps(manifest_rel: &str, forbidden: &[&str]) {
    let deps = manifest_production_deps(manifest_rel);
    for dep in &deps {
        assert!(
            !forbidden.contains(&dep.as_str()),
            "{manifest_rel}: production dependencies include forbidden `{dep}` ({deps:?})",
        );
    }
}

fn package_field_path_matches(full_path: &[String], field: &str) -> bool {
    matches!(full_path, [package, name] if package == "package" && name == field)
}

/// `package.workspace = "..."`, `[package] workspace = "..."` or an inline
/// `package = { workspace = "..." }`, when the manifest explicitly points at
/// its workspace root instead of inheriting the nearest ancestor workspace.
fn manifest_package_workspace(manifest: &str) -> Option<String> {
    let mut section: Vec<String> = Vec::new();
    let mut in_array_table = false;
    for statement in logical_manifest_lines(manifest) {
        if let Some(parts) = parse_toml_table_header(&statement) {
            in_array_table = statement.trim_start().starts_with("[[");
            section = parts;
            continue;
        }
        if in_array_table {
            continue;
        }
        let Some((key_path, rhs)) = parse_toml_assignment(&statement) else {
            continue;
        };
        let mut full_path = section.clone();
        full_path.extend(key_path);
        for (path, value) in flatten_inline_table_assignment(&full_path, &rhs) {
            if package_field_path_matches(&path, "workspace") {
                return toml_string_value(&value);
            }
        }
    }
    None
}

fn manifest_declares_workspace(manifest: &str) -> bool {
    let mut section: Vec<String> = Vec::new();
    let mut in_array_table = false;
    for statement in logical_manifest_lines(manifest) {
        if let Some(parts) = parse_toml_table_header(&statement) {
            in_array_table = statement.trim_start().starts_with("[[");
            if !in_array_table && parts.first().is_some_and(|part| part == "workspace") {
                return true;
            }
            section = parts;
            continue;
        }
        if in_array_table {
            continue;
        }
        if section.is_empty()
            && let Some((key_path, _)) = parse_toml_assignment(&statement)
            && key_path.first().is_some_and(|part| part == "workspace")
        {
            return true;
        }
    }
    false
}

/// Locate the Cargo workspace manifest owning `manifest_path`: an explicit
/// `package.workspace = "..."` / `[package] workspace = "..."` pointer first
/// (relative to the package directory), otherwise walking up to the nearest
/// ancestor declaring a workspace (table header or top-level dotted keys).
fn workspace_root_manifest(manifest_path: &std::path::Path) -> std::path::PathBuf {
    let Some(parent) = manifest_path.parent() else {
        panic!("{} has no parent directory", manifest_path.display());
    };
    let manifest = std::fs::read_to_string(manifest_path)
        .unwrap_or_else(|err| panic!("read {}: {err}", manifest_path.display()));
    if let Some(workspace) = manifest_package_workspace(&manifest) {
        let pointer = parent.join(&workspace);
        let candidate = if pointer.is_file() {
            pointer
        } else {
            pointer.join("Cargo.toml")
        };
        let candidate = candidate.canonicalize().unwrap_or_else(|err| {
            panic!(
                "{}: package.workspace `{workspace}` does not resolve: {err}",
                manifest_path.display()
            )
        });
        let text = std::fs::read_to_string(&candidate)
            .unwrap_or_else(|err| panic!("read {}: {err}", candidate.display()));
        assert!(
            manifest_declares_workspace(&text),
            "{}: package.workspace `{workspace}` points to {} which declares no workspace",
            manifest_path.display(),
            candidate.display()
        );
        return candidate;
    }
    for ancestor in parent.ancestors() {
        let candidate = ancestor.join("Cargo.toml");
        if !candidate.is_file() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&candidate) else {
            continue;
        };
        if manifest_declares_workspace(&text) {
            return candidate;
        }
    }
    panic!(
        "{} is not inside a Cargo workspace",
        manifest_path.display()
    );
}

/// Production path dependencies declared by a manifest, including paths
/// inherited through `workspace = true`. Only production tables count;
/// dev-dependencies, build-dependencies and their target/cfg variants do not.
fn manifest_production_path_deps(manifest_path: &std::path::Path) -> Vec<std::path::PathBuf> {
    let manifest = std::fs::read_to_string(manifest_path)
        .unwrap_or_else(|err| panic!("read {}: {err}", manifest_path.display()));
    let workspace_manifest = workspace_root_manifest(manifest_path);
    let workspace_text = std::fs::read_to_string(&workspace_manifest)
        .unwrap_or_else(|err| panic!("read {}: {err}", workspace_manifest.display()));
    let workspace_paths = parse_workspace_dependency_paths(&workspace_text);
    let manifest_dir = manifest_path
        .parent()
        .expect("a manifest has a parent directory");
    let workspace_dir = workspace_manifest
        .parent()
        .expect("a workspace manifest has a parent directory");
    resolve_production_path_dependencies(&manifest, &workspace_paths, manifest_dir, workspace_dir)
}

/// Package name of a manifest, from `package.name = "..."`, `[package]
/// name = "..."` or an inline `package = { name = "..." }` table.
pub(super) fn manifest_package_name_optional(manifest_path: &std::path::Path) -> Option<String> {
    let manifest = std::fs::read_to_string(manifest_path).ok()?;
    manifest_package_name_in(&manifest)
}

fn manifest_package_name_in(manifest: &str) -> Option<String> {
    let mut section: Vec<String> = Vec::new();
    let mut in_array_table = false;
    for statement in logical_manifest_lines(manifest) {
        if let Some(parts) = parse_toml_table_header(&statement) {
            in_array_table = statement.trim_start().starts_with("[[");
            section = parts;
            continue;
        }
        if in_array_table {
            continue;
        }
        let Some((key_path, rhs)) = parse_toml_assignment(&statement) else {
            continue;
        };
        let mut full_path = section.clone();
        full_path.extend(key_path);
        for (path, value) in flatten_inline_table_assignment(&full_path, &rhs) {
            if package_field_path_matches(&path, "name") {
                return Some(toml_string_value(&value).unwrap_or(value));
            }
        }
    }
    None
}

fn manifest_package_name(manifest_path: &std::path::Path) -> String {
    let manifest = std::fs::read_to_string(manifest_path)
        .unwrap_or_else(|err| panic!("read {}: {err}", manifest_path.display()));
    manifest_package_name_in(&manifest)
        .unwrap_or_else(|| panic!("{} has no package name", manifest_path.display()))
}

/// Every workspace crate reachable through production path dependencies,
/// as package name -> manifest path relative to `src/`. External registry
/// dependencies have no path and are outside this boundary.
fn production_path_closure(manifest_rel: &str) -> BTreeMap<String, String> {
    production_path_closure_in(super::src_root(), manifest_rel)
}

fn production_path_closure_in(
    root: &std::path::Path,
    manifest_rel: &str,
) -> BTreeMap<String, String> {
    let root = root.canonicalize().expect("the workspace root exists");
    let mut closure = BTreeMap::new();
    let mut visited = BTreeSet::new();
    let mut stack = vec![manifest_rel.to_string()];
    while let Some(rel) = stack.pop() {
        if !visited.insert(rel.clone()) {
            continue;
        }
        let manifest_path = root.join(&rel);
        let canonical = manifest_path
            .canonicalize()
            .unwrap_or_else(|err| panic!("resolve {}: {err}", manifest_path.display()));
        let package = manifest_package_name(&canonical);
        let display = canonical
            .strip_prefix(&root)
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| canonical.to_string_lossy().into_owned());
        closure.insert(package, display);
        for dep_path in manifest_production_path_deps(&canonical) {
            let dep_manifest = dep_path.join("Cargo.toml");
            let dep_canonical = dep_manifest
                .canonicalize()
                .unwrap_or_else(|err| panic!("resolve {}: {err}", dep_manifest.display()));
            let dep_rel = dep_canonical
                .strip_prefix(&root)
                .map(|path| path.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| dep_canonical.to_string_lossy().into_owned());
            stack.push(dep_rel);
        }
    }
    closure
}

/// Allowed production path-dependency closure of `vera20k-net`: the transport,
/// the command contract and its neutral Layer-0 owners, and relay protocol.
const NET_PRODUCTION_ALLOWED: &[&str] = &[
    "vera20k-net",
    "vera20k-sim-command",
    "vera20k-util",
    "vera20k-values",
    "vera20k-relay-protocol",
];

/// Every workspace crate outside `NET_PRODUCTION_ALLOWED` that the transport
/// must not reach in production: rules, map, skirmish launch, Wasm ABI and
/// extensions, every simulation layer above command, assets, and the client.
const NET_PRODUCTION_FORBIDDEN: &[&str] = &[
    "vera20k",
    "vera20k-core",
    "vera20k-arch-guards",
    "vera20k-assets",
    "vera20k-asset-tools",
    "vera20k-rules",
    "vera20k-map",
    "vera20k-skirmish-launch",
    "vera20k-wasm-ext-abi",
    "vera20k-wasm-ext",
    "vera20k-sim",
    "vera20k-sim-base",
    "vera20k-sim-storage",
    "vera20k-sim-order",
    "vera20k-sim-formations",
    "vera20k-sim-tracks",
    "vera20k-sim-execution",
    "vera20k-sim-pathfinding",
    "vera20k-sim-bridge",
    "vera20k-sim-radiation",
    "vera20k-sim-world",
    "vera20k-sim-movement-core",
    "vera20k-sim-combat-core",
    "vera20k-sim-production",
    "vera20k-sim-runtime",
    "vera20k-sim-snapshot",
    "vera20k-sim-scenario-tests",
    "vera20k-sim-commander",
    "vera20k-sim-ext",
    "vera20k-sim-teams",
    "vera20k-headless",
    "vera20k-play-cli",
    "vera20k-i18n",
    "vera20k-ui",
    "vera20k-audio",
    "vera20k-render-voxel",
    "vera20k-render",
    "vera20k-app-leaf",
    "vera20k-app-match",
    "vera20k-app-services",
    "vera20k-app-input",
    "vera20k-app-presentation",
    "vera20k-app-menus",
    "vera20k-app-frontend",
    "vera20k-app-online",
    "vera20k-app-tactical-capture",
    "vera20k-app-shell-capture",
    "vera20k-gui",
    "vera20k-relay",
    "vera20k-android",
    "vera20k-mappic",
];

/// `vera20k-sim-command` production closure: command records and queues plus
/// the neutral util/values layers it records commands with.
const SIM_COMMAND_PRODUCTION_ALLOWED: &[&str] =
    &["vera20k-sim-command", "vera20k-util", "vera20k-values"];

/// `vera20k-rules` production closure: the rules, asset and neutral
/// Layer-0 owners, with no simulation or presentation layer.
const RULES_PRODUCTION_ALLOWED: &[&str] = &[
    "vera20k-rules",
    "vera20k-assets",
    "vera20k-util",
    "vera20k-values",
];

/// `vera20k-map` production closure: map and rules plus the asset and neutral
/// Layer-0 owners, with no simulation or presentation layer.
const MAP_PRODUCTION_ALLOWED: &[&str] = &[
    "vera20k-map",
    "vera20k-rules",
    "vera20k-assets",
    "vera20k-util",
    "vera20k-values",
];

/// The Wasm ABI stays neutral: its production path closure may only contain
/// itself and `vera20k-values`, never the command crate or a Wasm runtime.
const WASM_EXT_ABI_PRODUCTION_ALLOWED: &[&str] = &["vera20k-wasm-ext-abi", "vera20k-values"];

fn closure_outside_allowed(closure: &BTreeMap<String, String>, allowed: &[&str]) -> Vec<String> {
    closure
        .keys()
        .filter(|name| !allowed.contains(&name.as_str()))
        .cloned()
        .collect()
}

fn net_production_dependency_violations<'a>(
    deps: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    deps.into_iter()
        .filter(|dep| dep.starts_with("vera20k-") && !NET_PRODUCTION_ALLOWED.contains(dep))
        .map(str::to_string)
        .collect()
}

fn net_production_closure_violations<'a>(crates: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut violations: Vec<String> = crates
        .into_iter()
        .filter(|name| {
            NET_PRODUCTION_FORBIDDEN.contains(name) || !NET_PRODUCTION_ALLOWED.contains(name)
        })
        .map(str::to_string)
        .collect();
    violations.sort();
    violations.dedup();
    violations
}

/// The transport's production build stays on the narrow command contract.
/// Its whole production path-dependency closure may only contain `net`,
/// `sim-command`, `util`, `values` and `relay-protocol`; the ECS world,
/// runtime, snapshot, asset, rules, map, skirmish-launch and ABI layers are all
/// out. Only `vera20k-net`'s dev-dependencies may drive a whole simulation.
#[test]
fn net_manifest_production_uses_only_sim_command() {
    assert_manifest_production_excludes_deps("net/Cargo.toml", NET_PRODUCTION_FORBIDDEN);
    let deps = manifest_production_deps("net/Cargo.toml");
    let direct_violations = net_production_dependency_violations(deps.iter().map(String::as_str));
    assert!(
        direct_violations.is_empty(),
        "net/Cargo.toml production dependencies include crates outside the allowed low set: \
         {direct_violations:?} ({deps:?})",
    );
    for expected in [
        "vera20k-util",
        "vera20k-sim-command",
        "vera20k-relay-protocol",
    ] {
        assert!(
            deps.iter().any(|dep| dep == expected),
            "net/Cargo.toml production dependencies must include `{expected}`: {deps:?}",
        );
    }

    let closure = production_path_closure("net/Cargo.toml");
    for expected in NET_PRODUCTION_ALLOWED {
        assert!(
            closure.contains_key(*expected),
            "net production path-dependency closure should contain `{expected}`: {closure:?}"
        );
    }
    let unexpected = closure_outside_allowed(&closure, NET_PRODUCTION_ALLOWED);
    assert!(
        unexpected.is_empty(),
        "net production path-dependency closure reaches crates outside the low command layer: \
         {unexpected:?}; full closure: {closure:?}"
    );
    let violations = net_production_closure_violations(closure.keys().map(String::as_str));
    assert!(
        violations.is_empty(),
        "net production path-dependency closure re-introduced forbidden upper layers: \
         {violations:?}; full closure: {closure:?}"
    );
}

/// `vera20k-sim-command` itself stays a leaf above `util` and `values`: it must
/// not pull the rules, map, skirmish-launch, Wasm ABI, base or simulation
/// layers back into the network transport.
#[test]
fn sim_command_manifest_production_closure_is_self_contained() {
    let closure = production_path_closure("sim/command_crate/Cargo.toml");
    for expected in SIM_COMMAND_PRODUCTION_ALLOWED {
        assert!(
            closure.contains_key(*expected),
            "sim-command production path-dependency closure should contain `{expected}`: \
             {closure:?}"
        );
    }
    let unexpected = closure_outside_allowed(&closure, SIM_COMMAND_PRODUCTION_ALLOWED);
    assert!(
        unexpected.is_empty(),
        "sim-command production path-dependency closure reaches upper layers: \
         {unexpected:?}; full closure: {closure:?}"
    );
}

/// `vera20k-rules` and `vera20k-map` use the neutral `vera20k-values`
/// vocabulary directly and never depend on the command crate or a simulation
/// layer above it. Their entire production path closures are whitelisted, and
/// direct production dependencies must declare every internal crate by path
/// (or an inherited workspace path), so registry, renamed or workspace-aliased
/// declarations outside the allowed layer also fail here.
#[test]
fn rules_and_map_manifests_exclude_sim_command_and_layers() {
    for (manifest, allowed) in [
        ("rules/Cargo.toml", RULES_PRODUCTION_ALLOWED),
        ("map/Cargo.toml", MAP_PRODUCTION_ALLOWED),
    ] {
        let dependencies = manifest_production_dependencies(manifest);
        let direct = internal_production_dependency_violations(&dependencies, allowed);
        assert!(
            direct.is_empty(),
            "{manifest} production dependencies include non-path or out-of-layer internal \
             crates: {direct:?}; dependencies: {dependencies:?}"
        );
        let closure = production_path_closure(manifest);
        for expected in allowed {
            assert!(
                closure.contains_key(*expected),
                "{manifest} production path-dependency closure should contain `{expected}`: \
                 {closure:?}"
            );
        }
        let unexpected = closure_outside_allowed(&closure, allowed);
        assert!(
            unexpected.is_empty(),
            "{manifest} production path-dependency closure reaches crates outside its low \
             layer: {unexpected:?}; full closure: {closure:?}"
        );
    }
}

#[test]
fn rules_and_map_direct_dependency_guard_rejects_non_path_internal_crates() {
    let manifest = r#"
[package]
name = "vera20k-rules"
[dependencies]
serde = "1"
vera20k-sim-command = "0.1"
renamed = { package = "vera20k-map", version = "0.1" }
values_alias = { package = "vera20k-values", path = "../values" }
vera20k-values = "0.1"
renamed_values = { package = "vera20k-values", version = "0.1" }
values_registry = { package = "vera20k-values", registry = "crates-io" }
[dev-dependencies]
dev_values = { package = "vera20k-values", version = "0.1" }
dev_internal = { package = "vera20k-sim-world", path = "../sim/ecs_world" }
[build-dependencies]
build_internal = { package = "vera20k-render", version = "0.1" }
"#;
    let dependencies = parse_production_dependencies(manifest);
    assert_eq!(
        internal_production_dependency_violations(&dependencies, RULES_PRODUCTION_ALLOWED),
        vec![
            "vera20k-map".to_string(),
            "vera20k-sim-command".to_string(),
            "vera20k-values".to_string(),
        ],
        "non-path and renamed internal production dependencies must be rejected, even when \
         the internal crate is in the allowed layer; dev/build dependencies stay outside the \
         production guard: {dependencies:?}"
    );

    let workspace = r#"
[workspace]
members = ["member"]
[workspace.dependencies]
internal_alias = { package = "vera20k-sim-command", version = "0.1" }
values_alias = { package = "vera20k-values", version = "0.1" }
values_path_alias = { package = "vera20k-values", path = "../values" }
"#;
    let member = r#"
[package]
name = "vera20k-rules"
[dependencies]
internal_alias = { workspace = true }
values_alias = { workspace = true }
values_path_alias = { workspace = true }
[dev-dependencies]
dev_alias = { workspace = true }
"#;
    let mut deps = parse_production_dependencies(member);
    resolve_workspace_dependency_fields(&mut deps, workspace);
    assert_eq!(
        internal_production_dependency_violations(&deps, RULES_PRODUCTION_ALLOWED),
        vec![
            "vera20k-sim-command".to_string(),
            "vera20k-values".to_string(),
        ],
        "workspace aliases must resolve package names and paths; only an inherited path \
         satisfies the internal dependency requirement: {deps:?}"
    );

    let deep_inline = r#"
package = { name = "vera20k-rules", version = "0.1.0" }
target = { 'cfg(unix)' = { dependencies = { vera20k-sim-command = "0.1" }, dev-dependencies = { dev_internal = { package = "vera20k-sim-world", path = "../sim/ecs_world" } } } }
"#;
    let deep_dependencies = parse_production_dependencies(deep_inline);
    assert_eq!(
        internal_production_dependency_violations(&deep_dependencies, RULES_PRODUCTION_ALLOWED),
        vec!["vera20k-sim-command".to_string()],
        "deep inline target production dependencies must be guarded: {deep_dependencies:?}"
    );
    let deep_workspace = r#"
workspace = { members = ["member"], dependencies = { internal_alias = { package = "vera20k-sim-command", version = "0.1" }, values_path_alias = { package = "vera20k-values", path = "../values" } } }
"#;
    let deep_member = r#"
package = { name = "vera20k-rules", version = "0.1.0" }
dependencies = { internal_alias = { workspace = true }, values_path_alias = { workspace = true } }
"#;
    let mut deep_deps = parse_production_dependencies(deep_member);
    resolve_workspace_dependency_fields(&mut deep_deps, deep_workspace);
    assert_eq!(
        internal_production_dependency_violations(&deep_deps, RULES_PRODUCTION_ALLOWED),
        vec!["vera20k-sim-command".to_string()],
        "deep inline workspace aliases must resolve before the guard (inherited values path passes): {deep_deps:?}"
    );
}

#[test]
fn rules_and_map_closure_guard_flags_any_internal_layer_dependency() {
    let mut closure = BTreeMap::new();
    for name in MAP_PRODUCTION_ALLOWED {
        closure.insert((*name).to_string(), String::new());
    }
    assert!(
        closure_outside_allowed(&closure, MAP_PRODUCTION_ALLOWED).is_empty(),
        "the allowed map closure must pass"
    );
    for crate_name in [
        "vera20k-sim-command",
        "vera20k-sim-storage",
        "vera20k-sim-execution",
        "vera20k-sim-pathfinding",
        "vera20k-render",
        "vera20k-ui",
        "vera20k-net",
    ] {
        closure.insert(crate_name.to_string(), String::new());
        assert_eq!(
            closure_outside_allowed(&closure, MAP_PRODUCTION_ALLOWED),
            vec![crate_name.to_string()],
            "the rules/map whitelist must flag `{crate_name}`"
        );
        closure.remove(crate_name);
    }
}

/// `vera20k-wasm-ext-abi` is the stable boundary Wasm modules compile against:
/// it keeps only the neutral `values` vocabulary and must not depend on the
/// command crate, the simulation, rules/map, or a Wasm runtime.
#[test]
fn wasm_ext_abi_production_closure_stays_neutral() {
    let closure = production_path_closure("../crates/wasm-ext/abi/Cargo.toml");
    for expected in WASM_EXT_ABI_PRODUCTION_ALLOWED {
        assert!(
            closure.contains_key(*expected),
            "wasm-ext ABI production path-dependency closure should contain `{expected}`: \
             {closure:?}"
        );
    }
    let unexpected = closure_outside_allowed(&closure, WASM_EXT_ABI_PRODUCTION_ALLOWED);
    assert!(
        unexpected.is_empty(),
        "wasm-ext ABI production path-dependency closure expanded beyond neutral values: \
         {unexpected:?}; full closure: {closure:?}"
    );
}

/// The ABI carries plain data only: besides the neutral values crate its
/// production dependencies are `serde` alone, so no Wasm runtime or compiler
/// crate can enter the extension ABI. Dev- and build-dependencies are outside
/// the production boundary (downstream extension modules and the host
/// production closure do not compile them); their current set is locked empty
/// and the forbidden-category test below guards any future policy change.
#[test]
fn wasm_ext_abi_production_dependencies_are_only_serde_and_values() {
    let deps: BTreeSet<String> = manifest_production_deps("../crates/wasm-ext/abi/Cargo.toml")
        .into_iter()
        .collect();
    let expected: BTreeSet<String> = ["serde", "vera20k-values"]
        .into_iter()
        .map(str::to_string)
        .collect();
    assert_eq!(
        deps, expected,
        "wasm-ext ABI production dependencies must be only serde and vera20k-values: {deps:?}"
    );
}

fn crate_family_matches(name: &str, family: &str) -> bool {
    name == family
        || name
            .strip_prefix(family)
            .is_some_and(|rest| rest.starts_with('-'))
}

fn wasm_ext_abi_forbidden_dev_build_dependency(name: &str) -> bool {
    [
        "wasmer",
        "wasmtime",
        "wasmi",
        "wasmparser",
        "wasm-encoder",
        "wasm-tools",
        "wasm3",
        "cranelift",
    ]
    .iter()
    .any(|family| crate_family_matches(name, family))
        || (name.starts_with("vera20k-")
            && !matches!(name, "vera20k-values" | "vera20k-wasm-ext-abi"))
}

fn forbidden_dependency_violations(
    deps: &[ProductionDependency],
    forbidden: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut violations = BTreeSet::new();
    for dep in deps {
        for name in [Some(dep.key.as_str()), dep.package.as_deref()]
            .into_iter()
            .flatten()
        {
            if forbidden(name) {
                violations.insert(name.to_string());
            }
        }
    }
    violations.into_iter().collect()
}

#[test]
fn wasm_ext_abi_has_no_dev_or_build_dependencies() {
    let deps = manifest_dev_and_build_dependencies("../crates/wasm-ext/abi/Cargo.toml");
    assert!(
        deps.is_empty(),
        "wasm-ext ABI currently allows no dev/build dependencies; add an explicit whitelist \
         before extending them: {deps:?}"
    );
}

#[test]
fn values_manifest_production_dependencies_are_only_serde() {
    let deps = manifest_production_dependencies("values/Cargo.toml");
    let keys: BTreeSet<&str> = deps.iter().map(|dep| dep.key.as_str()).collect();
    let expected: BTreeSet<&str> = ["serde"].into_iter().collect();
    assert_eq!(
        keys, expected,
        "vera20k-values production dependencies must stay at the neutral `serde` only: {deps:?}"
    );
    assert!(
        !deps.iter().any(|dep| dep.path.is_some()
            || dep
                .package
                .as_deref()
                .is_some_and(|package| package != "serde")),
        "vera20k-values production dependencies must not carry a local path or renamed package: {deps:?}"
    );
}

#[test]
fn wasm_ext_abi_dev_build_forbidden_guard_rejects_runtimes_aliases_and_upper_crates() {
    let manifest = r#"
package.name = "sample"
dependencies.serde = "1"
dev-dependencies.wasmer = "4"
dev-dependencies.wasmi = "0.1"
dev-dependencies.wasmtime_alias = { package = "wasmtime", version = "29" }
dev-dependencies.wasmparser_alias = { package = "wasmparser", version = "0.245" }
dev-dependencies.sim_alias = { package = "vera20k-sim-command", version = "0.1" }
dev-dependencies.values_alias = { package = "vera20k-values", version = "0.1" }
build-dependencies.cranelift-codegen = "0.1"
target.'cfg(unix)'.dev-dependencies.wasm_encoder_alias = { package = "wasm-encoder", version = "0.245" }
target.'cfg(windows)'.build-dependencies.vera20k-sim-world = "0.1"
"#;
    let deps = parse_non_production_dependencies(manifest);
    assert_eq!(
        forbidden_dependency_violations(&deps, wasm_ext_abi_forbidden_dev_build_dependency),
        vec![
            "cranelift-codegen".to_string(),
            "vera20k-sim-command".to_string(),
            "vera20k-sim-world".to_string(),
            "wasm-encoder".to_string(),
            "wasmer".to_string(),
            "wasmi".to_string(),
            "wasmparser".to_string(),
            "wasmtime".to_string(),
        ],
        "dev/build guard must catch runtimes, compilers, renamed packages and upper crates, \
         while allowing neutral values: {deps:?}"
    );
    let production = parse_production_dependencies(manifest);
    assert_eq!(production.len(), 1);
    assert_eq!(production[0].key, "serde");

    let workspace = r#"
workspace.members = ["member"]
workspace.dependencies.wasmer_alias.package = "wasmer"
workspace.dependencies.wasmer_alias.version = "4"
workspace.dependencies.sim_alias = { package = "vera20k-sim-storage", version = "0.1" }
"#;
    let member = r#"
package.name = "member"
dev-dependencies.wasmer_alias = { workspace = true }
build-dependencies.sim_alias = { workspace = true }
"#;
    let mut deps = parse_non_production_dependencies(member);
    resolve_workspace_dependency_fields(&mut deps, workspace);
    assert_eq!(
        forbidden_dependency_violations(&deps, wasm_ext_abi_forbidden_dev_build_dependency),
        vec!["vera20k-sim-storage".to_string(), "wasmer".to_string()],
        "workspace aliases must resolve to their real package before the guard: {deps:?}"
    );

    let inline_manifest = r#"
package.name = "sample"
dev-dependencies = { wasmer = "4", wasmi_alias = { package = "wasmi", version = "0.1" } }
build-dependencies = { wasmparser = "0.245" }
[target.'cfg(unix)']
dev-dependencies = { sim_alias = { package = "vera20k-sim-command", version = "0.1" } }
build-dependencies.cranelift_codegen = { package = "cranelift-codegen", version = "0.1" }
"#;
    let inline_deps = parse_non_production_dependencies(inline_manifest);
    assert_eq!(
        forbidden_dependency_violations(&inline_deps, wasm_ext_abi_forbidden_dev_build_dependency),
        vec![
            "cranelift-codegen".to_string(),
            "vera20k-sim-command".to_string(),
            "wasmer".to_string(),
            "wasmi".to_string(),
            "wasmparser".to_string(),
        ],
        "whole-table inline and nested dotted dev/build maps must still hit the guard: {inline_deps:?}"
    );
    let inline_workspace = r#"
[workspace]
members = ["member"]
dependencies = { wasmer_alias = { package = "wasmer", version = "4" } }
"#;
    let inline_member = r#"
package.name = "member"
dev-dependencies = { wasmer_alias = { workspace = true } }
"#;
    let mut member_deps = parse_non_production_dependencies(inline_member);
    resolve_workspace_dependency_fields(&mut member_deps, inline_workspace);
    assert_eq!(
        forbidden_dependency_violations(&member_deps, wasm_ext_abi_forbidden_dev_build_dependency),
        vec!["wasmer".to_string()],
        "whole-table inline workspace dependencies must resolve before the guard: {member_deps:?}"
    );

    let deep_inline_target = r#"
package = { name = "sample", version = "0.1.0" }
target = {
    'cfg(unix)' = {
        dev-dependencies = { wasmer = "4", sim_alias = { package = "vera20k-sim-command", version = "0.1" } },
        build-dependencies = { cranelift-codegen = "0.1" },
    },
    'cfg(windows)' = {
        build-dependencies = { wasmparser_alias = { package = "wasmparser", version = "0.245" } },
    },
}
"#;
    let deep_target_deps = parse_non_production_dependencies(deep_inline_target);
    assert_eq!(
        forbidden_dependency_violations(
            &deep_target_deps,
            wasm_ext_abi_forbidden_dev_build_dependency
        ),
        vec![
            "cranelift-codegen".to_string(),
            "vera20k-sim-command".to_string(),
            "wasmer".to_string(),
            "wasmparser".to_string(),
        ],
        "deep inline target dev/build maps must hit the ABI guard: {deep_target_deps:?}"
    );
    assert!(
        parse_production_dependencies(deep_inline_target).is_empty(),
        "deep inline dev/build-only target maps must leave production dependencies empty"
    );

    let deep_inline_workspace = r#"
workspace = {
    members = ["member"],
    resolver = "3",
    dependencies = {
        wasmer_alias = { package = "wasmer", version = "4" },
        values_alias = { package = "vera20k-values", version = "0.1" },
    },
}
"#;
    let deep_inline_member = r#"
package = { name = "member", version = "0.1.0" }
dev-dependencies = { wasmer_alias = { workspace = true }, values_alias = { workspace = true } }
"#;
    let mut deep_member_deps = parse_non_production_dependencies(deep_inline_member);
    resolve_workspace_dependency_fields(&mut deep_member_deps, deep_inline_workspace);
    assert_eq!(
        forbidden_dependency_violations(
            &deep_member_deps,
            wasm_ext_abi_forbidden_dev_build_dependency
        ),
        vec!["wasmer".to_string()],
        "deep inline workspace aliases must resolve and keep neutral values allowed: {deep_member_deps:?}"
    );
}

/// The renderer's production build reads shared simulation state from
/// `vera20k-sim-world`, not through the snapshot/runtime facade that carries
/// save migration, replay and the headless loader. `vera20k-sim` and
/// `vera20k-headless` remain legal as dev-dependencies for render tests.
#[test]
fn render_manifest_production_excludes_simulation_facades() {
    assert_manifest_production_excludes_deps(
        "render/Cargo.toml",
        &[
            "vera20k-sim",
            "vera20k-sim-snapshot",
            "vera20k-sim-runtime",
            "vera20k-headless",
            "vera20k-headless-scenario",
        ],
    );
    let production = manifest_production_deps("render/Cargo.toml");
    assert!(
        production.iter().any(|dep| dep == "vera20k-sim-world"),
        "render/Cargo.toml production dependencies should use the shared \
         `vera20k-sim-world` state crate: {production:?}",
    );
}

#[test]
fn manifest_parser_reads_production_tables_and_skips_dev_build() {
    let manifest = r#"
[package]
name = "sample"
[dependencies]
direct = { path = "../direct", features = ["x"] }
serde.workspace = true
renamed = { package = "vera20k-rules", path = "../rules" }
[dependencies.table_dep]
path = "../table"
workspace = false
[target.'cfg(all(target_arch = "wasm32", target_os = "unknown"))'.dependencies]
cfg_direct = { path = "../cfg_direct" }
[target.'cfg(unix)'.dependencies.cfg_table]
workspace = true
[dev-dependencies]
dev_direct = { path = "../dev" }
[build-dependencies]
build_direct = { path = "../build" }
[target.'cfg(windows)'.dev-dependencies]
cfg_dev = { path = "../cfg_dev" }
[target.'cfg(windows)'.build-dependencies]
cfg_build = { path = "../cfg_build" }
"#;
    let deps = parse_production_dependencies(manifest);
    let keys: BTreeSet<&str> = deps.iter().map(|dep| dep.key.as_str()).collect();
    let expected: BTreeSet<&str> = [
        "direct",
        "serde",
        "renamed",
        "table_dep",
        "cfg_direct",
        "cfg_table",
    ]
    .into_iter()
    .collect();
    assert_eq!(keys, expected, "deps: {deps:?}");
    let renamed = deps.iter().find(|dep| dep.key == "renamed").unwrap();
    assert_eq!(renamed.package.as_deref(), Some("vera20k-rules"));
    assert_eq!(renamed.path.as_deref(), Some("../rules"));
    let table = deps.iter().find(|dep| dep.key == "table_dep").unwrap();
    assert_eq!(table.path.as_deref(), Some("../table"));
    assert!(!table.workspace);
    assert!(
        deps.iter()
            .find(|dep| dep.key == "serde")
            .unwrap()
            .workspace
    );
}

#[test]
fn manifest_parser_reads_top_level_dotted_dependencies_and_workspace() {
    // Cargo accepts these root-table dotted forms as TOML equivalents of the
    // corresponding [package], [dependencies] and [workspace] tables (checked
    // with `cargo metadata --no-deps` on a temporary manifest).
    let manifest = r#"
package.name = "sample"
package.version = "0.1.0"
dependencies.direct = { path = "../direct" }
dependencies.renamed.package = "vera20k-rules"
dependencies.renamed.path = "../rules"
dev-dependencies.dev_direct = { path = "../dev" }
build-dependencies.build_direct = "0.1"
target.'cfg(unix)'.dependencies.cfg_direct = { workspace = true }
target.'cfg(windows)'.dev-dependencies.cfg_dev = { path = "../cfg_dev" }
"#;
    let production = parse_production_dependencies(manifest);
    let keys: BTreeSet<&str> = production.iter().map(|dep| dep.key.as_str()).collect();
    let expected: BTreeSet<&str> = ["direct", "renamed", "cfg_direct"].into_iter().collect();
    assert_eq!(keys, expected, "deps: {production:?}");
    let renamed = production
        .iter()
        .find(|dep| dep.key == "renamed")
        .expect("dotted renamed dependency");
    assert_eq!(renamed.package.as_deref(), Some("vera20k-rules"));
    assert_eq!(renamed.path.as_deref(), Some("../rules"));
    let cfg_direct = production
        .iter()
        .find(|dep| dep.key == "cfg_direct")
        .expect("dotted cfg dependency");
    assert_eq!(cfg_direct.target.as_deref(), Some("cfg(unix)"));
    assert!(cfg_direct.workspace);

    let nonproduction = parse_non_production_dependencies(manifest);
    let nonproduction_keys: BTreeSet<&str> =
        nonproduction.iter().map(|dep| dep.key.as_str()).collect();
    let expected_nonproduction: BTreeSet<&str> = ["dev_direct", "build_direct", "cfg_dev"]
        .into_iter()
        .collect();
    assert_eq!(
        nonproduction_keys, expected_nonproduction,
        "deps: {nonproduction:?}"
    );
    assert_eq!(
        nonproduction
            .iter()
            .find(|dep| dep.key == "dev_direct")
            .unwrap()
            .kind,
        DependencyKind::Development
    );
    assert_eq!(
        nonproduction
            .iter()
            .find(|dep| dep.key == "build_direct")
            .unwrap()
            .kind,
        DependencyKind::Build
    );
    assert_eq!(
        nonproduction
            .iter()
            .find(|dep| dep.key == "cfg_dev")
            .unwrap()
            .target
            .as_deref(),
        Some("cfg(windows)")
    );

    let workspace = r#"
workspace.members = ["member"]
workspace.resolver = "3"
workspace.dependencies.values_alias = { package = "vera20k-values", path = "src/values" }
workspace.dependencies.table_alias.package = "vera20k-rules"
workspace.dependencies.table_alias.path = "src/rules"
"#;
    assert!(
        manifest_declares_workspace(workspace),
        "top-level dotted workspace keys declare a workspace"
    );
    assert!(!manifest_declares_workspace("package.name = \"sample\"\n"));
    let paths = parse_workspace_dependency_paths(workspace);
    assert_eq!(
        paths.get("values_alias").map(String::as_str),
        Some("src/values")
    );
    assert_eq!(
        paths.get("table_alias").map(String::as_str),
        Some("src/rules")
    );
    assert_eq!(paths.len(), 2);
    let workspace_deps = parse_workspace_dependencies(workspace);
    assert_eq!(
        workspace_deps["table_alias"].package.as_deref(),
        Some("vera20k-rules")
    );
}

#[test]
fn manifest_parser_reads_nested_dotted_and_inline_dependency_maps() {
    // Cargo accepts these equivalent TOML forms (`cargo metadata --no-deps`
    // on temporary manifests): dotted subtables under `[workspace]` and
    // `[target.<cfg>]`, whole-table inline dependency maps, and whole-table
    // inline workspace dependency maps.
    let manifest = r#"
package.name = "sample"
dependencies = { serde = "1", direct = { path = "../direct" } }
dev-dependencies = { dev_direct = { path = "../dev" } }
build-dependencies = { build_direct = { path = "../build" } }
[target.'cfg(unix)']
dependencies = { cfg_direct = { path = "../cfg_direct" } }
dev-dependencies = { cfg_dev = { path = "../cfg_dev" } }
build-dependencies.cfg_build = { path = "../cfg_build" }
target_ignored = "not a dependency"
[target.'cfg(windows)']
dependencies.cfg_windows = { path = "../cfg_windows" }
"#;
    let production = parse_production_dependencies(manifest);
    let keys: BTreeSet<&str> = production.iter().map(|dep| dep.key.as_str()).collect();
    let expected: BTreeSet<&str> = ["serde", "direct", "cfg_direct", "cfg_windows"]
        .into_iter()
        .collect();
    assert_eq!(keys, expected, "deps: {production:?}");
    assert_eq!(
        production
            .iter()
            .find(|dep| dep.key == "direct")
            .and_then(|dep| dep.path.as_deref()),
        Some("../direct")
    );
    assert_eq!(
        production
            .iter()
            .find(|dep| dep.key == "cfg_direct")
            .and_then(|dep| dep.target.as_deref()),
        Some("cfg(unix)")
    );
    assert_eq!(
        production
            .iter()
            .find(|dep| dep.key == "cfg_windows")
            .and_then(|dep| dep.target.as_deref()),
        Some("cfg(windows)")
    );
    let nonproduction = parse_non_production_dependencies(manifest);
    let nonproduction_keys: BTreeSet<&str> =
        nonproduction.iter().map(|dep| dep.key.as_str()).collect();
    let expected_nonproduction: BTreeSet<&str> =
        ["dev_direct", "build_direct", "cfg_dev", "cfg_build"]
            .into_iter()
            .collect();
    assert_eq!(
        nonproduction_keys, expected_nonproduction,
        "deps: {nonproduction:?}"
    );
    let cfg_build = nonproduction
        .iter()
        .find(|dep| dep.key == "cfg_build")
        .expect("target dotted build dependency");
    assert_eq!(cfg_build.kind, DependencyKind::Build);
    assert_eq!(cfg_build.target.as_deref(), Some("cfg(unix)"));
    assert_eq!(cfg_build.path.as_deref(), Some("../cfg_build"));

    // Deeper inline parent tables (`target = { 'cfg(...)' = { ... } }`),
    // verified with `cargo metadata --no-deps` on a temporary manifest.
    let deep_inline_manifest = r#"
package = { name = "sample", version = "0.1.0", edition = "2024" }
target = {
    'cfg(unix)' = {
        dependencies = { cfg_direct = { path = "../cfg_direct" } },
        dev-dependencies = { cfg_dev = { path = "../cfg_dev" } },
        build-dependencies = { cfg_build = { path = "../cfg_build" } },
    },
    'cfg(windows)' = {
        dependencies = { cfg_windows = { package = "vera20k-sim-command", version = "0.1" } },
        dev-dependencies = { cfg_windows_dev = { path = "../cfg_windows_dev" } },
    },
}
"#;
    let deep_production = parse_production_dependencies(deep_inline_manifest);
    let deep_production_map: BTreeMap<(Option<&str>, &str), (&str, &str)> = deep_production
        .iter()
        .map(|dep| {
            (
                (dep.target.as_deref(), dep.key.as_str()),
                (
                    dep.package.as_deref().unwrap_or(""),
                    dep.path.as_deref().unwrap_or(""),
                ),
            )
        })
        .collect();
    assert_eq!(
        deep_production_map,
        BTreeMap::from([
            ((Some("cfg(unix)"), "cfg_direct"), ("", "../cfg_direct")),
            (
                (Some("cfg(windows)"), "cfg_windows"),
                ("vera20k-sim-command", "")
            ),
        ]),
        "deep inline target production dependencies: {deep_production:?}"
    );
    let deep_nonproduction = parse_non_production_dependencies(deep_inline_manifest);
    let deep_nonproduction_keys: BTreeSet<(&str, &str)> = deep_nonproduction
        .iter()
        .map(|dep| (dep.target.as_deref().unwrap_or(""), dep.key.as_str()))
        .collect();
    assert_eq!(
        deep_nonproduction_keys,
        BTreeSet::from([
            ("cfg(unix)", "cfg_dev"),
            ("cfg(unix)", "cfg_build"),
            ("cfg(windows)", "cfg_windows_dev"),
        ]),
        "deep inline target dev/build dependencies: {deep_nonproduction:?}"
    );
    let mixed = parse_dependencies(
        "target = { 'cfg(unix)' = { dependencies = { shared = { path = \"../unix\" } }, dev-dependencies = { shared = { path = \"../dev\" } } } }",
    );
    assert_eq!(mixed.len(), 2, "{mixed:?}");
    assert!(
        mixed
            .iter()
            .all(|dep| dep.target.as_deref() == Some("cfg(unix)"))
    );
    assert!(
        mixed
            .iter()
            .any(|dep| dep.kind == DependencyKind::Production && dep.key == "shared")
    );
    assert!(
        mixed
            .iter()
            .any(|dep| dep.kind == DependencyKind::Development && dep.key == "shared")
    );

    let dotted_workspace = r#"
[workspace]
members = ["member"]
dependencies.values_alias = { package = "vera20k-values", path = "src/values" }
"#;
    let inline_workspace = r#"
workspace.members = ["member"]
workspace.dependencies = { values_alias = { package = "vera20k-values", path = "src/values" } }
"#;
    let workspace_table_inline = r#"
[workspace]
members = ["member"]
dependencies = { values_alias = { package = "vera20k-values", path = "src/values" } }
"#;
    let deep_inline_workspace = r#"
workspace = { members = ["member"], resolver = "3", dependencies = { values_alias = { package = "vera20k-values", path = "src/values" } } }
"#;
    for (name, workspace) in [
        ("nested dotted", dotted_workspace),
        ("root dotted inline", inline_workspace),
        ("table inline", workspace_table_inline),
        ("deep inline workspace", deep_inline_workspace),
    ] {
        assert!(
            manifest_declares_workspace(workspace),
            "{name}: workspace declaration must be recognized"
        );
        let deps = parse_workspace_dependencies(workspace);
        let values = deps
            .get("values_alias")
            .unwrap_or_else(|| panic!("{name}: missing values_alias: {deps:?}"));
        assert_eq!(
            values.package.as_deref(),
            Some("vera20k-values"),
            "{name}: {values:?}"
        );
        assert_eq!(
            values.path.as_deref(),
            Some("src/values"),
            "{name}: {values:?}"
        );
    }
}

#[test]
fn manifest_parser_keeps_same_named_dependencies_in_separate_target_tables() {
    let manifest = r#"
[package]
name = "sample"
[dependencies]
shared = { path = "../base" }
[target.'cfg(unix)'.dependencies]
shared = { path = "../unix" }
[target.'cfg(windows)'.dependencies.shared]
path = "../windows"
[target.'cfg(wasm32)'.dependencies]
other = { path = "../other" }
"#;
    let deps = parse_production_dependencies(manifest);
    let shared: Vec<&ProductionDependency> =
        deps.iter().filter(|dep| dep.key == "shared").collect();
    assert_eq!(
        shared.len(),
        3,
        "all target entries stay distinct: {deps:?}"
    );
    let by_target: BTreeMap<Option<&str>, Option<&str>> = shared
        .iter()
        .map(|dep| (dep.target.as_deref(), dep.path.as_deref()))
        .collect();
    assert_eq!(
        by_target,
        BTreeMap::from([
            (None, Some("../base")),
            (Some("cfg(unix)"), Some("../unix")),
            (Some("cfg(windows)"), Some("../windows")),
        ])
    );

    let manifest_dir = std::path::Path::new("repo/src/sample");
    let paths = resolve_production_path_dependencies(
        manifest,
        &BTreeMap::new(),
        manifest_dir,
        std::path::Path::new("repo"),
    );
    for expected in ["../base", "../unix", "../windows", "../other"] {
        assert!(
            paths.contains(&manifest_dir.join(expected)),
            "missing path `{expected}`: {paths:?}"
        );
    }
    assert_eq!(paths.len(), 4, "{paths:?}");
}

#[test]
fn manifest_parser_resolves_workspace_inherited_production_paths() {
    let workspace = r#"
[workspace]
members = ["src/net"]
[workspace.package]
license = "test"
[workspace.dependencies]
vera20k-util = { path = "src/util" }
vera20k-rules = { version = "1" }
[workspace.dependencies.vera20k-map]
path = "src/map"
[workspace.dependencies.vera20k-world]
path = "src/sim/ecs_world"
"#;
    let workspace_paths = parse_workspace_dependency_paths(workspace);
    assert_eq!(
        workspace_paths.get("vera20k-util").map(String::as_str),
        Some("src/util")
    );
    assert_eq!(
        workspace_paths.get("vera20k-map").map(String::as_str),
        Some("src/map")
    );
    assert!(!workspace_paths.contains_key("vera20k-rules"));

    let member = r#"
[package]
name = "vera20k-net"
[dependencies]
vera20k-util = { workspace = true }
vera20k-rules = { workspace = true }
[target.'cfg(all(target_arch = "wasm32", target_os = "unknown"))'.dependencies]
vera20k-map = { workspace = true, features = ["x"] }
[dev-dependencies]
vera20k-world = { workspace = true }
"#;
    let manifest_dir = std::path::Path::new("repo/src/net");
    let workspace_dir = std::path::Path::new("repo");
    let paths =
        resolve_production_path_dependencies(member, &workspace_paths, manifest_dir, workspace_dir);
    assert!(paths.contains(&workspace_dir.join("src/util")), "{paths:?}");
    assert!(paths.contains(&workspace_dir.join("src/map")), "{paths:?}");
    assert!(
        !paths.iter().any(|path| path.ends_with("src/rules")),
        "registry-only workspace deps have no path: {paths:?}"
    );
    assert!(
        !paths.iter().any(|path| path.ends_with("ecs_world")),
        "dev-dependencies are excluded even when inherited: {paths:?}"
    );
    assert_eq!(paths.len(), 2, "{paths:?}");
}

#[test]
fn production_path_closure_resolves_synthetic_workspace_inheritance_and_relative_paths() {
    struct TempWorkspace(std::path::PathBuf);
    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let root = std::env::temp_dir().join(format!(
        "vera20k-arch-guards-workspace-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = TempWorkspace(root.clone());
    let root_path = workspace.0.clone();
    let write = |rel: &str, text: &str| {
        let path = root_path.join(rel);
        std::fs::create_dir_all(path.parent().expect("manifest parent")).unwrap();
        std::fs::write(path, text).unwrap();
    };

    write(
        "Cargo.toml",
        r#"
[workspace]
members = ["src/net", "src/util", "src/rules", "src/values"]
[workspace.dependencies]
vera20k-util = { path = "src/util" }
rules_alias = { package = "vera20k-rules", path = "src/rules" }
"#,
    );
    write(
        "src/net/Cargo.toml",
        r#"
[package]
name = "vera20k-net"
[dependencies]
vera20k-util = { workspace = true }
rules_alias = { workspace = true }
values_local = { package = "vera20k-values", path = "../values" }
"#,
    );
    for (rel, name) in [
        ("src/util/Cargo.toml", "vera20k-util"),
        ("src/rules/Cargo.toml", "vera20k-rules"),
        ("src/values/Cargo.toml", "vera20k-values"),
    ] {
        write(
            rel,
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n"),
        );
    }

    let closure = production_path_closure_in(&workspace.0, "src/net/Cargo.toml");
    assert_eq!(
        closure.get("vera20k-net").map(String::as_str),
        Some("src/net/Cargo.toml")
    );
    assert_eq!(
        closure.get("vera20k-util").map(String::as_str),
        Some("src/util/Cargo.toml")
    );
    assert_eq!(
        closure.get("vera20k-rules").map(String::as_str),
        Some("src/rules/Cargo.toml")
    );
    assert_eq!(
        closure.get("vera20k-values").map(String::as_str),
        Some("src/values/Cargo.toml")
    );
    assert_eq!(closure.len(), 4, "{closure:?}");
}

#[test]
fn production_path_closure_follows_explicit_package_workspace_pointer() {
    struct TempWorkspace(std::path::PathBuf);
    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    assert_eq!(
        manifest_package_workspace("package.workspace = \"../workspace\"\n"),
        Some("../workspace".to_string()),
        "top-level dotted package.workspace must be recognized"
    );
    assert_eq!(
        manifest_package_workspace("[package]\nworkspace = \"../workspace\"\n"),
        Some("../workspace".to_string()),
        "[package] workspace must remain equivalent to the dotted form"
    );
    assert_eq!(
        manifest_package_workspace("[package.metadata]\nworkspace = \"../workspace\"\n"),
        None,
        "workspace under package.metadata is not a package pointer"
    );
    assert_eq!(
        manifest_package_workspace("[dependencies]\npackage.workspace = \"../workspace\"\n"),
        None,
        "a dependency table key named package.workspace is not a package pointer"
    );

    let root = std::env::temp_dir().join(format!(
        "vera20k-arch-guards-explicit-workspace-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = TempWorkspace(root.clone());
    let root_path = workspace.0.clone();
    let write = |rel: &str, text: &str| {
        let path = root_path.join(rel);
        std::fs::create_dir_all(path.parent().expect("manifest parent")).unwrap();
        std::fs::write(path, text).unwrap();
    };

    write(
        "workspace/Cargo.toml",
        r#"
[workspace]
members = ["src/values"]
[workspace.dependencies]
values_alias = { package = "vera20k-values", path = "src/values" }
"#,
    );
    write(
        "workspace/src/values/Cargo.toml",
        "[package]\nname = \"vera20k-values\"\nversion = \"0.1.0\"\n",
    );
    write(
        "member/Cargo.toml",
        r#"
[package]
name = "vera20k-rules"
workspace = "../workspace"
[dependencies]
values_alias = { workspace = true }
"#,
    );
    write(
        "dotted-member/Cargo.toml",
        r#"
package.name = "vera20k-rules-dotted"
package.workspace = "../workspace"
[dependencies]
values_alias = { workspace = true }
"#,
    );

    let member_manifest = root_path.join("member/Cargo.toml");
    let root_canonical = root_path
        .canonicalize()
        .expect("temporary workspace canonicalizes");
    let expected_workspace = root_path
        .join("workspace/Cargo.toml")
        .canonicalize()
        .expect("workspace manifest canonicalizes");
    assert_eq!(
        workspace_root_manifest(&member_manifest),
        expected_workspace
    );
    let expected_path = root_canonical.join("workspace/src/values");
    assert_eq!(
        manifest_production_path_deps(&member_manifest),
        vec![expected_path.clone()],
        "workspace-relative paths resolve from the explicit workspace root"
    );

    let closure = production_path_closure_in(&root, "member/Cargo.toml");
    assert_eq!(
        closure.get("vera20k-rules").map(String::as_str),
        Some("member/Cargo.toml")
    );
    assert_eq!(
        closure.get("vera20k-values").map(String::as_str),
        Some("workspace/src/values/Cargo.toml")
    );
    assert_eq!(closure.len(), 2, "{closure:?}");

    let dotted_manifest = root_path.join("dotted-member/Cargo.toml");
    assert_eq!(
        workspace_root_manifest(&dotted_manifest),
        expected_workspace,
        "top-level package.workspace resolves relative to the package directory"
    );
    assert_eq!(
        manifest_production_path_deps(&dotted_manifest),
        vec![expected_path],
        "workspace-relative paths resolve from the dotted workspace pointer"
    );
    let dotted_closure = production_path_closure_in(&root, "dotted-member/Cargo.toml");
    assert_eq!(
        dotted_closure
            .get("vera20k-rules-dotted")
            .map(String::as_str),
        Some("dotted-member/Cargo.toml")
    );
    assert_eq!(
        dotted_closure.get("vera20k-values").map(String::as_str),
        Some("workspace/src/values/Cargo.toml")
    );
    assert_eq!(dotted_closure.len(), 2, "{dotted_closure:?}");
}

#[test]
fn production_path_closure_reads_dotted_workspace_forms() {
    struct TempWorkspace(std::path::PathBuf);
    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let root = std::env::temp_dir().join(format!(
        "vera20k-arch-guards-dotted-workspace-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = TempWorkspace(root.clone());
    let root_path = workspace.0.clone();
    let write = |rel: &str, text: &str| {
        let path = root_path.join(rel);
        std::fs::create_dir_all(path.parent().expect("manifest parent")).unwrap();
        std::fs::write(path, text).unwrap();
    };

    write(
        "dotted-workspace/Cargo.toml",
        r#"
workspace.members = ["src/values"]
workspace.resolver = "3"
workspace.dependencies.values_alias.package = "vera20k-values"
workspace.dependencies.values_alias.path = "src/values"
"#,
    );
    write(
        "dotted-workspace/src/values/Cargo.toml",
        "package.name = \"vera20k-values\"\npackage.version = \"0.1.0\"\n",
    );
    write(
        "dotted-member/Cargo.toml",
        r#"
package.name = "vera20k-rules-dotted-workspace"
package.workspace = "../dotted-workspace"
dependencies.values_alias = { workspace = true }
"#,
    );

    let member_manifest = root_path.join("dotted-member/Cargo.toml");
    let root_canonical = root_path
        .canonicalize()
        .expect("temporary workspace canonicalizes");
    let expected_workspace = root_path
        .join("dotted-workspace/Cargo.toml")
        .canonicalize()
        .expect("dotted workspace manifest canonicalizes");
    assert_eq!(
        workspace_root_manifest(&member_manifest),
        expected_workspace
    );
    assert_eq!(
        manifest_production_path_deps(&member_manifest),
        vec![root_canonical.join("dotted-workspace/src/values")],
        "dotted workspace dependencies resolve relative to the dotted workspace root"
    );
    let closure = production_path_closure_in(&root, "dotted-member/Cargo.toml");
    assert_eq!(
        closure
            .get("vera20k-rules-dotted-workspace")
            .map(String::as_str),
        Some("dotted-member/Cargo.toml")
    );
    assert_eq!(
        closure.get("vera20k-values").map(String::as_str),
        Some("dotted-workspace/src/values/Cargo.toml")
    );
    assert_eq!(closure.len(), 2, "{closure:?}");
}

#[test]
fn production_path_closure_reads_nested_dotted_and_inline_workspace_forms() {
    struct TempWorkspace(std::path::PathBuf);
    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let root = std::env::temp_dir().join(format!(
        "vera20k-arch-guards-inline-workspace-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = TempWorkspace(root.clone());
    let root_path = workspace.0.clone();
    let write = |rel: &str, text: &str| {
        let path = root_path.join(rel);
        std::fs::create_dir_all(path.parent().expect("manifest parent")).unwrap();
        std::fs::write(path, text).unwrap();
    };

    write(
        "nested-workspace/Cargo.toml",
        r#"
[workspace]
members = ["src/values"]
dependencies.values_alias = { package = "vera20k-values", path = "src/values" }
"#,
    );
    write(
        "nested-workspace/src/values/Cargo.toml",
        "[package]\nname = \"vera20k-values\"\nversion = \"0.1.0\"\n",
    );
    write(
        "inline-member/Cargo.toml",
        r#"
package.name = "vera20k-rules-inline"
package.workspace = "../nested-workspace"
dependencies = { values_alias = { workspace = true } }
"#,
    );

    let member_manifest = root_path.join("inline-member/Cargo.toml");
    let root_canonical = root_path
        .canonicalize()
        .expect("temporary workspace canonicalizes");
    let expected_workspace = root_path
        .join("nested-workspace/Cargo.toml")
        .canonicalize()
        .expect("nested dotted workspace manifest canonicalizes");
    assert_eq!(
        workspace_root_manifest(&member_manifest),
        expected_workspace
    );
    assert_eq!(
        manifest_production_path_deps(&member_manifest),
        vec![root_canonical.join("nested-workspace/src/values")],
        "nested dotted workspace dependencies and inline member dependencies must inherit paths"
    );
    let closure = production_path_closure_in(&root, "inline-member/Cargo.toml");
    assert_eq!(
        closure.get("vera20k-values").map(String::as_str),
        Some("nested-workspace/src/values/Cargo.toml")
    );
    assert_eq!(closure.len(), 2, "{closure:?}");

    write(
        "deep-inline-workspace/Cargo.toml",
        r#"
workspace = { members = ["src/values"], resolver = "3", dependencies = { values_alias = { package = "vera20k-values", path = "src/values" } } }
"#,
    );
    write(
        "deep-inline-workspace/src/values/Cargo.toml",
        "package = { name = \"vera20k-values\", version = \"0.1.0\" }\n",
    );
    write(
        "deep-inline-member/Cargo.toml",
        r#"
package = { name = "vera20k-rules-deep-inline", version = "0.1.0", workspace = "../deep-inline-workspace" }
dependencies = { values_alias = { workspace = true } }
"#,
    );
    let deep_member_manifest = root_path.join("deep-inline-member/Cargo.toml");
    let expected_deep_workspace = root_path
        .join("deep-inline-workspace/Cargo.toml")
        .canonicalize()
        .expect("deep inline workspace manifest canonicalizes");
    assert_eq!(
        workspace_root_manifest(&deep_member_manifest),
        expected_deep_workspace,
        "inline package.workspace must select the inline workspace root"
    );
    assert_eq!(
        manifest_production_path_deps(&deep_member_manifest),
        vec![root_canonical.join("deep-inline-workspace/src/values")],
        "deep inline workspace dependencies and member dependencies must inherit paths"
    );
    let deep_closure = production_path_closure_in(&root, "deep-inline-member/Cargo.toml");
    assert_eq!(
        deep_closure.get("vera20k-values").map(String::as_str),
        Some("deep-inline-workspace/src/values/Cargo.toml")
    );
    assert_eq!(deep_closure.len(), 2, "{deep_closure:?}");
}

#[test]
fn explicit_package_workspace_pointer_overrides_nearer_ancestor_workspace() {
    struct TempWorkspace(std::path::PathBuf);
    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let root = std::env::temp_dir().join(format!(
        "vera20k-arch-guards-pointer-precedence-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = TempWorkspace(root.clone());
    let root_path = workspace.0.clone();
    let write = |rel: &str, text: &str| {
        let path = root_path.join(rel);
        std::fs::create_dir_all(path.parent().expect("manifest parent")).unwrap();
        std::fs::write(path, text).unwrap();
    };

    write(
        "ancestor/Cargo.toml",
        r#"
[workspace]
members = ["member"]
[workspace.dependencies]
values_alias = { package = "vera20k-values", path = "wrong" }
"#,
    );
    write(
        "other/Cargo.toml",
        r#"
[workspace]
members = ["src/values"]
[workspace.dependencies]
values_alias = { package = "vera20k-values", path = "src/values" }
"#,
    );
    write(
        "other/src/values/Cargo.toml",
        "[package]\nname = \"vera20k-values\"\nversion = \"0.1.0\"\n",
    );
    write(
        "ancestor/member/Cargo.toml",
        r#"
package.name = "vera20k-rules-pointer-wins"
package.workspace = "../../other"
dependencies.values_alias = { workspace = true }
"#,
    );

    let member_manifest = root_path.join("ancestor/member/Cargo.toml");
    let root_canonical = root_path
        .canonicalize()
        .expect("temporary workspace canonicalizes");
    let expected_workspace = root_path
        .join("other/Cargo.toml")
        .canonicalize()
        .expect("explicitly pointed workspace canonicalizes");
    assert_eq!(
        workspace_root_manifest(&member_manifest),
        expected_workspace,
        "explicit package.workspace must win over a nearer ancestor workspace"
    );
    assert_eq!(
        manifest_production_path_deps(&member_manifest),
        vec![root_canonical.join("other/src/values")],
        "inherited paths must come from the pointed workspace, not the ancestor workspace"
    );
    let closure = production_path_closure_in(&root, "ancestor/member/Cargo.toml");
    assert_eq!(
        closure
            .get("vera20k-rules-pointer-wins")
            .map(String::as_str),
        Some("ancestor/member/Cargo.toml")
    );
    assert_eq!(
        closure.get("vera20k-values").map(String::as_str),
        Some("other/src/values/Cargo.toml")
    );
    assert_eq!(closure.len(), 2, "{closure:?}");
}

#[test]
fn net_manifest_guard_flags_upper_layers_and_accepts_low_closure() {
    let allowed = [
        "vera20k-net",
        "vera20k-sim-command",
        "vera20k-util",
        "vera20k-values",
        "vera20k-relay-protocol",
    ];
    assert!(
        net_production_closure_violations(allowed).is_empty(),
        "allowed low closure must pass"
    );
    let violations = net_production_closure_violations([
        "vera20k-net",
        "vera20k-sim-command",
        "vera20k-values",
        "vera20k-rules",
        "vera20k-map",
        "vera20k-sim-world",
        "vera20k-wasm-ext-abi",
        "vera20k-sim-pathfinding",
    ]);
    assert_eq!(
        violations,
        vec![
            "vera20k-map",
            "vera20k-rules",
            "vera20k-sim-pathfinding",
            "vera20k-sim-world",
            "vera20k-wasm-ext-abi",
        ]
    );
    let direct = net_production_dependency_violations([
        "vera20k-util",
        "vera20k-sim-command",
        "vera20k-values",
        "vera20k-rules",
        "vera20k-wasm-ext-abi",
        "serde",
        "anyhow",
    ]);
    assert_eq!(direct, vec!["vera20k-rules", "vera20k-wasm-ext-abi"]);
}
