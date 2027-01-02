use crate::catalog::{
    self, delete_replay_file, import_map_files, rename_replay_file, scan_local_maps,
    scan_local_mods, scan_local_replays, HdMapPreview, LocalMapCatalog, LocalMapEntry,
    LocalModCatalog, LocalReplayCatalog, MapCardPreview,
};

#[tauri::command]
pub async fn list_local_maps(
    vera_bin: Option<String>,
    ra2_dir: Option<String>,
    custom_maps_dir: Option<String>,
) -> Result<LocalMapCatalog, String> {
    tauri::async_runtime::spawn_blocking(move || {
        scan_local_maps(
            vera_bin.as_deref(),
            ra2_dir.as_deref(),
            custom_maps_dir.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("list_local_maps worker failed: {e}"))
}

#[tauri::command]
pub async fn list_local_mods(vera_bin: Option<String>) -> Result<LocalModCatalog, String> {
    tauri::async_runtime::spawn_blocking(move || scan_local_mods(vera_bin.as_deref()))
        .await
        .map_err(|e| format!("list_local_mods worker failed: {e}"))
}

#[tauri::command]
pub async fn import_mod(
    app: tauri::AppHandle,
    vera_bin: Option<String>,
    directory: bool,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    // Only import a source the player picked in the native dialog.
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = app.dialog().file();
        let selected = if directory {
            dialog.blocking_pick_folder()
        } else {
            dialog.add_filter("ZIP", &["zip"]).blocking_pick_file()
        };
        let Some(selected) = selected else {
            return Ok(None);
        };
        let source = selected.into_path().map_err(|err| err.to_string())?;
        let mods = crate::config::vera_profile_dir(vera_bin.as_deref()).join("Mods");
        catalog::install_mod(&mods, &source).map(Some)
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn list_local_replays(vera_bin: Option<String>) -> Result<LocalReplayCatalog, String> {
    tauri::async_runtime::spawn_blocking(move || scan_local_replays(vera_bin.as_deref()))
        .await
        .map_err(|e| format!("list_local_replays worker failed: {e}"))
}

#[tauri::command]
pub async fn render_map_preview(
    vera_bin: String,
    ra2_dir: String,
    map_path: String,
    max_width: Option<u32>,
    max_height: Option<u32>,
    thumbnail_only: Option<bool>,
) -> Result<HdMapPreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        catalog::render_map_preview_blocking(
            &vera_bin,
            &ra2_dir,
            &map_path,
            max_width.unwrap_or(1600),
            max_height.unwrap_or(1200),
            thumbnail_only.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| format!("Map preview worker failed: {e}"))?
}

#[tauri::command]
pub async fn inspect_map_card_previews(
    vera_bin: Option<String>,
    map_paths: Vec<String>,
) -> Result<Vec<MapCardPreview>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        catalog::inspect_map_card_previews_blocking(vera_bin.as_deref(), &map_paths)
    })
    .await
    .map_err(|e| format!("inspect_map_card_previews worker failed: {e}"))
}

#[tauri::command]
pub async fn get_cached_map_preview_paths(
    vera_bin: Option<String>,
    map_paths: Vec<String>,
) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        catalog::get_cached_map_preview_paths_blocking(vera_bin.as_deref(), &map_paths)
    })
    .await
    .map_err(|e| format!("get_cached_map_preview_paths worker failed: {e}"))
}

#[tauri::command]
pub async fn import_maps(
    vera_bin: Option<String>,
    src_paths: Vec<String>,
) -> Result<Vec<LocalMapEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || import_map_files(vera_bin.as_deref(), &src_paths))
        .await
        .map_err(|e| format!("import_maps worker failed: {e}"))?
}

#[tauri::command]
pub fn rename_replay(
    vera_bin: Option<String>,
    replay_path: String,
    new_name: String,
) -> Result<String, String> {
    rename_replay_file(vera_bin.as_deref(), &replay_path, &new_name)
}

#[tauri::command]
pub fn delete_replay(vera_bin: Option<String>, replay_path: String) -> Result<(), String> {
    delete_replay_file(vera_bin.as_deref(), &replay_path)
}

#[tauri::command]
pub async fn get_classic_menu_preview(ra2_dir: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::classic_menu_preview::get_classic_menu_preview_blocking(&ra2_dir)
    })
    .await
    .map_err(|e| format!("get_classic_menu_preview worker failed: {e}"))?
}
