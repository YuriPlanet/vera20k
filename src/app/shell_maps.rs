//! The menus' side of the maps ([`crate::app::maps::Maps`]): an open Choose
//! Map's Online Maps rows and download box, the stars, the rows a kept map
//! moves, and the map pictures that replace a shown preview. The maps change
//! through their owner; what a change means for the pages is applied here,
//! in the step that made it.

use std::path::PathBuf;

use anyhow::{Context, Result};

use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::maps::{CatalogRemap, Maps};
use crate::app::match_runtime::session::SessionMode;
use crate::app::shell_route::ShellRoute;
use crate::ui::coop_score_shell::CoopScorePage;
use crate::ui::game_screen::GameScreen;
use crate::ui::skirmish_shell::{
    ChooseMapPrompt, ChooseMapPromptKind, ChooseMapSelection, SkirmishShellState,
};
use crate::util::time::Instant;

/// Starts the library's reads on demand, then takes the
/// catalog and a finished download. An external launch (`online == false`)
/// reads no library.
pub fn poll(
    platform: &crate::app::PlatformState,
    config: &crate::app::config::Config,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &mut ShellArt,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    coop_score_page: Option<&mut CoopScorePage>,
    maps: &mut Maps,
    process_assets: &crate::app::process_assets::ProcessAssets,
    online: bool,
) -> Option<Instant> {
    let news = maps.poll_library(config, process_assets.manager(), online);
    if news.stars_moved {
        save_favorites(config, skirmish_shell, maps);
    }
    if news.refresh {
        refresh_choose_map(platform, renderer, chrome, skirmish_shell, maps);
    }
    // A download belongs to Choose Map's box: it stops when the chooser
    // goes, however it went.
    if skirmish_shell.choose_map_modal().is_none() {
        maps.cancel_download();
    }
    if let Some((sha256, result)) = maps.take_finished_download() {
        finish_download(
            platform,
            config,
            renderer,
            shell_art,
            chrome,
            skirmish_shell,
            runtime,
            coop_score_page,
            maps,
            process_assets,
            sha256,
            result,
        );
    }
    if maps.library().downloading() {
        // The download box's bar follows the bytes as they arrive.
        platform.window.request_redraw();
    }
    maps.library().next_poll(online)
}

/// Whether map pictures are drawn on the screen showing: only the menus draw
/// them, not a match, its loading or its score page.
pub fn menus_draw_pictures(screen: &GameScreen) -> bool {
    *screen == GameScreen::MainMenu
}

/// Takes a finished picture run and starts the next while the menus show.
/// A new picture replaces the black, or the map's own preview, on the screen
/// showing it.
pub fn poll_pictures(
    platform: &crate::app::PlatformState,
    shell_art: &mut ShellArt,
    screen: &GameScreen,
    maps: &mut Maps,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
) -> Option<Instant> {
    let menus_shown = menus_draw_pictures(screen);
    let (next, drawn) = maps.poll_pictures(platform, settings, menus_shown);
    if drawn {
        shell_art.map_picture_drawn();
        platform.window.request_redraw();
    }
    next
}

/// An open Choose Map shows the catalog's rows as they are now.
fn refresh_choose_map(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    maps: &Maps,
) {
    let layout = crate::app::frontend::shell_layout::choose_map_layout(
        renderer,
        chrome.screen(),
        chrome.shell_route(),
        skirmish_shell,
    );
    if let Some(modal) = skirmish_shell.choose_map_modal_mut() {
        modal.set_online_categories(maps.library().folders());
        modal.refresh(maps.modes(), maps.catalog().records(), &layout);
    }
    platform.window.request_redraw();
}

/// The library's rows join a rebuilt catalog (VeraX map hot reload); a star
/// that moved to a local row is kept.
#[cfg(feature = "verax")]
pub fn append_online_records(
    config: &crate::app::config::Config,
    skirmish_shell: &mut SkirmishShellState,
    maps: &mut Maps,
    process_assets: &crate::app::process_assets::ProcessAssets,
) {
    if maps.append_online_records(config, process_assets.manager()) {
        save_favorites(config, skirmish_shell, maps);
    }
}

/// Skirmish and online rooms share the library. LAN stays local, and the
/// chooser itself filters out rooms restricted to official maps.
pub fn listed_in_choose_map(shell_route: ShellRoute, session_mode: SessionMode) -> bool {
    crate::app::worker::THREADS
        && (shell_route == ShellRoute::Skirmish
            || (shell_route == ShellRoute::NetworkSetup && session_mode == SessionMode::Wol))
}

/// A local game never starts a library request just by opening Choose Map.
/// The existing online visit still preloads its catalog before entering a room.
pub fn library_requested(
    route: ShellRoute,
    shell: &SkirmishShellState,
    visiting_online: bool,
    external_launch: bool,
) -> bool {
    !external_launch
        && (visiting_online
            || (route == ShellRoute::Skirmish
                && shell
                    .choose_map_modal()
                    .is_some_and(|chooser| chooser.online_maps_selected())))
}

/// Star or unstar a map, and keep the stars for later runs. The library
/// owns the stars; an open Choose Map gets a fresh copy.
pub fn set_favorite(
    config: &crate::app::config::Config,
    skirmish_shell: &mut SkirmishShellState,
    maps: &mut Maps,
    key: String,
    starred: bool,
) {
    maps.set_favorite(key, starred);
    save_favorites(config, skirmish_shell, maps);
}

fn save_favorites(
    config: &crate::app::config::Config,
    skirmish_shell: &mut SkirmishShellState,
    maps: &Maps,
) {
    if let Some(modal) = skirmish_shell.choose_map_modal_mut() {
        modal.favorites = maps.library().favorites().clone();
    }
    maps.library().save_favorites(config);
}

/// Use Map on an Online row: ask to download it first. False for a map
/// already saved.
pub fn prompt_download(
    platform: &crate::app::PlatformState,
    skirmish_shell: &mut SkirmishShellState,
    maps: &Maps,
    selection: ChooseMapSelection,
) -> bool {
    let online = selection
        .record_index
        .is_some_and(|index| maps.online_map(index).is_some());
    if !online {
        return false;
    }
    set_prompt(
        platform,
        skirmish_shell,
        selection,
        ChooseMapPromptKind::Download,
    );
    true
}

/// Download in the box: fetch the map while the box waits.
pub fn start_download(
    platform: &crate::app::PlatformState,
    skirmish_shell: &mut SkirmishShellState,
    maps: &mut Maps,
    selection: ChooseMapSelection,
) {
    if let Some(kind) = maps.start_download(selection.record_index) {
        set_prompt(platform, skirmish_shell, selection, kind);
    }
}

fn set_prompt(
    platform: &crate::app::PlatformState,
    skirmish_shell: &mut SkirmishShellState,
    selection: ChooseMapSelection,
    kind: ChooseMapPromptKind,
) {
    if let Some(modal) = skirmish_shell.choose_map_modal_mut() {
        modal.message_box = Some(ChooseMapPrompt { selection, kind });
    }
    platform.window.request_redraw();
}

/// A download ended: keep the map and say so, or say it failed. The box
/// stays until the player answers it.
fn finish_download(
    platform: &crate::app::PlatformState,
    config: &crate::app::config::Config,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &mut ShellArt,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    coop_score_page: Option<&mut CoopScorePage>,
    maps: &mut Maps,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sha256: String,
    result: Result<Vec<u8>>,
) {
    // The box this download belongs to, unless the player closed it.
    let Some(prompt) = skirmish_shell
        .choose_map_modal()
        .as_ref()
        .and_then(|modal| modal.message_box)
        .filter(|prompt| prompt.kind == ChooseMapPromptKind::Downloading)
    else {
        return;
    };
    // Only one download can own this box. The row may have changed while the
    // bytes were in flight, for example after receiving the same map in a room.
    let result = result
        .map_err(|error| (ChooseMapPromptKind::DownloadFailed, error))
        .and_then(|bytes| {
            keep_download(
                platform,
                config,
                renderer,
                shell_art,
                chrome,
                skirmish_shell,
                runtime,
                coop_score_page,
                maps,
                process_assets,
                &sha256,
                &bytes,
            )
            .map_err(|error| (ChooseMapPromptKind::SaveFailed, error))
        });
    let mut selection = prompt.selection;
    let kind = match result {
        Ok(index) => {
            selection.record_index = Some(index);
            ChooseMapPromptKind::Downloaded
        }
        Err((kind, error)) => {
            log::warn!("Could not download the online map {sha256}: {error:#}");
            kind
        }
    };
    set_prompt(platform, skirmish_shell, selection, kind);
}

/// Select the actual kept file, including an existing copy with a different name.
fn keep_download(
    platform: &crate::app::PlatformState,
    config: &crate::app::config::Config,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &mut ShellArt,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    coop_score_page: Option<&mut CoopScorePage>,
    maps: &mut Maps,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sha256: &str,
    bytes: &[u8],
) -> Result<usize> {
    let map = maps
        .library()
        .map_by_sha256(sha256)
        .context("the map left the library")?;
    let file_name = map.file_name.clone();
    let name = map.name.clone();
    let (path, index) = keep_and_list(
        platform,
        config,
        renderer,
        shell_art,
        chrome,
        skirmish_shell,
        runtime,
        coop_score_page,
        maps,
        process_assets,
        &file_name,
        bytes,
    )?;
    log::info!("Downloaded the online map {name} as {}", path.display());
    Ok(index)
}

/// Keeps a downloaded or received map in VERA's Maps folder
/// ([`Maps::keep_map`]) and lists it in Choose Map: the library row for
/// these bytes becomes the kept file's row, and a file that no row names yet
/// gets one. Returns the kept file's path.
pub fn keep_map(
    platform: &crate::app::PlatformState,
    config: &crate::app::config::Config,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &mut ShellArt,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    coop_score_page: Option<&mut CoopScorePage>,
    maps: &mut Maps,
    process_assets: &crate::app::process_assets::ProcessAssets,
    host_file: &str,
    bytes: &[u8],
) -> Result<PathBuf> {
    keep_and_list(
        platform,
        config,
        renderer,
        shell_art,
        chrome,
        skirmish_shell,
        runtime,
        coop_score_page,
        maps,
        process_assets,
        host_file,
        bytes,
    )
    .map(|(path, _)| path)
}

fn keep_and_list(
    platform: &crate::app::PlatformState,
    config: &crate::app::config::Config,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &mut ShellArt,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    coop_score_page: Option<&mut CoopScorePage>,
    maps: &mut Maps,
    process_assets: &crate::app::process_assets::ProcessAssets,
    host_file: &str,
    bytes: &[u8],
) -> Result<(PathBuf, usize)> {
    let (ra2_dir, maps_dir) = config
        .game_config()
        .map(|config| {
            (
                config.paths.ra2_dir.clone(),
                config.paths.downloaded_maps_dir(),
            )
        })
        .context("no game folder")?;
    let kept = maps.keep_map(
        &maps_dir,
        &ra2_dir,
        process_assets.manager(),
        host_file,
        bytes,
    )?;
    // The box asking for these bytes, by the rows as they were.
    let prompted = kept.online.is_some_and(|index| {
        skirmish_shell
            .choose_map_modal()
            .as_ref()
            .and_then(|modal| modal.message_box)
            .is_some_and(|prompt| {
                prompt.selection.record_index == Some(index)
                    && matches!(
                        prompt.kind,
                        ChooseMapPromptKind::Download | ChooseMapPromptKind::Downloading
                    )
            })
    });
    if let Some(remap) = kept.remap {
        remap_catalog_rows(remap, runtime, coop_score_page, skirmish_shell);
    }
    if kept.online.is_some() {
        // The same slot now has local briefing/preview data, or subsequent
        // slots shifted. The enlarged preview shares this index-keyed texture.
        shell_art.clear_map_preview();
    }
    if kept.stars_moved {
        save_favorites(config, skirmish_shell, maps);
    }
    // A room transfer can supply the bytes while the player is confirming
    // the download or waiting for it. Both prompts can now use the local row.
    if prompted
        && let Some(prompt) = skirmish_shell
            .choose_map_modal_mut()
            .and_then(|modal| modal.message_box.as_mut())
    {
        prompt.kind = ChooseMapPromptKind::Downloaded;
        prompt.selection.record_index = Some(kept.index);
        maps.cancel_download();
    }
    refresh_choose_map(platform, renderer, chrome, skirmish_shell, maps);
    Ok((kept.path, kept.index))
}

/// An existing local row won over the Online row a keep removed: every
/// catalog row the menus hold moves with the catalog, all in this one step,
/// so no draw sees some moved and some not. The multiplayer scenario index,
/// the co-op page's next map, Skirmish's selected map, and Choose Map's
/// saved selection, rows, box and waiting Use Map.
fn remap_catalog_rows(
    remap: CatalogRemap,
    runtime: &mut MultiplayerShellRuntime,
    coop_score_page: Option<&mut CoopScorePage>,
    shell: &mut SkirmishShellState,
) {
    let row = |old: usize| remap.row(old);
    runtime.set_scenario_index(row(runtime.scenario_index()));
    if let Some(page) = coop_score_page {
        page.model.map_index = page.model.map_index.map(row);
    }
    shell.set_selected_map_idx(row(shell.selected_map_idx()));
    if let Some(modal) = shell.choose_map_modal_mut() {
        modal.saved_selection.record_index = modal.saved_selection.record_index.map(row);
        for index in &mut modal.filtered_record_indices {
            *index = row(*index);
        }
        if let Some(prompt) = modal.message_box.as_mut() {
            prompt.selection.record_index = prompt.selection.record_index.map(row);
        }
        // A Use Map waiting for the chooser's slide-out keeps its map.
        if let Some(selection) = modal.use_selection.as_mut() {
            selection.record_index = selection.record_index.map(row);
        }
    }
}

#[cfg(all(test, tests_app_frontend_pages))]
mod tests {
    use super::*;
    use crate::map::skirmish_scenarios::SkirmishScenarioSource;
    use crate::ui::skirmish_shell::{ChooseMapContext, ChooseMapModalState};

    #[test]
    fn skirmish_fetches_only_when_the_player_opens_online_maps() {
        use crate::ui::skirmish_shell::{ONLINE_MAPS_ROW, compute_choose_map_modal_layout};

        let mut shell = SkirmishShellState::default();
        let route = ShellRoute::Skirmish;
        let requested = |shell: &SkirmishShellState| library_requested(route, shell, false, false);
        assert!(!requested(&shell));
        let layout = compute_choose_map_modal_layout(800, 600);
        let mut chooser =
            ChooseMapModalState::open(ChooseMapContext::Skirmish, 0, None, &[], &[], &layout);
        if listed_in_choose_map(route, SessionMode::Skirmish) {
            chooser.add_online_maps_row();
        }
        shell.set_choose_map_modal(Some(chooser));
        assert!(!requested(&shell));
        let selected =
            shell
                .choose_map_modal_mut()
                .unwrap()
                .select_mode(ONLINE_MAPS_ROW, &[], &[], &layout);
        assert_eq!(selected, crate::app::worker::THREADS);
        assert_eq!(requested(&shell), selected);
        assert!(!library_requested(route, &shell, false, true));
        assert!(!library_requested(
            ShellRoute::NetworkSetup,
            &shell,
            false,
            false
        ));
        shell.set_choose_map_modal(None);
        assert!(!requested(&shell));
    }

    #[test]
    fn library_preloads_for_online_visits_and_stays_out_of_lan_and_external_launches() {
        let shell = SkirmishShellState::default();
        let route = ShellRoute::NetworkSetup;
        assert_eq!(
            listed_in_choose_map(route, SessionMode::Wol),
            crate::app::worker::THREADS
        );
        assert!(!listed_in_choose_map(route, SessionMode::Lan));
        assert!(!listed_in_choose_map(
            ShellRoute::MainMenu,
            SessionMode::Campaign
        ));
        assert!(library_requested(ShellRoute::WolLobby, &shell, true, false));
        assert!(!library_requested(route, &shell, true, true));
    }

    #[test]
    fn a_kept_map_that_replaces_its_online_row_moves_every_held_catalog_row() {
        let dir = crate::map::source::test_support::TestDirectory::new("catalog-remap");
        let map = "[Basic]\nName=Shore\nGameMode=standard\n[Map]\nTheater=TEMPERATE\n";
        dir.write("My Shore.mpr", map.as_bytes());
        let local = crate::map::scenario_sources::loose_map_record(
            &dir.path().join("My Shore.mpr"),
            "My Shore.mpr".into(),
            1,
            None,
        )
        .unwrap();
        let named = |name: &str| {
            let mut record = local.clone();
            record.file_name = name.into();
            record
        };
        // The library's row for the same bytes, behind the local copy.
        let mut online = named("Shore.map");
        online.source =
            SkirmishScenarioSource::Online(crate::util::sha256::sha256_hex(map.as_bytes()));
        let records = vec![
            named("Before.map"),
            local.clone(),
            named("Middle.map"),
            online,
            named("After.map"),
        ];
        let mut maps = Maps::new(
            crate::app::scenario_catalog::ScenarioCatalog::from_records(records),
            Vec::new(),
        );
        let kept = maps
            .keep_map(dir.path(), dir.path(), None, "Shore.map", map.as_bytes())
            .unwrap();
        assert_eq!((kept.index, kept.online), (1, Some(3)));
        let files: Vec<_> = maps
            .catalog()
            .records()
            .iter()
            .map(|record| record.file_name.as_str())
            .collect();
        assert_eq!(
            files,
            ["Before.map", "My Shore.mpr", "Middle.map", "After.map"]
        );

        let mut runtime = MultiplayerShellRuntime::initialize(
            0x0412_0003,
            &mut crate::app::process_assets::ProcessAssets::new(
                crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
                false,
            ),
            None,
            None,
            None,
            crate::app::frontend::skirmish_session::skirmish_global_defaults(
                &SkirmishShellState::default(),
            ),
        );
        runtime.set_scenario_index(4);
        let mut page = CoopScorePage {
            model: crate::ui::coop_score_shell::CoopScoreModel {
                rows: Vec::new(),
                time: String::new(),
                next_mission: String::new(),
                mode_label: String::new(),
                map_label: String::new(),
                description: String::new(),
                side: 0,
                map_index: Some(3),
                can_continue: true,
            },
            ui: Default::default(),
            victory: true,
            campaign_end: None,
        };
        let layout = crate::ui::skirmish_shell::compute_choose_map_modal_layout(800, 600);
        let mut chooser =
            ChooseMapModalState::open(ChooseMapContext::Skirmish, 1, Some(3), &[], &[], &layout);
        chooser.filtered_record_indices = vec![0, 2, 3, 4];
        let selection = |record_index| ChooseMapSelection {
            mode: 1.into(),
            record_index: Some(record_index),
        };
        chooser.message_box = Some(ChooseMapPrompt {
            selection: selection(3),
            kind: ChooseMapPromptKind::Downloading,
        });
        chooser.use_selection = Some(selection(4));
        let mut shell = SkirmishShellState::default();
        shell.set_selected_map_idx(4);
        shell.set_choose_map_modal(Some(chooser));

        remap_catalog_rows(
            kept.remap.expect("the Online row left"),
            &mut runtime,
            Some(&mut page),
            &mut shell,
        );
        // The Online row's holders follow the local row; the rows after it
        // move up one.
        assert_eq!(runtime.scenario_index(), 3);
        assert_eq!(page.model.map_index, Some(1));
        assert_eq!(shell.selected_map_idx(), 3);
        let chooser = shell.choose_map_modal().unwrap();
        assert_eq!(chooser.saved_selection.record_index, Some(1));
        assert_eq!(chooser.filtered_record_indices, [0, 2, 1, 3]);
        assert_eq!(
            chooser
                .message_box
                .map(|prompt| prompt.selection.record_index),
            Some(Some(1))
        );
        assert_eq!(
            chooser.use_selection.and_then(|chosen| chosen.record_index),
            Some(3)
        );
    }
}
