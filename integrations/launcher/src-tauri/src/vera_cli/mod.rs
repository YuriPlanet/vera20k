mod config_toml;
mod ipc_types;
pub(crate) mod options;
mod process;
mod spawn_ini;
#[cfg(test)]
mod tests;

pub use config_toml::{
    build_config_toml, build_config_toml_with_settings, recover_orphaned_bundle_config,
};
#[cfg(test)]
pub use config_toml::{
    patch_config_toml_ra2_dir, patch_config_toml_with_settings,
    recover_orphaned_bundle_config_in_dir,
};
pub use ipc_types::{
    GeneratedMapResult, ProbeMapInfo, ProbeReport, ProbeRoomAgreement, VeraVersionReport,
};
pub use process::{
    now_unix_ms, prune_old_runs, query_version, restore_main_window, run_generate_map, run_probe,
    run_probe_with_lang, run_probe_with_room, snapshot_engine_log, spawn_engine_managed,
    spawn_engine_managed_with_room, start_handoff_watcher, stop_running_process, EngineExitEvent,
    EngineRunningState, LaunchResponse, ProbeRoom, RunningEngine, ROOM_FILE,
};
#[cfg(test)]
pub use process::{is_fresh_log_update, log_indicates_window_ready, parse_json_line};
pub use spawn_ini::{
    build_campaign_spawn_ini, build_skirmish_spawn_ini, CampaignLaunchRequest, GenerateMapRequest,
    RawSpawnLaunchRequest, SkirmishLaunchRequest,
};
#[cfg(test)]
pub use spawn_ini::{
    build_random_map_sed, build_skirmish_spawn_ini_with_seed, RandomMapOptions, SkirmishSeat,
};
