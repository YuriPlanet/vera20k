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
//!    the containers, the rebuild steps and the appliers of returned steps,
//!    and the captures and tools that drive the whole client;
//! 2. navigation: the shell navigator;
//! 3. pages: the shell and result pages, the updater, the shell and in-game
//!    menu draws and the loading screen;
//! 4. menus: the in-game menus;
//! 5. presentation: presentation, the HUD, UI modules, flow screens and
//!    debug overlays;
//! 6. input: in-game input;
//! 7. messages: HUD messages, chat and taunts;
//! 8. services: the LAN service, the WOL connection and the CnCNet spawn;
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
use std::path::Path;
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
    /// The LAN service, the WOL connection and the CnCNet spawn transports.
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
    ("app/chrono_screen.rs", Layer::Presentation),
    ("app/cncnet.rs", Layer::Entry),
    ("app/commander_feedback.rs", Layer::Presentation),
    ("app/cooperative_round.rs", Layer::Pages),
    ("app/debug_tools.rs", Layer::Input),
    ("app/diagnostics/debug_overlays.rs", Layer::Presentation),
    ("app/diagnostics/performance_overlay", Layer::Presentation),
    ("app/diagnostics/replay_video/", Layer::Entry),
    ("app/diagnostics/shell_capture", Layer::Entry),
    ("app/diagnostics/tactical_capture/", Layer::Entry),
    ("app/external_launch.rs", Layer::Leaf),
    ("app/frame.rs", Layer::Entry),
    ("app/frontend/", Layer::Pages),
    ("app/frontend/cncnet_spawn.rs", Layer::Services),
    ("app/frontend/credits_roll.rs", Layer::Leaf),
    ("app/frontend/fullscreen_movie.rs", Layer::Leaf),
    ("app/frontend/launch.rs", Layer::Entry),
    ("app/frontend/movies_page.rs", Layer::Leaf),
    ("app/frontend/quit_cascade.rs", Layer::Navigation),
    ("app/frontend/shell_art.rs", Layer::Leaf),
    ("app/frontend/shell_layout.rs", Layer::Leaf),
    ("app/frontend/shell_pass.rs", Layer::Leaf),
    ("app/frontend/shell_transition.rs", Layer::Navigation),
    ("app/frontend/skirmish_session", Layer::Leaf),
    ("app/frontend/startup_options.rs", Layer::Leaf),
    ("app/frontend/startup_splash.rs", Layer::Leaf),
    ("app/frontend/state.rs", Layer::Entry),
    ("app/graphics_lost.rs", Layer::Entry),
    ("app/graphics_recovery.rs", Layer::Entry),
    ("app/handler.rs", Layer::Entry),
    ("app/headless.rs", Layer::Entry),
    ("app/hidden_run.rs", Layer::Entry),
    ("app/in_game.rs", Layer::Entry),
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
    ("app/input/dispatch/sidebar.rs", Layer::Presentation),
    ("app/input/hotkeys", Layer::Leaf),
    ("app/input/in_game_options.rs", Layer::Menus),
    ("app/input/keyboard.rs", Layer::Menus),
    ("app/input/layout_edit.rs", Layer::Presentation),
    ("app/input/mac_pointer.rs", Layer::Leaf),
    ("app/input/messages.rs", Layer::Messages),
    ("app/input/multiplayer_setup.rs", Layer::Pages),
    ("app/input/pause_menu.rs", Layer::Menus),
    ("app/input/precedence.rs", Layer::Entry),
    ("app/input/restate.rs", Layer::Menus),
    ("app/input/sound.rs", Layer::Menus),
    ("app/input/superweapon_cameo.rs", Layer::Presentation),
    ("app/input/surrender.rs", Layer::Menus),
    ("app/input/taunt.rs", Layer::Messages),
    ("app/input/tooltips.rs", Layer::Presentation),
    ("app/lan_service", Layer::Services),
    ("app/loading/", Layer::Entry),
    ("app/loading/campaign_presentation.rs", Layer::Pages),
    ("app/loading/composition.rs", Layer::Pages),
    ("app/loading/progress_row.rs", Layer::Pages),
    ("app/loading/pump/render.rs", Layer::Pages),
    ("app/loading/pump/screen.rs", Layer::Entry),
    ("app/map_picture/session.rs", Layer::Entry),
    ("app/match_audio.rs", Layer::Match),
    ("app/match_bootstrap.rs", Layer::Match),
    ("app/match_diagnostics.rs", Layer::Match),
    ("app/match_runtime/", Layer::Match),
    ("app/match_runtime/frame_effects.rs", Layer::Entry),
    ("app/match_runtime/frame_pacer.rs", Layer::Leaf),
    ("app/match_runtime/network_failure.rs", Layer::Menus),
    ("app/match_runtime/redraw_gate.rs", Layer::Leaf),
    ("app/match_runtime/restore.rs", Layer::Entry),
    ("app/match_runtime/stage_result.rs", Layer::Pages),
    ("app/match_runtime/state.rs", Layer::Entry),
    ("app/match_runtime/super_selection.rs", Layer::Input),
    ("app/match_runtime/telemetry.rs", Layer::Leaf),
    ("app/match_runtime/watching.rs", Layer::Input),
    ("app/mobile_hud.rs", Layer::Presentation),
    ("app/mod.rs", Layer::Entry),
    ("app/network_goodbye.rs", Layer::Entry),
    ("app/new_mod.rs", Layer::Pages),
    ("app/persistence/commands.rs", Layer::Entry),
    ("app/persistence/resource_load.rs", Layer::Entry),
    ("app/presentation/", Layer::Presentation),
    ("app/radar_movie.rs", Layer::Presentation),
    ("app/random_map_file.rs", Layer::Entry),
    ("app/shell_campaign.rs", Layer::Pages),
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
    ("app/shell_random_map.rs", Layer::Pages),
    ("app/shell_saved_games.rs", Layer::Menus),
    ("app/shell_saved_seeds.rs", Layer::Pages),
    ("app/shell_skirmish.rs", Layer::Pages),
    ("app/shell_skirmish_setups.rs", Layer::Pages),
    ("app/shell_skirmish_team_menus.rs", Layer::Pages),
    ("app/shell_wol", Layer::Pages),
    ("app/shell_wol/live_service", Layer::Services),
    ("app/shell_wol/test_service.rs", Layer::Services),
    ("app/sidebar_projection.rs", Layer::Presentation),
    ("app/spawn_probe.rs", Layer::Entry),
    ("app/state.rs", Layer::Entry),
    ("app/telemetry_capture.rs", Layer::Entry),
    ("app/ui_modules/", Layer::Presentation),
    ("app/updater/", Layer::Pages),
    ("asset_tools/", Layer::Entry),
    ("audio/", Layer::Audio),
    ("bin/", Layer::Entry),
    ("entry.rs", Layer::Entry),
    ("horizon_match_profile.rs", Layer::Leaf),
    ("i18n/", Layer::I18n),
    ("lib.rs", Layer::Entry),
    ("main.rs", Layer::Entry),
    ("render/", Layer::Render),
    ("subtitle_preview.rs", Layer::Entry),
    ("touch_hud.rs", Layer::Leaf),
    ("ui/", Layer::Ui),
    ("web.rs", Layer::Leaf),
    ("web/", Layer::Leaf),
    ("web/graphics_loss.rs", Layer::Render),
    ("web/loop_wake.rs", Layer::Entry),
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
const LAYER_ITEMS: &[(&str, &str, Layer)] = &[
    ("app/cooperative_round.rs", "begin_next_mission", Layer::Entry),
    ("app/cooperative_round.rs", "return_to_shell", Layer::Entry),
    ("app/frontend/shell_transition.rs", "ShellExitStart", Layer::Pages),
    ("app/frontend/shell_transition.rs", "ShellExitThen", Layer::Entry),
    ("app/frontend/shell_transition.rs", "ShellSlideKind", Layer::Pages),
    ("app/frontend/state.rs", "ModFilesBox", Layer::Pages),
    ("app/frontend/state.rs", "ShellMessageBox", Layer::Pages),
    ("app/frontend/state.rs", "ShellMessageBoxPurpose", Layer::Pages),
    ("app/frontend/status_screen.rs", "Action::commit", Layer::Entry),
    ("app/lan_service.rs", "poll", Layer::Entry),
    ("app/loading/pump.rs", "EarlyCountryLoading", Layer::Pages),
    ("app/loading/pump.rs", "FALLBACK_BACKING_RGB", Layer::Pages),
    ("app/loading/pump.rs", "FALLBACK_PROGRESS_RAMP", Layer::Pages),
    ("app/loading/pump.rs", "FTOL_EPSILON", Layer::Pages),
    ("app/loading/pump.rs", "LoadingProgressState", Layer::Pages),
    ("app/loading/pump.rs", "NativeLoadingArt", Layer::Pages),
    ("app/loading/pump.rs", "NativeLoadingProgressCadence", Layer::Pages),
    ("app/loading/pump.rs", "NativeLoadingScreenState", Layer::Pages),
    ("app/loading/pump.rs", "PERCENT_DISPLAY_SCALE", Layer::Pages),
    ("app/loading/pump.rs", "PROGRESS_PERCENT_SCALE", Layer::Pages),
    ("app/loading/pump.rs", "STANDARD_SKIRMISH_PROGRESS_MAX", Layer::Pages),
    ("app/loading/pump.rs", "gamemd_ftol_positive_domain", Layer::Pages),
    ("app/loading/pump.rs", "loading_art_variant_from_launch_country", Layer::Pages),
    ("app/loading/pump.rs", "normalize_rgb", Layer::Pages),
    ("app/match_runtime/deferred_effects.rs", "DeferredClientEffects::apply", Layer::Entry),
    ("app/match_runtime/network_failure.rs", "acknowledge", Layer::Match),
    ("app/match_runtime/network_failure.rs", "pending", Layer::Match),
    ("app/match_runtime/network_failure.rs", "show", Layer::Match),
    ("app/match_runtime/network_failure.rs", "take_acknowledged", Layer::Match),
    ("app/match_runtime/redraw_gate.rs", "draw_limits", Layer::Entry),
    ("app/match_runtime/redraw_gate.rs", "is_menu", Layer::Entry),
    ("app/match_runtime/redraw_gate.rs", "network_picture_moves", Layer::Entry),
    ("app/match_runtime/redraw_gate.rs", "page_limits", Layer::Entry),
    ("app/match_runtime/redraw_gate.rs", "still_frame", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "advance_in_game_runtime", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "advance_in_game_runtime_exact_step", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "advance_in_game_runtime_mode", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "advance_one_simulation_frame", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "apply_trigger_effects", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "atlas_check_finds_miss", Layer::Presentation),
    ("app/match_runtime/sim_tick.rs", "drive_local_player_outcome_exit", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "finish_frame_pass", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "finish_simulation_frame", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "finish_threaded_frame", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "finish_threaded_output", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "finish_threaded_tick", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "publish_entity_atlas_growth", Layer::Presentation),
    ("app/match_runtime/sim_tick.rs", "refresh_entity_atlases", Layer::Presentation),
    ("app/match_runtime/sim_tick.rs", "resume_interrupted_frame", Layer::Entry),
    ("app/match_runtime/sim_tick.rs", "update_building_placement_preview", Layer::Input),
    ("app/match_runtime/stage_result.rs", "abort", Layer::Entry),
    ("app/match_runtime/stage_result.rs", "commit", Layer::Entry),
    ("app/match_runtime/stage_result.rs", "open", Layer::Entry),
    ("app/persistence/commands.rs", "PendingSavedGameLoad", Layer::Leaf),
    ("app/persistence/commands.rs", "quickload", Layer::Leaf),
    ("app/persistence/commands.rs", "request_saved_game_load", Layer::Leaf),
    ("app/persistence/options.rs", "apply_in_game_speed", Layer::Entry),
    ("app/persistence/options/launcher.rs", "apply_box", Layer::Entry),
    ("app/persistence/options/launcher.rs", "apply_launcher_parent", Layer::Entry),
    ("app/persistence/options/launcher.rs", "dispatch_launcher_parent_result", Layer::Entry),
    ("app/persistence/options/launcher.rs", "dispatch_launcher_preview_event", Layer::Entry),
    ("app/shell_campaign.rs", "commit_campaign_start", Layer::Entry),
    ("app/shell_campaign.rs", "start_campaign_scenario", Layer::Entry),
    ("app/shell_lan.rs", "LanServiceEvent", Layer::Match),
    ("app/shell_lan.rs", "LanServiceRequest", Layer::Match),
    ("app/shell_lan.rs", "reopen_lan_room", Layer::Entry),
    ("app/shell_main_menu.rs", "ServiceStep", Layer::Match),
    ("app/shell_main_menu.rs", "apply_service_steps", Layer::Entry),
    ("app/shell_main_menu.rs", "apply_step", Layer::Entry),
    ("app/shell_main_menu.rs", "begin_leaving_shell_dialog", Layer::Entry),
    ("app/shell_main_menu.rs", "close_finished_scenario", Layer::Entry),
    ("app/shell_main_menu.rs", "commit_in_game_options_page", Layer::Entry),
    ("app/shell_main_menu.rs", "confirm_edition_switch", Layer::Entry),
    ("app/shell_main_menu.rs", "dispatch_launcher_options_output", Layer::Entry),
    ("app/shell_main_menu.rs", "drive_shell_exit", Layer::Entry),
    ("app/shell_main_menu.rs", "handle_shell_message_box_mouse", Layer::Entry),
    ("app/shell_main_menu.rs", "leave_mission_result_screen", Layer::Entry),
    ("app/shell_main_menu.rs", "leave_shell_dialog", Layer::Entry),
    ("app/shell_main_menu.rs", "leave_shell_dialog_for_network_start", Layer::Entry),
    ("app/shell_main_menu.rs", "prepare_shell_terminal_exit", Layer::Entry),
    ("app/shell_main_menu.rs", "resolve_shell_message_box", Layer::Entry),
    ("app/shell_main_menu.rs", "resume_shell_after_match", Layer::Entry),
    ("app/shell_main_menu.rs", "retire_finished_scenario", Layer::Entry),
    ("app/shell_main_menu.rs", "route_shell_message_box_key", Layer::Entry),
    ("app/shell_movies_credits.rs", "MovieReturn", Layer::Entry),
    ("app/shell_movies_credits.rs", "return_from_fullscreen_movie", Layer::Entry),
    ("app/shell_movies_credits.rs", "start_credits_roll", Layer::Entry),
    ("app/shell_movies_credits.rs", "start_fullscreen_movie", Layer::Entry),
    ("app/shell_network_setup.rs", "LanGoReceiveMode", Layer::Match),
    ("app/shell_network_setup.rs", "NetworkSetupRequest", Layer::Match),
    ("app/shell_network_setup.rs", "StartPhase", Layer::Match),
    ("app/shell_network_setup.rs", "open_service_lobby", Layer::Entry),
    ("app/shell_network_setup.rs", "return_after_match", Layer::Entry),
    ("app/shell_network_setup/campaign_room.rs", "CampaignRoom", Layer::Match),
    ("app/shell_network_setup/campaign_room.rs", "local_map_verified", Layer::Match),
    ("app/shell_network_setup/maps.rs", "AssetMetadata", Layer::Match),
    ("app/shell_network_setup/maps.rs", "GeneratedMapManifest", Layer::Match),
    ("app/shell_network_setup/maps.rs", "accept_generated_manifest", Layer::Match),
    ("app/shell_network_setup/maps.rs", "accept_transfer_asset", Layer::Match),
    ("app/shell_network_setup/maps.rs", "generated_selection", Layer::Match),
    ("app/shell_network_setup/maps.rs", "host_generated_manifest", Layer::Match),
    ("app/shell_network_setup/maps.rs", "local_transfer_source", Layer::Match),
    ("app/shell_network_setup/maps.rs", "staging_digest", Layer::Match),
    ("app/shell_network_setup/maps.rs", "transfer_length", Layer::Match),
    ("app/shell_network_setup/maps.rs", "validate_room_map_name", Layer::Match),
    ("app/shell_network_setup/service.rs", "HostOptions", Layer::Match),
    ("app/shell_network_setup/service.rs", "NetworkSetupEvent", Layer::Match),
    ("app/shell_network_setup/wol.rs", "WolStartUser", Layer::Match),
    ("app/shell_skirmish.rs", "commit_skirmish_start", Layer::Entry),
    ("app/shell_skirmish.rs", "start_skirmish_session", Layer::Entry),
    ("app/shell_wol.rs", "reenter_after_match", Layer::Entry),
    ("app/shell_wol.rs", "return_from_wol", Layer::Entry),
    ("app/shell_wol/service.rs", "NET_STATUS_LOST", Layer::Match),
    ("app/shell_wol/service.rs", "SERVER_STATUS_READY", Layer::Match),
    ("app/shell_wol/service.rs", "WolApiStatus", Layer::Match),
    ("app/shell_wol/service.rs", "WolHighScoreRecord", Layer::Match),
    ("app/shell_wol/service.rs", "WolLadderRecord", Layer::Match),
    ("app/shell_wol/service.rs", "WolLoginAccepted", Layer::Match),
    ("app/shell_wol/service.rs", "WolMatch", Layer::Match),
    ("app/shell_wol/service.rs", "WolProvider", Layer::Match),
    ("app/shell_wol/service.rs", "WolServer", Layer::Match),
    ("app/shell_wol/service.rs", "WolServerList", Layer::Match),
    ("app/shell_wol/service.rs", "WolServiceEvent", Layer::Match),
    ("app/shell_wol/service.rs", "WolServiceRequest", Layer::Match),
    ("app/shell_wol/service.rs", "service_event", Layer::Entry),
    ("web.rs", "generate_map", Layer::Entry),
    ("web.rs", "generated_map", Layer::Entry),
    ("web.rs", "initialize", Layer::Entry),
    ("web.rs", "probe", Layer::Entry),
    ("web.rs", "read_spawn", Layer::Entry),
    ("web.rs", "run", Layer::Entry),
    ("web.rs", "start_game", Layer::Entry),
    ("web.rs", "start_spawn", Layer::Entry),
    ("web.rs", "version", Layer::Entry),
];

/// Names code of any layer may name, by the file that defines them: the
/// type the deferred continuations over `AppState` are boxed as, which
/// `app_state_closures_are_pinned_per_file` counts with those closures.
const EXEMPT_NAMES: &[(&str, &str)] = &[("app/frontend/shell_transition.rs", "ShellExitThen")];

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
    let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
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
const LAYER_PINS: &[(&str, Layer, usize)] = &[
    ("app/audio_runtime.rs", Layer::Entry, 3),
    ("app/audio_runtime.rs", Layer::Match, 3),
    ("app/chrono_screen.rs", Layer::Entry, 1),
    ("app/commander_feedback.rs", Layer::Entry, 2),
    ("app/cooperative_round.rs", Layer::Entry, 10),
    ("app/debug_tools.rs", Layer::Entry, 1),
    ("app/debug_tools.rs", Layer::Presentation, 1),
    ("app/device_loss.rs", Layer::Entry, 1),
    ("app/diagnostics/debug_overlays.rs", Layer::Entry, 1),
    ("app/diagnostics/perf_recorder.rs", Layer::Presentation, 2),
    ("app/diagnostics/performance_overlay.rs", Layer::Entry, 2),
    ("app/diagnostics/state.rs", Layer::Entry, 2),
    ("app/diagnostics/state.rs", Layer::Presentation, 2),
    ("app/diagnostics/state.rs", Layer::Input, 1),
    ("app/frontend/campaign_score_shell_render.rs", Layer::Entry, 2),
    ("app/frontend/campaign_score_shell_render.rs", Layer::Navigation, 1),
    ("app/frontend/campaign_shell_render.rs", Layer::Entry, 2),
    ("app/frontend/load_saved_game_render.rs", Layer::Entry, 2),
    ("app/frontend/main_menu_shell_render.rs", Layer::Entry, 5),
    ("app/frontend/main_menu_shell_render.rs", Layer::Navigation, 4),
    ("app/frontend/menu_page_render.rs", Layer::Entry, 2),
    ("app/frontend/menu_page_render.rs", Layer::Navigation, 2),
    ("app/frontend/mods_render.rs", Layer::Entry, 2),
    ("app/frontend/movies_credits_render.rs", Layer::Entry, 2),
    ("app/frontend/preview_zoom.rs", Layer::Entry, 1),
    ("app/frontend/score_shell_render.rs", Layer::Entry, 2),
    ("app/frontend/shell_layout.rs", Layer::Entry, 4),
    ("app/frontend/shell_layout.rs", Layer::Pages, 4),
    ("app/frontend/shell_pass.rs", Layer::Entry, 4),
    ("app/frontend/shell_pass.rs", Layer::Input, 1),
    ("app/frontend/shell_transition.rs", Layer::Entry, 4),
    ("app/frontend/skirmish_session.rs", Layer::Messages, 1),
    ("app/frontend/skirmish_session.rs", Layer::Match, 2),
    ("app/frontend/skirmish_shell_render.rs", Layer::Entry, 3),
    ("app/frontend/skirmish_shell_render.rs", Layer::Navigation, 2),
    ("app/frontend/skirmish_shell_render/abort.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/connection.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/controller.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/coop_score.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/diplomacy.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/game_options.rs", Layer::Entry, 1),
    ("app/frontend/skirmish_shell_render/in_game_shell.rs", Layer::Entry, 3),
    ("app/frontend/skirmish_shell_render/keyboard.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/keyboard.rs", Layer::Navigation, 1),
    ("app/frontend/skirmish_shell_render/lan_lobby.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/lan_lobby.rs", Layer::Navigation, 1),
    ("app/frontend/skirmish_shell_render/launcher_options.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/launcher_options.rs", Layer::Navigation, 1),
    ("app/frontend/skirmish_shell_render/modals.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/multiplayer_setup.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/multiplayer_setup.rs", Layer::Navigation, 1),
    ("app/frontend/skirmish_shell_render/network_failure.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/pause_menu.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/preview.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/restate.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/saved_games.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/sound.rs", Layer::Entry, 2),
    ("app/frontend/skirmish_shell_render/text.rs", Layer::Entry, 1),
    ("app/frontend/skirmish_shell_render/wol_lobby.rs", Layer::Entry, 1),
    ("app/frontend/skirmish_shell_render/wol_login.rs", Layer::Entry, 1),
    ("app/frontend/skirmish_shell_render/wol_page.rs", Layer::Entry, 2),
    ("app/frontend/startup_splash.rs", Layer::Presentation, 1),
    ("app/frontend/state.rs", Layer::Entry, 1),
    ("app/frontend/status_screen.rs", Layer::Entry, 10),
    ("app/frontend/wol_welcome_render.rs", Layer::Entry, 3),
    ("app/frontend/wol_welcome_render.rs", Layer::Navigation, 1),
    ("app/input/abort.rs", Layer::Entry, 4),
    ("app/input/auto_repair.rs", Layer::Entry, 1),
    ("app/input/beacon.rs", Layer::Entry, 2),
    ("app/input/beacon.rs", Layer::Presentation, 1),
    ("app/input/briefing_diplomacy.rs", Layer::Entry, 4),
    ("app/input/build_repeat.rs", Layer::Entry, 2),
    ("app/input/build_repeat.rs", Layer::Presentation, 1),
    ("app/input/camera.rs", Layer::Entry, 4),
    ("app/input/camera.rs", Layer::Presentation, 2),
    ("app/input/campaign_input.rs", Layer::Entry, 2),
    ("app/input/campaign_input.rs", Layer::Presentation, 2),
    ("app/input/chat.rs", Layer::Entry, 5),
    ("app/input/chat.rs", Layer::Pages, 2),
    ("app/input/chat.rs", Layer::Menus, 2),
    ("app/input/chat.rs", Layer::Presentation, 2),
    ("app/input/chat.rs", Layer::Input, 4),
    ("app/input/chrome_input.rs", Layer::Entry, 4),
    ("app/input/command_bar_input.rs", Layer::Entry, 3),
    ("app/input/commands.rs", Layer::Entry, 2),
    ("app/input/commands.rs", Layer::Presentation, 4),
    ("app/input/connection.rs", Layer::Entry, 2),
    ("app/input/context_order/formation.rs", Layer::Entry, 2),
    ("app/input/context_order/orders.rs", Layer::Entry, 2),
    ("app/input/context_order/orders.rs", Layer::Presentation, 1),
    ("app/input/context_order/queue.rs", Layer::Entry, 2),
    ("app/input/context_order/queue.rs", Layer::Presentation, 1),
    ("app/input/controller.rs", Layer::Entry, 2),
    ("app/input/controller.rs", Layer::Pages, 1),
    ("app/input/controller.rs", Layer::Menus, 4),
    ("app/input/coop_score.rs", Layer::Entry, 4),
    ("app/input/coop_score.rs", Layer::Navigation, 2),
    ("app/input/cursor.rs", Layer::Entry, 4),
    ("app/input/cursor.rs", Layer::Presentation, 5),
    ("app/input/dialog_page.rs", Layer::Entry, 2),
    ("app/input/dialog_page.rs", Layer::Pages, 2),
    ("app/input/diplomacy.rs", Layer::Entry, 4),
    ("app/input/diplomacy.rs", Layer::Pages, 3),
    ("app/input/dispatch.rs", Layer::Entry, 5),
    ("app/input/dispatch.rs", Layer::Menus, 9),
    ("app/input/dispatch.rs", Layer::Presentation, 21),
    ("app/input/dispatch/control_groups.rs", Layer::Entry, 2),
    ("app/input/dispatch/dev_tools.rs", Layer::Entry, 3),
    ("app/input/dispatch/dev_tools.rs", Layer::Menus, 1),
    ("app/input/dispatch/dev_tools.rs", Layer::Presentation, 3),
    ("app/input/dispatch/hotkey_dispatch.rs", Layer::Entry, 6),
    ("app/input/dispatch/hotkey_dispatch.rs", Layer::Pages, 2),
    ("app/input/dispatch/hotkey_dispatch.rs", Layer::Menus, 3),
    ("app/input/dispatch/hotkey_dispatch.rs", Layer::Presentation, 17),
    ("app/input/dispatch/selection.rs", Layer::Entry, 2),
    ("app/input/dispatch/selection.rs", Layer::Presentation, 1),
    ("app/input/dispatch/sidebar.rs", Layer::Entry, 3),
    ("app/input/dispatch/sidebar.rs", Layer::Menus, 2),
    ("app/input/dispatch/unit_orders.rs", Layer::Entry, 2),
    ("app/input/entity_pick.rs", Layer::Entry, 1),
    ("app/input/entity_pick.rs", Layer::Presentation, 10),
    ("app/input/ferry.rs", Layer::Entry, 1),
    ("app/input/guard_zone.rs", Layer::Entry, 1),
    ("app/input/guard_zone.rs", Layer::Presentation, 1),
    ("app/input/hardware_cursor.rs", Layer::Entry, 3),
    ("app/input/ime.rs", Layer::Entry, 7),
    ("app/input/ime.rs", Layer::Navigation, 1),
    ("app/input/ime.rs", Layer::Pages, 20),
    ("app/input/ime.rs", Layer::Menus, 2),
    ("app/input/ime.rs", Layer::Presentation, 1),
    ("app/input/in_game_options.rs", Layer::Entry, 2),
    ("app/input/keyboard.rs", Layer::Entry, 6),
    ("app/input/keyboard.rs", Layer::Pages, 4),
    ("app/input/layout_edit.rs", Layer::Entry, 3),
    ("app/input/messages.rs", Layer::Entry, 3),
    ("app/input/messages.rs", Layer::Menus, 1),
    ("app/input/messages.rs", Layer::Presentation, 8),
    ("app/input/messages.rs", Layer::Input, 7),
    ("app/input/multiplayer_setup.rs", Layer::Entry, 4),
    ("app/input/multiplayer_setup.rs", Layer::Navigation, 2),
    ("app/input/pause_menu.rs", Layer::Entry, 8),
    ("app/input/pause_menu.rs", Layer::Pages, 5),
    ("app/input/planning_mode.rs", Layer::Entry, 2),
    ("app/input/power_mode.rs", Layer::Entry, 2),
    ("app/input/power_mode.rs", Layer::Presentation, 1),
    ("app/input/primary_rotation.rs", Layer::Entry, 2),
    ("app/input/radar.rs", Layer::Entry, 2),
    ("app/input/radar.rs", Layer::Presentation, 6),
    ("app/input/restate.rs", Layer::Entry, 4),
    ("app/input/selection_navigation.rs", Layer::Entry, 2),
    ("app/input/selection_navigation.rs", Layer::Presentation, 1),
    ("app/input/smart_command.rs", Layer::Entry, 2),
    ("app/input/sound.rs", Layer::Entry, 4),
    ("app/input/state.rs", Layer::Presentation, 2),
    ("app/input/surrender.rs", Layer::Entry, 5),
    ("app/input/taunt.rs", Layer::Entry, 1),
    ("app/input/tooltips.rs", Layer::Entry, 3),
    ("app/lan_service.rs", Layer::Entry, 8),
    ("app/lan_service.rs", Layer::Pages, 20),
    ("app/lan_service.rs", Layer::Messages, 2),
    ("app/lan_service/cooperative.rs", Layer::Entry, 3),
    ("app/lan_service/cooperative.rs", Layer::Pages, 2),
    ("app/lan_service/gameplay.rs", Layer::Entry, 2),
    ("app/lan_service/loading.rs", Layer::Entry, 1),
    ("app/lan_service/loading.rs", Layer::Pages, 1),
    ("app/lan_service/lobby.rs", Layer::Entry, 3),
    ("app/lan_service/lobby.rs", Layer::Pages, 2),
    ("app/lan_service/maps.rs", Layer::Entry, 4),
    ("app/lan_service/maps.rs", Layer::Pages, 7),
    ("app/lan_service/online.rs", Layer::Entry, 3),
    ("app/lan_service/online.rs", Layer::Pages, 4),
    ("app/lan_service/options.rs", Layer::Entry, 4),
    ("app/lan_service/options.rs", Layer::Pages, 6),
    ("app/lan_service/setup_room.rs", Layer::Entry, 4),
    ("app/lan_service/setup_room.rs", Layer::Pages, 7),
    ("app/map_library.rs", Layer::Entry, 1),
    ("app/map_library.rs", Layer::Services, 2),
    ("app/match_diagnostics.rs", Layer::Presentation, 3),
    ("app/match_runtime/beacons.rs", Layer::Entry, 2),
    ("app/match_runtime/beacons.rs", Layer::Presentation, 1),
    ("app/match_runtime/beacons.rs", Layer::Input, 2),
    ("app/match_runtime/beacons.rs", Layer::Messages, 2),
    ("app/match_runtime/deferred_effects.rs", Layer::Entry, 1),
    ("app/match_runtime/deferred_effects.rs", Layer::Input, 1),
    ("app/match_runtime/narrative_sync.rs", Layer::Entry, 8),
    ("app/match_runtime/narrative_sync.rs", Layer::Pages, 2),
    ("app/match_runtime/narrative_sync.rs", Layer::Presentation, 3),
    ("app/match_runtime/narrative_sync.rs", Layer::Services, 3),
    ("app/match_runtime/network_failure.rs", Layer::Entry, 2),
    ("app/match_runtime/network_failure.rs", Layer::Pages, 1),
    ("app/match_runtime/network_failure.rs", Layer::Menus, 3),
    ("app/match_runtime/network_failure.rs", Layer::Presentation, 1),
    ("app/match_runtime/network_match.rs", Layer::Entry, 2),
    ("app/match_runtime/network_match.rs", Layer::Pages, 2),
    ("app/match_runtime/network_match.rs", Layer::Input, 1),
    ("app/match_runtime/network_match.rs", Layer::Messages, 5),
    ("app/match_runtime/network_match.rs", Layer::Services, 1),
    ("app/match_runtime/network_quality.rs", Layer::Entry, 1),
    ("app/match_runtime/redraw_gate.rs", Layer::Entry, 4),
    ("app/match_runtime/redraw_gate.rs", Layer::Presentation, 2),
    ("app/match_runtime/redraw_gate.rs", Layer::Input, 4),
    ("app/match_runtime/scenario_pause.rs", Layer::Entry, 4),
    ("app/match_runtime/scenario_pause.rs", Layer::Presentation, 1),
    ("app/match_runtime/scenario_pause.rs", Layer::Input, 1),
    ("app/match_runtime/sim_host.rs", Layer::Presentation, 4),
    ("app/match_runtime/sim_tick.rs", Layer::Entry, 9),
    ("app/match_runtime/sim_tick.rs", Layer::Navigation, 1),
    ("app/match_runtime/sim_tick.rs", Layer::Presentation, 16),
    ("app/match_runtime/sim_tick.rs", Layer::Input, 11),
    ("app/match_runtime/sim_tick.rs", Layer::Messages, 1),
    ("app/match_runtime/sound_dispatch.rs", Layer::Messages, 1),
    ("app/match_runtime/stage_result.rs", Layer::Entry, 6),
    ("app/match_runtime/watching.rs", Layer::Entry, 2),
    ("app/match_runtime/watching.rs", Layer::Presentation, 3),
    ("app/mobile_hud.rs", Layer::Entry, 5),
    ("app/mod_additions.rs", Layer::Match, 1),
    ("app/mods.rs", Layer::Entry, 3),
    ("app/mods.rs", Layer::Pages, 1),
    ("app/movie_playback.rs", Layer::Entry, 1),
    ("app/persistence/autosave.rs", Layer::Entry, 2),
    ("app/persistence/mod.rs", Layer::Entry, 2),
    ("app/persistence/mod.rs", Layer::Presentation, 2),
    ("app/persistence/mod.rs", Layer::Input, 1),
    ("app/persistence/options.rs", Layer::Presentation, 1),
    ("app/persistence/options/launcher.rs", Layer::Entry, 3),
    ("app/presentation/ares_tactical_text.rs", Layer::Entry, 2),
    ("app/presentation/beacon_labels.rs", Layer::Entry, 2),
    ("app/presentation/build_text.rs", Layer::Entry, 1),
    ("app/presentation/building_anim.rs", Layer::Entry, 1),
    ("app/presentation/field_parts.rs", Layer::Entry, 1),
    ("app/presentation/house_ui.rs", Layer::Entry, 1),
    ("app/presentation/instances/bridges.rs", Layer::Entry, 2),
    ("app/presentation/instances/fogged.rs", Layer::Entry, 1),
    ("app/presentation/instances/hd_units.rs", Layer::Entry, 1),
    ("app/presentation/instances/helpers.rs", Layer::Entry, 1),
    ("app/presentation/instances/model_units.rs", Layer::Entry, 3),
    ("app/presentation/instances/overlays.rs", Layer::Entry, 1),
    ("app/presentation/instances/projectiles.rs", Layer::Entry, 1),
    ("app/presentation/instances/shp.rs", Layer::Entry, 2),
    ("app/presentation/instances/units.rs", Layer::Entry, 2),
    ("app/presentation/instances/voxel_anims.rs", Layer::Entry, 1),
    ("app/presentation/ion_blasts.rs", Layer::Entry, 1),
    ("app/presentation/layout_parts.rs", Layer::Entry, 4),
    ("app/presentation/observer_strip.rs", Layer::Entry, 1),
    ("app/presentation/outcome_banner.rs", Layer::Entry, 1),
    ("app/presentation/player_layout.rs", Layer::Entry, 1),
    ("app/presentation/render/build_instances.rs", Layer::Entry, 4),
    ("app/presentation/render/draw_passes.rs", Layer::Entry, 3),
    ("app/presentation/render/draw_passes.rs", Layer::Pages, 1),
    ("app/presentation/render/draw_passes.rs", Layer::Menus, 1),
    ("app/presentation/render/ferry_lines.rs", Layer::Entry, 1),
    ("app/presentation/render/guard_zone_lines.rs", Layer::Entry, 1),
    ("app/presentation/render/mod.rs", Layer::Entry, 5),
    ("app/presentation/render/planning_lines.rs", Layer::Entry, 2),
    ("app/presentation/selection_brackets.rs", Layer::Entry, 1),
    ("app/presentation/sidebar_build.rs", Layer::Entry, 2),
    ("app/presentation/sidebar_command_bar.rs", Layer::Entry, 3),
    ("app/presentation/sidebar_gadgets.rs", Layer::Entry, 1),
    ("app/presentation/sidebar_render.rs", Layer::Entry, 4),
    ("app/presentation/sidebar_surface.rs", Layer::Entry, 2),
    ("app/presentation/state.rs", Layer::Menus, 2),
    ("app/presentation/super_timers.rs", Layer::Entry, 2),
    ("app/presentation/sw_sidebar.rs", Layer::Entry, 3),
    ("app/presentation/sw_sidebar_build.rs", Layer::Entry, 1),
    ("app/presentation/sw_sidebar_build.rs", Layer::Menus, 1),
    ("app/presentation/ui_overlays.rs", Layer::Entry, 3),
    ("app/presentation/window_ui.rs", Layer::Entry, 2),
    ("app/process_assets.rs", Layer::Pages, 2),
    ("app/process_assets.rs", Layer::Match, 1),
    ("app/radar_movie.rs", Layer::Entry, 2),
    ("app/renderer_state.rs", Layer::Pages, 1),
    ("app/renderer_state.rs", Layer::Presentation, 8),
    ("app/scenario_catalog.rs", Layer::Match, 1),
    ("app/shell_campaign.rs", Layer::Entry, 5),
    ("app/shell_campaign.rs", Layer::Navigation, 1),
    ("app/shell_lan.rs", Layer::Entry, 5),
    ("app/shell_lan.rs", Layer::Navigation, 2),
    ("app/shell_load_saved_game.rs", Layer::Entry, 3),
    ("app/shell_main_menu.rs", Layer::Entry, 17),
    ("app/shell_main_menu.rs", Layer::Pages, 1),
    ("app/shell_maps.rs", Layer::Entry, 2),
    ("app/shell_menu.rs", Layer::Entry, 7),
    ("app/shell_menu.rs", Layer::Navigation, 2),
    ("app/shell_mod_import.rs", Layer::Entry, 3),
    ("app/shell_mods.rs", Layer::Entry, 7),
    ("app/shell_movies_credits.rs", Layer::Entry, 6),
    ("app/shell_movies_credits.rs", Layer::Navigation, 1),
    ("app/shell_network_setup.rs", Layer::Entry, 7),
    ("app/shell_network_setup.rs", Layer::Navigation, 2),
    ("app/shell_network_setup/actions.rs", Layer::Entry, 7),
    ("app/shell_network_setup/actions/start.rs", Layer::Entry, 2),
    ("app/shell_network_setup/bans.rs", Layer::Entry, 1),
    ("app/shell_network_setup/campaign_room.rs", Layer::Entry, 2),
    ("app/shell_network_setup/campaign_room.rs", Layer::Pages, 2),
    ("app/shell_network_setup/cooperative.rs", Layer::Entry, 2),
    ("app/shell_network_setup/maps.rs", Layer::Entry, 1),
    ("app/shell_network_setup/maps.rs", Layer::Pages, 4),
    ("app/shell_network_setup/service.rs", Layer::Entry, 6),
    ("app/shell_network_setup/team_menus.rs", Layer::Entry, 2),
    ("app/shell_network_setup/teams.rs", Layer::Entry, 2),
    ("app/shell_network_setup/view.rs", Layer::Entry, 2),
    ("app/shell_network_setup/wol.rs", Layer::Entry, 6),
    ("app/shell_random_map.rs", Layer::Entry, 4),
    ("app/shell_rules.rs", Layer::Match, 1),
    ("app/shell_saved_games.rs", Layer::Entry, 7),
    ("app/shell_saved_games.rs", Layer::Pages, 7),
    ("app/shell_saved_seeds.rs", Layer::Entry, 3),
    ("app/shell_skirmish.rs", Layer::Entry, 8),
    ("app/shell_skirmish_setups.rs", Layer::Entry, 4),
    ("app/shell_skirmish_team_menus.rs", Layer::Entry, 2),
    ("app/shell_wol.rs", Layer::Entry, 7),
    ("app/shell_wol/buddies.rs", Layer::Entry, 1),
    ("app/shell_wol/buddy.rs", Layer::Entry, 5),
    ("app/shell_wol/buddy.rs", Layer::Navigation, 2),
    ("app/shell_wol/leaf.rs", Layer::Entry, 3),
    ("app/shell_wol/live_service.rs", Layer::Entry, 7),
    ("app/shell_wol/live_service.rs", Layer::Pages, 22),
    ("app/shell_wol/live_service/events.rs", Layer::Entry, 3),
    ("app/shell_wol/live_service/events.rs", Layer::Pages, 10),
    ("app/shell_wol/live_service/http.rs", Layer::Pages, 8),
    ("app/shell_wol/live_service/http/browser.rs", Layer::Pages, 4),
    ("app/shell_wol/live_service/maps.rs", Layer::Entry, 2),
    ("app/shell_wol/live_service/maps.rs", Layer::Pages, 10),
    ("app/shell_wol/live_service/match_start.rs", Layer::Entry, 4),
    ("app/shell_wol/live_service/match_start.rs", Layer::Pages, 13),
    ("app/shell_wol/live_service/requests.rs", Layer::Entry, 4),
    ("app/shell_wol/live_service/requests.rs", Layer::Pages, 17),
    ("app/shell_wol/live_service/responses.rs", Layer::Entry, 7),
    ("app/shell_wol/live_service/responses.rs", Layer::Pages, 19),
    ("app/shell_wol/live_service/sign_in.rs", Layer::Entry, 1),
    ("app/shell_wol/live_service/sign_in.rs", Layer::Pages, 3),
    ("app/shell_wol/lobby.rs", Layer::Entry, 5),
    ("app/shell_wol/lobby.rs", Layer::Navigation, 1),
    ("app/shell_wol/lobby/create.rs", Layer::Entry, 4),
    ("app/shell_wol/lobby/events.rs", Layer::Entry, 5),
    ("app/shell_wol/lobby/help.rs", Layer::Entry, 1),
    ("app/shell_wol/lobby/input.rs", Layer::Entry, 6),
    ("app/shell_wol/lobby/input.rs", Layer::Navigation, 2),
    ("app/shell_wol/lobby/join.rs", Layer::Entry, 4),
    ("app/shell_wol/lobby/join.rs", Layer::Navigation, 1),
    ("app/shell_wol/lobby/runners.rs", Layer::Entry, 4),
    ("app/shell_wol/lobby/visit.rs", Layer::Entry, 3),
    ("app/shell_wol/login.rs", Layer::Entry, 5),
    ("app/shell_wol/login.rs", Layer::Navigation, 1),
    ("app/shell_wol/login_info.rs", Layer::Entry, 1),
    ("app/shell_wol/my_info.rs", Layer::Entry, 5),
    ("app/shell_wol/options.rs", Layer::Entry, 5),
    ("app/shell_wol/page.rs", Layer::Entry, 3),
    ("app/shell_wol/persona.rs", Layer::Entry, 5),
    ("app/shell_wol/player_card.rs", Layer::Entry, 2),
    ("app/shell_wol/quick_match.rs", Layer::Entry, 5),
    ("app/shell_wol/quick_match.rs", Layer::Navigation, 2),
    ("app/shell_wol/service.rs", Layer::Entry, 6),
    ("app/shell_wol/service.rs", Layer::Pages, 3),
    ("app/shell_wol/test_service.rs", Layer::Entry, 4),
    ("app/shell_wol/test_service.rs", Layer::Pages, 20),
    ("app/shell_wol/translation.rs", Layer::Entry, 2),
    ("app/spawn_frame_cost.rs", Layer::Presentation, 1),
    ("app/startup.rs", Layer::Entry, 1),
    ("app/startup.rs", Layer::Pages, 1),
    ("app/state/platform.rs", Layer::Input, 2),
    ("app/telemetry_server.rs", Layer::Input, 3),
    ("app/types.rs", Layer::Input, 1),
    ("app/ui_modules/local.rs", Layer::Entry, 1),
    ("app/ui_modules/mod.rs", Layer::Entry, 2),
    ("app/ui_modules/paint.rs", Layer::Entry, 2),
    ("app/updater/mod.rs", Layer::Entry, 7),
    ("app/updater/notes.rs", Layer::Entry, 1),
    ("app/updater/switch_channel.rs", Layer::Entry, 5),
    ("render/frame_handoff.rs", Layer::Leaf, 1),
    ("render/gpu.rs", Layer::Leaf, 5),
    ("render/gpu_memory.rs", Layer::Leaf, 1),
    ("web/graphics_loss.rs", Layer::Leaf, 1),
    ("web/sim_worker.rs", Layer::Match, 1),
];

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
