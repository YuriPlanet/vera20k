mod catalog;
mod classic_menu_preview;
mod commands;
mod config;
mod deep_link;
mod diagnostics;
mod discord_rpc;
mod launcher_counts;
mod lobby_v4;
mod map_preview;
mod relay_probes;
mod spawn_ini;
mod updater;
mod vera_cli;

use config::WindowBounds;
use deep_link::{DeepLinkAction, PendingDeepLinks};
use discord_rpc::DiscordRpcManager;
use lobby_v4::LobbyManager;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewWindow,
    WindowEvent,
};
use updater::DownloadState;
use vera_cli::RunningEngine;

fn clamp_window_bounds_to_monitors(
    bounds: &WindowBounds,
    monitors: &[(i32, i32, u32, u32)],
) -> Option<(u32, u32, i32, i32)> {
    if bounds.width < 1024 || bounds.height < 680 {
        return None;
    }
    let center_x = bounds.x.saturating_add((bounds.width / 2) as i32);
    let center_y = bounds.y.saturating_add((bounds.height / 2) as i32);
    let &(mon_x, mon_y, mon_w, mon_h) = monitors.iter().find(|&&(pos_x, pos_y, sz_w, sz_h)| {
        bounds.y >= pos_y
            && center_x >= pos_x
            && center_x < pos_x.saturating_add(sz_w as i32)
            && center_y >= pos_y
            && center_y < pos_y.saturating_add(sz_h as i32)
    })?;
    let clamped_w = bounds.width.min(mon_w).max(1024u32.min(mon_w));
    let clamped_h = bounds.height.min(mon_h).max(680u32.min(mon_h));
    let max_x = mon_x.saturating_add(mon_w.saturating_sub(clamped_w) as i32);
    let max_y = mon_y.saturating_add(mon_h.saturating_sub(clamped_h) as i32);
    let clamped_x = bounds.x.clamp(mon_x, max_x.max(mon_x));
    let clamped_y = bounds.y.clamp(mon_y, max_y.max(mon_y));
    Some((clamped_w, clamped_h, clamped_x, clamped_y))
}

/// The main window starts hidden (tauri.conf.json), so the page can draw its first full frame
/// before anyone sees it. The page shows it with `reveal_main_window`. On a slow start (a first
/// launch, a busy machine) startup shows it after `MAIN_WINDOW_REVEAL_FALLBACK` anyway: the page
/// is still under its cover then, which has the window's own background colour, and fades in when
/// it is ready.
#[derive(Default)]
struct MainWindowReveal(AtomicBool);

const MAIN_WINDOW_REVEAL_FALLBACK: Duration = Duration::from_secs(3);

impl MainWindowReveal {
    /// True for the first caller only, so the startup reveal never shows a window that something
    /// later hid on purpose, such as hiding the launcher while a match runs.
    fn claim(&self) -> bool {
        !self.0.swap(true, Ordering::SeqCst)
    }
}

fn reveal_main_window_once(app: &AppHandle) {
    if app.state::<MainWindowReveal>().claim() {
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.show();
            if app.state::<LauncherWindowMode>().take_pending_maximize() {
                let _ = win.maximize();
            }
        }
    }
}

/// Tracks whether the main window is still showing the compact startup chooser or has expanded
/// into the full launcher workspace. Closing while in chooser mode never overwrites saved bounds.
#[derive(Default)]
pub(crate) struct LauncherWindowMode {
    full_launcher: AtomicBool,
    pending_maximize: AtomicBool,
}

impl LauncherWindowMode {
    pub(crate) fn is_full(&self) -> bool {
        self.full_launcher.load(Ordering::SeqCst)
    }

    fn enter_full(&self) -> bool {
        !self.full_launcher.swap(true, Ordering::SeqCst)
    }

    fn set_pending_maximize(&self, value: bool) {
        self.pending_maximize.store(value, Ordering::SeqCst);
    }

    fn take_pending_maximize(&self) -> bool {
        self.pending_maximize.swap(false, Ordering::SeqCst)
    }
}

const CHOOSER_WIDTH: f64 = 880.0;
const CHOOSER_HEIGHT: f64 = 604.0;
const CHOOSER_MIN_WIDTH: f64 = 680.0;
const CHOOSER_MIN_HEIGHT: f64 = 440.0;
const FULL_DEFAULT_WIDTH: f64 = 1440.0;
const FULL_DEFAULT_HEIGHT: f64 = 900.0;
const FULL_MIN_WIDTH: f64 = 1024.0;
const FULL_MIN_HEIGHT: f64 = 680.0;

fn compute_clamped_logical_size(
    target_w: f64,
    target_h: f64,
    min_w: f64,
    min_h: f64,
    monitor: Option<(u32, u32, f64)>,
) -> (f64, f64) {
    match monitor {
        Some((phys_w, phys_h, scale)) => {
            let s = scale.max(1.0);
            let mon_w = (phys_w as f64 / s - 48.0).max(min_w);
            let mon_h = (phys_h as f64 / s - 72.0).max(min_h);
            (target_w.min(mon_w), target_h.min(mon_h))
        }
        None => (target_w, target_h),
    }
}

fn current_monitor_metrics(win: &WebviewWindow) -> Option<(u32, u32, f64)> {
    win.current_monitor()
        .ok()
        .flatten()
        .map(|mon| (mon.size().width, mon.size().height, mon.scale_factor()))
}

fn apply_chooser_window_bounds(win: &WebviewWindow) {
    let _ = win.unmaximize();
    let _ = win.set_min_size(Some(LogicalSize::new(CHOOSER_MIN_WIDTH, CHOOSER_MIN_HEIGHT)));
    let (w, h) = compute_clamped_logical_size(
        CHOOSER_WIDTH,
        CHOOSER_HEIGHT,
        CHOOSER_MIN_WIDTH,
        CHOOSER_MIN_HEIGHT,
        current_monitor_metrics(win),
    );
    let _ = win.set_size(LogicalSize::new(w, h));
    let _ = win.center();
}

fn apply_full_window_bounds(
    win: &WebviewWindow,
    bounds: Option<&WindowBounds>,
    mode: &LauncherWindowMode,
) {
    let visible = win.is_visible().unwrap_or(false);
    let want_maximized = bounds.is_some_and(|b| b.maximized);
    if !want_maximized && win.is_maximized().unwrap_or(false) {
        let _ = win.unmaximize();
    }
    let _ = win.set_min_size(Some(LogicalSize::new(FULL_MIN_WIDTH, FULL_MIN_HEIGHT)));
    if let Some(bounds) = bounds {
        if let Ok(monitors) = win.available_monitors() {
            let rects: Vec<(i32, i32, u32, u32)> = monitors
                .iter()
                .map(|m| {
                    let pos = m.position();
                    let sz = m.size();
                    (pos.x, pos.y, sz.width, sz.height)
                })
                .collect();
            if let Some((w, h, x, y)) = clamp_window_bounds_to_monitors(bounds, &rects) {
                // Position before size so moving onto a monitor with a different DPI settles
                // before applying the exact saved physical dimensions.
                let _ = win.set_position(PhysicalPosition::new(x, y));
                let _ = win.set_size(PhysicalSize::new(w, h));
                if bounds.maximized {
                    if visible {
                        let _ = win.maximize();
                    } else {
                        mode.set_pending_maximize(true);
                    }
                }
                return;
            }
        }
    }
    mode.set_pending_maximize(false);
    let (w, h) = compute_clamped_logical_size(
        FULL_DEFAULT_WIDTH,
        FULL_DEFAULT_HEIGHT,
        FULL_MIN_WIDTH,
        FULL_MIN_HEIGHT,
        current_monitor_metrics(win),
    );
    let _ = win.set_size(LogicalSize::new(w, h));
    let _ = win.center();
}

#[tauri::command]
fn reveal_main_window(app: AppHandle) {
    reveal_main_window_once(&app);
}

#[tauri::command]
fn enter_full_launcher(app: AppHandle) {
    let mode = app.state::<LauncherWindowMode>();
    if mode.enter_full() {
        if let Some(win) = app.get_webview_window("main") {
            let cfg = config::load_config();
            apply_full_window_bounds(&win, cfg.window_bounds.as_ref(), &mode);
            if win.is_visible().unwrap_or(false) {
                let _ = win.set_focus();
            }
        }
    }
}

fn dispatch_deep_link(app: &AppHandle, action: DeepLinkAction) {
    if app
        .state::<PendingDeepLinks>()
        .enqueue_or_should_emit(action.clone())
    {
        let _ = app.emit("vera-deep-link", action);
    }
    vera_cli::restore_main_window(app);
}

/// Apply the bundled launcher icon to the macOS Dock and Cmd+Tab switcher
/// at startup so unbundled `tauri dev` runs also display the launcher logo.
#[cfg(target_os = "macos")]
fn set_macos_dock_icon() {
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    const DOCK_ICON_PNG: &[u8] = include_bytes!("../icons/icon.png");
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(DOCK_ICON_PNG);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        // SAFETY: called on the main thread during Tauri setup with a valid NSImage.
        unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
    }
}

fn cli_version_output<I, S>(args: I) -> Option<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter()
        .any(|arg| matches!(arg.as_ref(), "--version" | "-V"))
        .then(|| format!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION")))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Some(banner) = cli_version_output(std::env::args().skip(1)) {
        println!("{banner}");
        return;
    }
    let initial_cfg = config::load_config();
    let initial_bounds = initial_cfg.window_bounds.clone();

    tauri::Builder::default()
        .manage(RunningEngine::default())
        .manage(LobbyManager::default())
        .manage(DownloadState::default())
        .manage(launcher_counts::Counts::new(initial_cfg.share_launcher_counts))
        .manage(DiscordRpcManager::new(
            initial_cfg.discord_rpc_enabled,
            initial_cfg.discord_app_id.clone(),
        ))
        .manage(PendingDeepLinks::default())
        .manage(MainWindowReveal::default())
        .manage(LauncherWindowMode::default())
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let links = deep_link::extract_deep_links_from_args(argv.into_iter().skip(1));
            if links.is_empty() {
                vera_cli::restore_main_window(app);
            } else {
                for action in links {
                    dispatch_deep_link(app, action);
                }
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            app.state::<launcher_counts::Counts>().opened();
            #[cfg(target_os = "macos")]
            set_macos_dock_icon();
            let mut has_cold_deep_links = false;
            for action in deep_link::extract_deep_links_from_args(std::env::args().skip(1)) {
                has_cold_deep_links = true;
                app.state::<PendingDeepLinks>().push_cold_start(action);
            }
            if let Some(win) = app.get_webview_window("main") {
                let mode = app.state::<LauncherWindowMode>();
                if has_cold_deep_links {
                    mode.enter_full();
                    apply_full_window_bounds(&win, initial_bounds.as_ref(), &mode);
                } else {
                    apply_chooser_window_bounds(&win);
                }
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(MAIN_WINDOW_REVEAL_FALLBACK);
                reveal_main_window_once(&handle);
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(true) = event {
                if window.label() == "main" {
                    let _ = window.request_user_attention(None);
                }
            }
            if let WindowEvent::CloseRequested { .. } = event {
                if window.label() == "main"
                    && window.app_handle().state::<LauncherWindowMode>().is_full()
                {
                    let is_min = window.is_minimized().unwrap_or(false);
                    if !is_min {
                        if let (Ok(size), Ok(pos)) = (window.inner_size(), window.outer_position()) {
                            if size.width >= 400 && size.height >= 300 {
                                let maximized = window.is_maximized().unwrap_or(false);
                                let _ = config::update_config(|cfg| {
                                    cfg.window_bounds = Some(WindowBounds {
                                        width: size.width,
                                        height: size.height,
                                        x: pos.x,
                                        y: pos.y,
                                        maximized,
                                    });
                                });
                            }
                        }
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::system::get_config,
            commands::system::save_config,
            commands::system::detect_install,
            commands::engine::vera_version,
            commands::engine::vera_probe,
            vera_cli::options::vera_game_options,
            commands::engine::vera_generate_map,
            commands::catalog::list_local_maps,
            commands::catalog::list_local_mods,
            commands::catalog::import_mod,
            commands::catalog::list_local_replays,
            commands::catalog::render_map_preview,
            commands::catalog::inspect_map_card_previews,
            commands::catalog::get_cached_map_preview_paths,
            commands::engine::launch_skirmish,
            commands::engine::launch_campaign,
            commands::engine::launch_raw_spawn,
            commands::engine::launch_vera_game,
            commands::engine::launch_replay,
            commands::engine::get_engine_status,
            commands::engine::stop_running_engine,
            commands::system::open_in_file_manager,
            commands::system::export_diagnostics_zip,
            commands::catalog::import_maps,
            commands::catalog::rename_replay,
            commands::catalog::delete_replay,
            commands::catalog::get_classic_menu_preview,
            commands::updater::check_updates,
            commands::updater::download_engine_installer,
            commands::updater::download_launcher_installer,
            commands::updater::cancel_engine_download,
            commands::updater::install_engine_installer,
            commands::updater::install_launcher_installer,
            commands::updater::open_downloaded_installer,
            commands::updater::open_external_url,
            commands::system::configure_discord_rpc,
            commands::system::set_discord_presence,
            commands::system::get_discord_rpc_status,
            commands::system::take_pending_deep_links,
            commands::system::request_window_attention,
            reveal_main_window,
            enter_full_launcher,
            commands::lobby::lobby_stats,
            commands::lobby::lobby_status,
            commands::lobby::lobby_remembered,
            commands::lobby::lobby_forget_remembered,
            commands::lobby::lobby_sign_in,
            commands::lobby::lobby_sign_out,
            commands::lobby::lobby_register,
            commands::lobby::lobby_verify_account,
            commands::lobby::lobby_forgot_password,
            commands::lobby::lobby_reset_password,
            commands::lobby::lobby_request_delete_code,
            commands::lobby::lobby_delete_account,
            commands::lobby::lobby_rename_account,
            commands::lobby::lobby_send_chat,
            commands::lobby::lobby_command,
            commands::lobby::lobby_translate,
            commands::lobby::lobby_refresh_snapshot,
            commands::lobby::lobby_leaderboard,
            commands::lobby::lobby_player_profile,
            commands::lobby::lobby_map_catalog,
            commands::lobby::lobby_download_map,
            commands::lobby::lobby_watch_match,
            commands::lobby::lobby_create_room,
            commands::lobby::lobby_join_room,
            commands::lobby::lobby_leave_room,
            commands::lobby::lobby_start_quick_match,
            commands::lobby::lobby_cancel_quick_match,
            commands::lobby::lobby_join_paired_qm,
            commands::lobby::lobby_probe_room_map,
            commands::lobby::lobby_upload_room_map,
            commands::lobby::lobby_download_room_map,
            commands::lobby::lobby_resume_match,
            commands::lobby::lobby_launch_online_match,
            commands::lobby::lobby_resume_online_match,
            commands::lobby::lobby_rejoin_offer,
            commands::lobby::lobby_forget_rejoin,
            commands::lobby::lobby_rejoin_saved,
        ])
        .build(tauri::generate_context!())
        .expect("error while building VERA20K Launcher")
        .run(|app_handle, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                vera_cli::restore_main_window(app_handle);
            }
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            if let tauri::RunEvent::Opened { urls } = &event {
                for url in urls {
                    if let Some(action) = deep_link::parse_deep_link(url.as_str()) {
                        enter_full_launcher(app_handle.clone());
                        dispatch_deep_link(app_handle, action);
                    }
                }
            }
            if let tauri::RunEvent::Exit = event {
                app_handle.state::<DiscordRpcManager>().shutdown();
                let mgr = app_handle.state::<LobbyManager>().inner().clone();
                let playing = app_handle.state::<RunningEngine>().busy();
                let app = app_handle.clone();
                tauri::async_runtime::block_on(async move {
                    mgr.close(&app, &lobby_v4::rejoin::directory(), playing)
                        .await;
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn cli_version_flag_prints_package_name_and_version() {
        assert_eq!(
            cli_version_output(["--version"]),
            Some(format!(
                "vera20k-desktop-launcher {}",
                env!("CARGO_PKG_VERSION")
            ))
        );
        assert_eq!(
            cli_version_output(["-V"]),
            Some(format!(
                "vera20k-desktop-launcher {}",
                env!("CARGO_PKG_VERSION")
            ))
        );
        assert_eq!(cli_version_output(["vera20k://join/room1"]), None);
    }

    #[test]
    fn main_window_reveal_is_claimed_only_once() {
        // The page's reveal and the startup fallback both try to show the window; only the first
        // shows it, so a window hidden later on purpose stays hidden.
        let reveal = MainWindowReveal::default();
        assert!(reveal.claim());
        assert!(!reveal.claim());
        assert!(!reveal.claim());
    }

    #[test]
    fn launcher_window_mode_starts_in_chooser_and_enters_full_only_once() {
        let mode = LauncherWindowMode::default();
        assert!(!mode.is_full());
        assert!(!mode.take_pending_maximize());
        mode.set_pending_maximize(true);
        assert!(mode.take_pending_maximize());
        assert!(!mode.take_pending_maximize());
        assert!(mode.enter_full());
        assert!(mode.is_full());
        assert!(!mode.enter_full());
    }

    #[test]
    fn clamped_logical_size_respects_monitor_margins_and_minimums() {
        assert_eq!(
            compute_clamped_logical_size(860.0, 550.0, 680.0, 440.0, Some((2560, 1440, 2.0))),
            (860.0, 550.0)
        );
        assert_eq!(
            compute_clamped_logical_size(860.0, 550.0, 680.0, 440.0, Some((800, 520, 1.0))),
            (752.0, 448.0)
        );
        assert_eq!(
            compute_clamped_logical_size(1440.0, 900.0, 1024.0, 680.0, None),
            (1440.0, 900.0)
        );
    }

    #[test]
    fn clamp_window_bounds_enforces_titlebar_and_monitor_size() {
        let monitors = vec![(0, 0, 1920, 1080)];

        // Off-screen negative top (hidden titlebar) is rejected
        let off_top = WindowBounds {
            width: 1400,
            height: 900,
            x: 100,
            y: -40,
            maximized: false,
        };
        assert_eq!(clamp_window_bounds_to_monitors(&off_top, &monitors), None);

        // Oversized 4K bounds on a 1080p screen clamp down to 1920x1080
        let oversized = WindowBounds {
            width: 3000,
            height: 2000,
            x: 50,
            y: 50,
            maximized: false,
        };
        assert_eq!(
            clamp_window_bounds_to_monitors(&oversized, &monitors),
            Some((1920, 1080, 0, 0))
        );

        // Normal in-bounds window is preserved
        let normal = WindowBounds {
            width: 1280,
            height: 800,
            x: 120,
            y: 90,
            maximized: false,
        };
        assert_eq!(
            clamp_window_bounds_to_monitors(&normal, &monitors),
            Some((1280, 800, 120, 90))
        );
    }

    #[test]
    fn resolve_via_existing_ancestor_rejects_parent_dir_traversal() {
        assert_eq!(
            commands::system::resolve_via_existing_ancestor(Path::new("/tmp/foo/../bar")),
            None
        );
    }

    #[test]
    fn tauri_config_enforces_csp_and_bundles_legal_notices() {
        use std::collections::HashMap;
        use tauri::utils::config::{BundleResources, Csp, CspDirectiveSources};

        fn parse_csp_map(csp: &Csp) -> HashMap<String, Vec<String>> {
            let raw_map: HashMap<String, CspDirectiveSources> = csp.clone().into();
            assert!(!raw_map.is_empty(), "CSP directive map must not be empty");
            let mut parsed = HashMap::new();
            for (directive, sources) in raw_map {
                assert!(
                    !directive.trim().is_empty(),
                    "CSP must not contain an empty directive"
                );
                let list: Vec<String> = match sources {
                    CspDirectiveSources::Inline(s) => s.split(' ').map(str::to_string).collect(),
                    CspDirectiveSources::List(v) => v,
                };
                assert!(
                    list.iter().all(|tok| !tok.is_empty()),
                    "CSP directive {directive} contains empty tokens (double spaces?): {list:?}"
                );
                parsed.insert(directive, list);
            }
            parsed
        }

        let cfg: tauri::Config = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json must deserialize as tauri::Config");

        let prod_csp = parse_csp_map(
            cfg.app
                .security
                .csp
                .as_ref()
                .expect("production CSP must be configured"),
        );
        let default_src = prod_csp.get("default-src").expect("default-src missing");
        for required in ["'self'", "tauri:", "http://tauri.localhost"] {
            assert!(default_src.iter().any(|s| s == required), "default-src missing {required}: {default_src:?}");
        }
        let script_src = prod_csp.get("script-src").expect("script-src missing");
        for required in ["'self'", "tauri:", "http://tauri.localhost"] {
            assert!(script_src.iter().any(|s| s == required), "script-src missing {required}: {script_src:?}");
        }
        assert!(
            !script_src.iter().any(|s| s == "'unsafe-inline'" || s == "'unsafe-eval'"),
            "production script-src must forbid unsafe-inline/unsafe-eval: {script_src:?}"
        );
        let connect_src = prod_csp.get("connect-src").expect("connect-src missing");
        for required in ["'self'", "tauri:", "http://tauri.localhost", "ipc:", "http://ipc.localhost"] {
            assert!(connect_src.iter().any(|s| s == required), "connect-src missing {required}: {connect_src:?}");
        }
        let media_src = prod_csp.get("media-src").expect("media-src missing");
        for required in ["'self'", "tauri:", "http://tauri.localhost", "blob:"] {
            assert!(media_src.iter().any(|s| s == required), "media-src missing {required}: {media_src:?}");
        }
        let img_src = prod_csp.get("img-src").expect("img-src missing");
        for required in [
            "'self'",
            "tauri:",
            "http://tauri.localhost",
            "data:",
            "blob:",
            "https:",
            "http://127.0.0.1:*",
            "http://localhost:*",
            "http://[::1]:*",
        ] {
            assert!(img_src.iter().any(|s| s == required), "img-src missing {required}: {img_src:?}");
        }
        assert_eq!(prod_csp.get("object-src").map(Vec::as_slice), Some(&["'none'".to_string()][..]));
        assert_eq!(prod_csp.get("frame-src").map(Vec::as_slice), Some(&["'none'".to_string()][..]));
        assert_eq!(prod_csp.get("base-uri").map(Vec::as_slice), Some(&["'self'".to_string()][..]));
        assert_eq!(prod_csp.get("form-action").map(Vec::as_slice), Some(&["'self'".to_string()][..]));

        let dev_csp = parse_csp_map(
            cfg.app
                .security
                .dev_csp
                .as_ref()
                .expect("devCsp must be configured"),
        );
        let dev_connect = dev_csp.get("connect-src").expect("dev connect-src missing");
        for required in [
            "ipc:",
            "http://ipc.localhost",
            "ws://localhost:1420",
            "ws://localhost:1421",
            "http://localhost:1420",
        ] {
            assert!(dev_connect.iter().any(|s| s == required), "dev connect-src missing {required}: {dev_connect:?}");
        }

        assert_eq!(cfg.bundle.license.as_deref(), Some("GPL-3.0-only"));
        let resources = cfg
            .bundle
            .resources
            .as_ref()
            .expect("bundle.resources must include legal/third-party notices");
        let map = match resources {
            BundleResources::Map(m) => m,
            other => panic!("expected map-form bundle.resources, got {other:?}"),
        };
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        for required_dest in ["THIRD_PARTY_NOTICES.md", "LEGAL.md", "LICENSE-GPL"] {
            assert!(
                map.values().any(|dest| dest == required_dest),
                "missing bundled resource destination {required_dest}"
            );
        }
        for (src_rel, dest_rel) in map {
            let abs = manifest_dir.join(src_rel);
            assert!(
                abs.is_file(),
                "bundled resource {src_rel} -> {dest_rel} missing on disk: {}",
                abs.display()
            );
            assert!(
                std::fs::metadata(&abs).unwrap().len() > 100,
                "bundled resource {src_rel} unexpectedly empty: {}",
                abs.display()
            );
        }

        assert!(!cfg.bundle.icon.is_empty(), "bundle.icon must not be empty");
        for icon_rel in &cfg.bundle.icon {
            let abs = manifest_dir.join(icon_rel);
            assert!(abs.is_file(), "bundled icon missing on disk: {}", abs.display());
        }

        let nsis = cfg
            .bundle
            .windows
            .nsis
            .as_ref()
            .expect("Windows NSIS localization and installMode must be configured");
        assert_eq!(
            nsis.install_mode,
            tauri::utils::config::NSISInstallerMode::CurrentUser,
            "Windows NSIS installer must default to per-user install without UAC prompt"
        );
        let langs = nsis
            .languages
            .as_ref()
            .expect("Windows NSIS languages must be configured");
        for expected_lang in [
            "English",
            "SimpChinese",
            "TradChinese",
            "German",
            "Spanish",
            "PortugueseBR",
            "Russian",
            "Korean",
            "Arabic",
            "Vietnamese",
            "Turkish",
            "Swedish",
        ] {
            assert!(
                langs.iter().any(|l| l == expected_lang),
                "NSIS languages missing {expected_lang}: {langs:?}"
            );
        }
        assert!(
            !langs.iter().any(|l| l == "Thai"),
            "NSIS languages must omit Thai (unsupported by tauri-bundler): {langs:?}"
        );
    }
}
