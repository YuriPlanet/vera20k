mod settings;
mod ipc_types;
pub(crate) mod options;
mod process;
mod program;
mod spawn_ini;
#[cfg(test)]
mod tests;

pub(crate) use settings::{game_directory, launch_settings};
pub use ipc_types::{
    GeneratedMapResult, ProbeMapInfo, ProbeReport, ProbeRoomAgreement, VeraVersionReport,
};
pub use program::query_version;
pub(crate) use program::require_game_program;
pub use process::{
    now_unix_ms, prune_old_runs, restore_main_window, run_generate_map, run_probe,
    run_probe_with_lang, run_probe_with_room, snapshot_engine_log, spawn_engine_direct_and_exit,
    spawn_engine_managed, spawn_engine_managed_with_room, start_handoff_watcher,
    stop_running_process, EngineExitEvent, EngineRunningState, LaunchResponse, ProbeRoom,
    RunningEngine, ROOM_FILE,
};
#[cfg(test)]
pub use process::{
    direct_launch_work_dir, is_fresh_log_update, log_indicates_window_ready, parse_json_line,
    read_text_file_tail,
};
pub use spawn_ini::{
    build_campaign_spawn_ini, build_skirmish_spawn_ini, CampaignLaunchRequest, GenerateMapRequest,
    RawSpawnLaunchRequest, SkirmishLaunchRequest,
};
#[cfg(test)]
pub use spawn_ini::{
    build_random_map_sed, build_skirmish_spawn_ini_with_seed, RandomMapOptions, SkirmishSeat,
};
