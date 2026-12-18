//! The pins of the ratchets in `client_owners.rs` that the client's cleanup
//! lowers often, kept apart from the scans that read them.

/// Each client file's count of functions that take AppState.
#[rustfmt::skip]
pub(super) const APP_STATE_TAKERS: &[(&str, usize)] = &[
    ("app/browser_lifecycle.rs", 2),
    ("app/campaign_defeat.rs", 3),
    ("app/campaign_victory.rs", 1),
    ("app/frame.rs", 6),
    ("app/graphics_lost.rs", 2),
    ("app/graphics_recovery.rs", 7),
    ("app/handler.rs", 24),
    ("app/headless.rs", 1),
    ("app/hidden_run.rs", 5),
    ("app/in_game.rs", 8),
    ("app/initialize.rs", 1),
    ("app/input/ime.rs", 14),
    ("app/input_driver.rs", 15),
    ("app/lan_service_driver/cooperative.rs", 1),
    ("app/lan_service_driver/lobby.rs", 1),
    ("app/lan_service_driver/maps.rs", 3),
    ("app/lan_service_driver/mod.rs", 6),
    ("app/lan_service_driver/options.rs", 5),
    ("app/lan_service_driver/setup_room.rs", 3),
    ("app/loading/pump.rs", 11),
    ("app/loading/transitions.rs", 2),
    ("app/match_hold.rs", 1),
    ("app/match_runtime/narrative_driver.rs", 3),
    ("app/match_runtime/network_match_driver.rs", 1),
    ("app/match_runtime/restore.rs", 1),
    ("app/match_runtime/sim_tick_driver.rs", 15),
    ("app/menus_driver.rs", 2),
    ("app/mod.rs", 6),
    ("app/network_goodbye.rs", 3),
    ("app/online_driver/lan.rs", 6),
    ("app/online_driver/mod.rs", 6),
    ("app/online_driver/setup.rs", 18),
    ("app/online_driver/wol.rs", 7),
    ("app/persistence/commands.rs", 3),
    ("app/shell_capture_driver.rs", 3),
    ("app/shell_driver.rs", 53),
    ("app/shell_driver/exit.rs", 4),
    ("app/shell_wol_driver/live_service.rs", 3),
    ("app/shell_wol_driver/live_service/events.rs", 1),
    ("app/shell_wol_driver/live_service/match_start.rs", 7),
    ("app/shell_wol_driver/live_service/requests.rs", 5),
    ("app/shell_wol_driver/live_service/responses.rs", 1),
    ("app/shell_wol_driver/mod.rs", 1),
    ("app/shell_wol_driver/test_service.rs", 11),
    ("app/spawn_launch.rs", 8),
    ("app/telemetry_capture.rs", 3),
    ("web.rs", 1),
    ("web/loop_wake.rs", 12),
];

/// Each client file's count of closures and callback types over AppState.
#[rustfmt::skip]
pub(super) const APP_STATE_CLOSURES: &[(&str, usize)] = &[
    ("app/handler.rs", 21),
    ("app/lan_service_driver/mod.rs", 1),
];
