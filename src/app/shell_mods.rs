//! VERA's Mods page (`ui::mods_shell`), opened by the Mods button of Options:
//! lists what is in the `Mods` folder, and provides buttons to switch mods,
//! open/export/rename/delete/pin them, check files, or create a new mod.

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::{
    MainMenuOwner, ModFilesBox, ShellMessageBoxPurpose,
};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{ShellLayout, mods_layout_for};
use crate::app::input::state::MatchInputState;
use crate::app::mod_files::{Against, Checked, PageCheck, Step};
use crate::app::mods::Mods;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::audio::sfx::SfxPlayer;
use crate::i18n::{tr, tr_fill};
use crate::render::gpu::GpuContext;
use crate::ui::mods_shell::{self, ModsLayout};
use crate::ui::movies_credits_shell::{
    family_list_node, family_list_selected, find_family_list, set_family_list,
};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::modal::ShellBox;
use crate::util::config::GameConfig;
use crate::util::time::Instant;

/// Host effect requested by the Mods page.
#[derive(Clone, Copy)]
pub enum ModsAction {
    /// Slide the Mods page out, close it, and reopen launcher Options.
    BackToOptions,
    /// Slide the Mods page out and open Get Mods.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    GetMods,
}

pub(super) fn installed_mods(game_config: Option<&GameConfig>) -> Vec<crate::app::mods::Listed> {
    game_config
        .map(|config| crate::app::mods::installed(&config.paths))
        .unwrap_or_default()
}

/// The rows of the Mods page: in Multi-Mod Mode with what its warning needs.
fn page_mods(game_config: Option<&GameConfig>, multi_mod: bool) -> Vec<crate::app::mods::Listed> {
    match game_config {
        Some(config) if multi_mod => crate::app::mods::installed_for_multi(&config.paths),
        _ => installed_mods(game_config),
    }
}

/// Open the Mods page with what `Mods` holds now and the in-use row selected,
/// or the mod Get Mods has just added.
pub fn open_mods_page(
    game_config: Option<&GameConfig>,
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
) {
    open_mods_page_for(
        game_config,
        gpu,
        chrome,
        main_menu,
        mods,
        dialogs,
        shell_layout,
        false,
    );
}

/// Open the Mods page for single-mod (`false`) or experimental Multi-Mod Mode (`true`).
#[allow(clippy::too_many_arguments, reason = "matches open_mods_page")]
pub fn open_mods_page_for(
    game_config: Option<&GameConfig>,
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    multi_mod: bool,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    let installed = page_mods(game_config, multi_mod);
    if multi_mod {
        mods.open_multi_draft(&installed);
        let draft = mods.multi_draft().unwrap_or_default();
        let rows = crate::app::mods::ordered_rows_for_multi(&installed, draft);
        mods.set_page(Some(rows));
    } else {
        mods.clear_multi_draft();
        mods.set_page(Some(installed));
    }
    super::shell_movies_credits::show_shell_page(chrome, dialogs, ShellRoute::Mods, mods_shell::DIALOG);
    mods_sync(gpu, mods, dialogs, shell_layout);
    if let Some(folder) = mods.library_mut().take_added() {
        select_installed_mod(game_config, false, mods, dialogs, &folder);
    }
}

/// The row the page's list has selected.
pub fn mods_selected(controller: &DialogController) -> Option<usize> {
    family_list_selected(controller, mods_shell::DIALOG)
}

/// Refresh the Mods list when returning to the window or after installing/
/// renaming/deleting a mod while on the Mods page.
pub fn refresh_mods_page(
    game_config: Option<&GameConfig>,
    on_mods_page: bool,
    mods: &mut Mods,
    dialogs: &mut DialogController,
) {
    if !on_mods_page {
        return;
    }
    let installed = page_mods(game_config, mods.multi_draft().is_some());
    let rows = if let Some(draft) = mods.multi_draft().map(<[String]>::to_vec) {
        let kept: Vec<String> = draft
            .into_iter()
            .filter(|wanted| {
                installed.iter().any(|row| {
                    row.folder
                        .as_deref()
                        .is_some_and(|f| f.eq_ignore_ascii_case(wanted))
                })
            })
            .collect();
        mods.set_multi_draft(kept.clone());
        crate::app::mods::ordered_rows_for_multi(&installed, &kept)
    } else {
        installed
    };
    let selected = mods_selected(dialogs);
    let Some(page) = mods.page_mut() else {
        return;
    };
    if *page == rows {
        return;
    }
    let picked = selected
        .and_then(|row| page.get(row))
        .map(|row| row.folder.clone());
    let selected = picked.and_then(|folder| rows.iter().position(|row| row.folder == folder));
    *page = rows;
    update_mods_list(mods, dialogs, selected, false);
}

fn update_mods_list(
    mods: &Mods,
    dialogs: &mut DialogController,
    selected: Option<usize>,
    reveal: bool,
) {
    if let Some(rows) = mods.page().map(<[_]>::len) {
        update_list(dialogs, mods_shell::DIALOG, rows, selected, reveal);
    }
}

/// The list of `dialog` now has `rows`, with `selected` picked: in sight when
/// `reveal`, else the list stays where it is.
pub(super) fn update_list(
    dialogs: &mut DialogController,
    dialog: DialogResourceId,
    rows: usize,
    selected: Option<usize>,
    reveal: bool,
) {
    let Some(node) = find_family_list(dialogs, dialog) else {
        return;
    };
    let gui = dialogs.gui_mut();
    let current = gui.list_view(node).map_or(0, |view| view.top);
    set_family_list(gui, node, rows, selected, if reveal { 0 } else { current });
    match (reveal, selected) {
        (true, Some(row)) => {
            let _ = gui.ensure_row_visible(node, row);
        }
        (true, None) => {}
        (false, _) => {
            let last = gui.list_geometry(node).map_or(0, |list| list.max_top);
            if current > last {
                let _ = gui.set(
                    node,
                    vera20k_gui::Prop::Top,
                    vera20k_gui::Value::Int(last as i32),
                );
            }
        }
    }
}

fn multi_nodes() -> vera20k_gui::NodeSpec {
    mods_shell::nodes_for(true)
}

fn mods_sync(
    gpu: &GpuContext,
    mods: &Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
) -> ModsLayout {
    let multi_mod = mods.multi_draft().is_some();
    let layout = mods_layout_for(gpu, shell_layout.wide(), multi_mod);
    let in_use = mods.page().map(|rows| {
        let selected = if multi_mod {
            (!rows.is_empty()).then_some(0)
        } else {
            rows.iter().position(|row| mods.in_use(row))
        };
        (rows.len(), selected)
    });
    sync_list(
        dialogs,
        mods_shell::DIALOG,
        if multi_mod {
            multi_nodes
        } else {
            mods_shell::nodes
        },
        &layout,
        in_use,
    );
    layout
}

/// Bring `dialog` up at `layout`, with the list of its `rows`: their count
/// and the one a new list has picked.
pub(super) fn sync_list(
    dialogs: &mut DialogController,
    dialog: DialogResourceId,
    nodes: fn() -> vera20k_gui::NodeSpec,
    layout: &ModsLayout,
    rows: Option<(usize, Option<usize>)>,
) {
    dialogs.ensure_active(dialog);
    dialogs.set_scale(layout.page.scale);
    if let Some((rows, selected)) = rows {
        if let Some(root) = dialogs.root_in(dialog) {
            crate::ui::shell::page::ensure_built(dialogs.gui_mut(), root, nodes);
        }
        let built = find_family_list(dialogs, dialog).is_none();
        let list = (rows, selected, 0);
        let node = family_list_node(dialogs, dialog, layout.list, list);
        if let Some(node) = node {
            let id = vera20k_gui::Value::Int(mods_shell::LIST_ID);
            let gui = dialogs.gui_mut();
            crate::ui::shell::page::set_if_changed(gui, node, vera20k_gui::Prop::Id, id);
        }
        if built && let (Some(node), Some(row)) = (node, selected) {
            let _ = dialogs.gui_mut().ensure_row_visible(node, row);
        }
    }
}

pub fn handle_mods_wheel(
    gpu: &GpuContext,
    mods: &Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lines: f32,
) {
    mods_sync(gpu, mods, dialogs, shell_layout);
    wheel_list(dialogs, mods_shell::DIALOG, lines);
}

/// The wheel anywhere on `dialog` moves its list.
pub(super) fn wheel_list(dialogs: &mut DialogController, dialog: DialogResourceId, lines: f32) {
    let Some(node) = find_family_list(dialogs, dialog) else {
        return;
    };
    let now = dialogs.now();
    let gui = dialogs.gui_mut();
    let _ = gui.set(
        node,
        vera20k_gui::Prop::WheelStep,
        vera20k_gui::Value::Int(1),
    );
    gui.wheel_list(node, (lines * 3.0) as i32, now);
    gui.drain_events();
}

/// Handle one pointer message on the Mods page; returns an action when Back is
/// activated.
#[must_use]
pub fn handle_mods_mouse(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &RetailOptionsProfile,
    on_mods_page: bool,
    down: Option<bool>,
) -> Option<ModsAction> {
    let layout = mods_sync(&renderer.gpu, mods, dialogs, shell_layout);
    let multi_mod = mods.multi_draft().is_some();
    let selected = mods_selected(dialogs);
    let picked_row = selected.and_then(|idx| mods.page().and_then(|rows| rows.get(idx)));
    let picked_folder_str = picked_row.and_then(|r| r.folder.as_deref());
    let multi_pos = picked_folder_str.and_then(|f| mods.multi_order_of(f));
    let multi_len = mods.multi_draft().map_or(0, <[String]>::len);
    #[cfg(target_os = "android")]
    let (picked, naming) = (
        picked_folder(mods, dialogs).is_some(),
        mods.name_dialog().is_some(),
    );
    let enabled = [
        (
            mods_shell::USE,
            if multi_mod {
                mods.multi_has_changes()
            } else {
                mods.switch_to(selected).is_some()
            },
        ),
        (mods_shell::CHECK, mods.picked_is_mod(selected)),
        (
            mods_shell::MULTI_TOGGLE,
            multi_mod
                && picked_row.is_some_and(|r| {
                    r.folder.is_some() && (multi_pos.is_some() || r.needs.is_none())
                }),
        ),
        (
            mods_shell::MULTI_UP,
            multi_mod && multi_pos.is_some_and(|pos| pos > 0),
        ),
        (
            mods_shell::MULTI_DOWN,
            multi_mod && multi_pos.is_some_and(|pos| pos + 1 < multi_len),
        ),
        #[cfg(target_os = "android")]
        (mods_shell::RENAME, picked),
        #[cfg(target_os = "android")]
        (mods_shell::DELETE, picked),
        #[cfg(target_os = "android")]
        (mods_shell::OPEN_FOLDER, picked),
        #[cfg(target_os = "android")]
        (mods_shell::PIN, picked),
        #[cfg(target_os = "android")]
        (mods_shell::NAME_OK, naming),
        #[cfg(target_os = "android")]
        (mods_shell::NAME_CLOSE, naming),
    ];
    #[cfg(target_os = "android")]
    let names = name_dialog_parts(&renderer.gpu, shell_art);
    let rect_of = |id| {
        #[cfg(target_os = "android")]
        if let Some(rect) = names.rect_of(id) {
            return Some(rect);
        }
        layout.rect_of(id)
    };
    let nodes = || mods_shell::nodes_for(multi_mod);
    let mut sounds = UiSounds::default();
    let pressed = super::shell_main_menu::screen_page_pointer(
        chrome,
        dialogs,
        input,
        &mut sounds,
        mods_shell::DIALOG,
        nodes,
        rect_of,
        &enabled,
        down,
    );
    play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
    match pressed {
        #[cfg(target_os = "android")]
        Some(id)
            if mods.name_dialog().is_some()
                && id != mods_shell::NAME_OK
                && id != mods_shell::NAME_CLOSE => {}
        Some(mods_shell::USE) if multi_mod => use_multi_mod_draft(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            settings,
        ),
        Some(mods_shell::USE) => use_picked_mod(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            settings,
        ),
        Some(mods_shell::MULTI_TOGGLE) if multi_mod => {
            if let Some(folder) = picked_folder_str.map(str::to_owned) {
                mods.multi_toggle(&folder);
                reorder_multi_rows(mods, dialogs, Some(&folder));
            }
        }
        Some(mods_shell::MULTI_UP) if multi_mod => {
            if let Some(folder) = picked_folder_str.map(str::to_owned)
                && mods.multi_move(&folder, -1)
            {
                reorder_multi_rows(mods, dialogs, Some(&folder));
            }
        }
        Some(mods_shell::MULTI_DOWN) if multi_mod => {
            if let Some(folder) = picked_folder_str.map(str::to_owned)
                && mods.multi_move(&folder, 1)
            {
                reorder_multi_rows(mods, dialogs, Some(&folder));
            }
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        Some(mods_shell::GET) => return Some(ModsAction::GetMods),
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        Some(mods_shell::ADD) if !multi_mod => {
            let selected = mods_selected(dialogs).and_then(|row| {
                mods.page()
                    .and_then(|rows| rows.get(row))
                    .and_then(|listed| listed.folder.clone())
            });
            match selected {
                Some(folder) => ask_add_or_append(
                    &platform.window,
                    renderer,
                    shell_art,
                    main_menu,
                    dialogs,
                    process_assets,
                    settings,
                    folder,
                ),
                None => super::shell_mod_import::open_add_mod(
                    &platform.window,
                    renderer,
                    shell_art,
                    main_menu,
                    dialogs,
                    process_assets,
                    settings,
                ),
            }
        }
        #[cfg(target_os = "android")]
        Some(mods_shell::NAME_OK) => answer_name_dialog(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            settings,
            on_mods_page,
            true,
        ),
        #[cfg(target_os = "android")]
        Some(mods_shell::NAME_CLOSE) => answer_name_dialog(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            settings,
            on_mods_page,
            false,
        ),
        #[cfg(target_os = "android")]
        Some(mods_shell::RENAME) => {
            if let Some(folder) = picked_folder(mods, dialogs) {
                open_name_dialog(mods, dialogs, crate::app::mods::NameDialog::Rename(folder));
            }
        }
        #[cfg(target_os = "android")]
        Some(mods_shell::DELETE) => ask_delete_picked_mod(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            settings,
        ),
        #[cfg(target_os = "android")]
        Some(mods_shell::PIN) => pin_picked_mod(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            settings,
        ),
        #[cfg(target_os = "android")]
        Some(mods_shell::OPEN_FOLDER) => ask_export_picked_mod(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            settings,
        ),
        #[cfg(not(target_os = "android"))]
        Some(mods_shell::OPEN_FOLDER) => open_mods_folder(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            settings,
        ),
        Some(mods_shell::CHECK) => check_picked_mod(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            settings,
        ),
        #[cfg(target_os = "android")]
        Some(mods_shell::NEW) => open_name_dialog(mods, dialogs, crate::app::mods::NameDialog::New),
        #[cfg(not(target_os = "android"))]
        Some(mods_shell::NEW) => make_new_mod(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            settings,
            on_mods_page,
            &tr("VERA:ModNewFolder"),
        ),
        Some(mods_shell::BACK) => return Some(ModsAction::BackToOptions),
        _ => {}
    }
    None
}

#[cfg(target_os = "android")]
fn picked_folder(mods: &Mods, dialogs: &DialogController) -> Option<String> {
    let selected = mods_selected(dialogs)?;
    mods.page()?.get(selected)?.folder.clone()
}

#[cfg(target_os = "android")]
fn mods_notice(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    text: String,
) {
    if main_menu.shell_message_box().is_some() {
        super::shell_main_menu::close_shell_message_box_from_controller(main_menu, dialogs);
    }
    let ok = strings.label("TXT_OK", "OK");
    super::shell_main_menu::open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        ShellBox::readable_notice(text, ok),
        ShellMessageBoxPurpose::ModNotice,
    );
}

#[cfg(target_os = "android")]
fn ask_delete_picked_mod(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
) {
    let Some(folder) = picked_folder(mods, dialogs) else {
        return;
    };
    open_mods_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        tr("VERA:ModDeleteConfirm"),
        tr("VERA:ModDelete"),
        tr("VERA:Cancel"),
        ShellMessageBoxPurpose::ModDelete(folder),
    );
}

#[cfg(target_os = "android")]
pub fn answer_mod_delete(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    on_mods_page: bool,
    folder: &str,
    delete: bool,
) {
    platform.window.request_redraw();
    if !delete {
        return;
    }
    let Some(game_config) = config.game_config() else {
        return;
    };
    let dir = game_config.paths.mods_dir().join(folder);
    let id = crate::app::mods::mod_id(&dir).unwrap_or_default();
    let text = match std::fs::remove_dir_all(&dir) {
        Ok(()) => {
            log::info!("Mods: deleted {}", dir.display());
            if !crate::util::mod_actions::forget(folder, &id) {
                log::warn!("Mods: the shortcuts of {folder} were not dropped");
            }
            if game_config.paths.mod_name() == Some(folder) {
                let _ = keep_mod_choice(
                    platform,
                    config,
                    renderer,
                    shell_art,
                    main_menu,
                    mods,
                    dialogs,
                    process_assets,
                    strings,
                    options_profile,
                    None,
                );
            }
            tr_fill("VERA:ModDeleted", &[("mod", &folder)])
        }
        Err(error) => {
            log::warn!("Mods: could not delete {}: {error}", dir.display());
            tr("VERA:ModActionFailed")
        }
    };
    refresh_mods_page(config.game_config(), on_mods_page, mods, dialogs);
    mods_notice(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        text,
    );
}

#[cfg(target_os = "android")]
fn ask_export_picked_mod(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
) {
    let Some(folder) = picked_folder(mods, dialogs) else {
        return;
    };
    let title = tr_fill("VERA:ModExportChoice", &[("mod", &folder)]);
    let shell_box = ShellBox::message(
        title,
        tr("VERA:ModExportZip"),
        tr("VERA:Cancel"),
        tr("VERA:ModExportFolder"),
    );
    let shell_box = crate::app::shell_mod_import::choice_box(shell_box);
    super::shell_main_menu::open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        shell_box,
        ShellMessageBoxPurpose::ModExportChoice(folder),
    );
}

#[cfg(target_os = "android")]
pub fn answer_mod_export(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    folder: &str,
    zip: bool,
) {
    let done = tr_fill("VERA:ModExported", &[("mod", &folder)]);
    let failed = tr("VERA:ModActionFailed");
    let opened = if zip {
        let progress = tr_fill("VERA:ModExporting", &[("mod", &folder)]);
        crate::util::mod_actions::export_zip(folder, &done, &failed, &progress)
    } else {
        crate::util::mod_actions::export(folder, &done, &failed)
    };
    if !opened {
        log::warn!("Mods: no file manager to export {folder}");
        mods_notice(
            window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            failed,
        );
    }
}

#[cfg(target_os = "android")]
fn pin_picked_mod(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) {
    let Some(folder) = picked_folder(mods, dialogs) else {
        return;
    };
    let id = config
        .game_config()
        .and_then(|config| crate::app::mods::ensure_mod_id(&config.paths.mods_dir().join(&folder)))
        .unwrap_or_default();
    if !crate::util::mod_actions::pin(&folder, &id) {
        log::warn!("Mods: the launcher took no shortcut for {folder}");
        mods_notice(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            tr("VERA:ModActionFailed"),
        );
    }
}

/// Open Mods Folder; if no file manager starts, display where the folder is.
pub fn open_mods_folder(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) {
    let opened = config
        .game_config()
        .map(|config| crate::app::mods::open_folder(&config.paths));
    if let Some(Err(folder)) = opened {
        show_folder_is_here(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            &folder,
        );
    }
}

pub(super) fn open_mods_box(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    text: String,
    confirm: String,
    cancel: String,
    purpose: ShellMessageBoxPurpose,
) {
    if main_menu.shell_message_box().is_some() {
        super::shell_main_menu::close_shell_message_box_from_controller(main_menu, dialogs);
    }
    let shell_box = ShellBox::message(text, confirm, cancel, String::new());
    super::shell_main_menu::open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        shell_box,
        purpose,
    );
}

fn open_mod_files_found(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    text: String,
) {
    let ok = strings.label("TXT_OK", "OK");
    let purpose = ShellMessageBoxPurpose::ModFiles(ModFilesBox::Found);
    open_mods_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        text,
        ok,
        String::new(),
        purpose,
    );
}

fn show_folder_is_here(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    folder: &std::path::Path,
) {
    let text = tr_fill("VERA:ModsFolderIsHere", &[("folder", &folder.display())]);
    super::shell_main_menu::open_shell_notice(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        text,
    );
}

fn check_picked_mod(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) {
    let selected = mods_selected(dialogs);
    let picked = config
        .game_config()
        .and_then(|config| mods.picked_mod(&config.paths, selected));
    let Some((title, dir)) = picked else {
        return;
    };
    let started = dir
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
        .and_then(|dir| crate::app::mod_files::start(title.clone(), dir));
    match started {
        Ok(check) => {
            mods.set_files_check(Some(check));
            let text = tr_fill("VERA:ModChecking", &[("mod", &title)]);
            let purpose = ShellMessageBoxPurpose::ModFiles(ModFilesBox::Reading);
            open_mods_box(
                &platform.window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                options_profile,
                text,
                tr("VERA:Cancel"),
                String::new(),
                purpose,
            );
        }
        Err(error) => {
            log::warn!("Mods: {title}'s files cannot be read: {error}");
            open_mod_files_found(
                &platform.window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                strings,
                options_profile,
                tr_fill("VERA:ModFilesNotRead", &[("mod", &title)]),
            );
        }
    }
}

pub fn poll_mod_files(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) -> Option<Instant> {
    use std::sync::mpsc::TryRecvError;
    const LOOK_AGAIN: crate::util::time::Duration =
        crate::util::time::Duration::from_millis(100);
    let check = mods.take_files_check()?;
    let Step::Reading { result, .. } = &check.step else {
        mods.set_files_check(Some(check));
        return None;
    };
    let checked = match result.try_recv() {
        Err(TryRecvError::Empty) => {
            mods.set_files_check(Some(check));
            return Some(Instant::now() + LOOK_AGAIN);
        }
        Ok(Ok(checked)) => Some(checked),
        Ok(Err(error)) => {
            log::warn!("Mods: {} could not be read: {error}", check.dir.display());
            None
        }
        Err(TryRecvError::Disconnected) => None,
    };
    let PageCheck { title, dir, .. } = check;
    let Some(Checked { found, against }) = checked else {
        open_mod_files_found(
            window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            tr_fill("VERA:ModFilesNotRead", &[("mod", &title)]),
        );
        return None;
    };
    let (count, code) = (found.len(), found.code());
    let found_text = |key| tr_fill(key, &[("mod", &title), ("count", &count), ("code", &code)]);
    let (text, offer) = match &against {
        Against::Same => (found_text("VERA:ModFilesSame"), None),
        Against::NoList => (found_text("VERA:ModFilesNoList"), Some("VERA:ModFilesMake")),
        Against::BadList => (
            found_text("VERA:ModFilesListBad"),
            Some("VERA:ModFilesMake"),
        ),
        Against::Differs(differences) => (
            tr_fill(
                "VERA:ModFilesDiffer",
                &[
                    ("mod", &title),
                    ("changed", &differences.changed.len()),
                    ("missing", &differences.missing.len()),
                    ("extra", &differences.extra.len()),
                    ("code", &code),
                ],
            ),
            Some("VERA:ModFilesUpdate"),
        ),
    };
    match offer {
        None => open_mod_files_found(
            window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            text,
        ),
        Some(write_key) => {
            mods.set_files_check(Some(PageCheck {
                title,
                dir,
                step: Step::Offered(found),
            }));
            let purpose = ShellMessageBoxPurpose::ModFiles(ModFilesBox::Offer);
            open_mods_box(
                window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                options_profile,
                text,
                tr(write_key),
                tr("VERA:Close"),
                purpose,
            );
        }
    }
    None
}

pub fn answer_mod_files(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    which: ModFilesBox,
    confirmed: bool,
) {
    let Some(check) = mods.take_files_check() else {
        return;
    };
    match (which, check.step) {
        (ModFilesBox::Reading, Step::Reading { stop, .. }) => {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        (ModFilesBox::Offer, Step::Offered(found)) if confirmed => {
            let text = match found.write(&check.dir) {
                Ok(list) => {
                    log::info!("Mods: wrote {}", list.display());
                    tr_fill(
                        "VERA:ModFilesMade",
                        &[
                            ("mod", &check.title),
                            ("count", &found.len()),
                            ("code", &found.code()),
                        ],
                    )
                }
                Err(error) => {
                    let list = check.dir.join(crate::app::mod_files::LIST_NAME);
                    log::warn!("Mods: could not write {}: {error}", list.display());
                    tr_fill("VERA:ModFilesNotMade", &[("file", &list.display())])
                }
            };
            open_mod_files_found(
                window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                strings,
                options_profile,
                text,
            );
        }
        _ => {}
    }
}

fn make_new_mod(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    on_mods_page: bool,
    name: &str,
) {
    let Some(game_config) = config.game_config() else {
        return;
    };
    let paths = &game_config.paths;
    let mods_dir = paths.mods_dir();
    crate::app::mods::prepare_folder(&mods_dir);
    let made = crate::assets::asset_manager::AssetManager::inspect_install(
        &paths.ra2_dir,
        process_assets.media_archive_mode(),
    )
    .map_err(std::io::Error::other)
    .and_then(|(original, _)| {
        crate::app::new_mod::make(&mods_dir, name, |file| original.get(file))
    });
    let made = match made {
        Ok(made) => made,
        Err(error) => {
            log::warn!("Mods: no new mod made in {}: {error}", mods_dir.display());
            super::shell_main_menu::open_shell_notice(
                &platform.window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                strings,
                options_profile,
                tr_fill("VERA:ModNotMade", &[("folder", &mods_dir.display())]),
            );
            return;
        }
    };
    log::info!(
        "Mods: made {} with {}",
        made.dir.display(),
        made.copied.join(", ")
    );
    #[cfg(target_os = "android")]
    let _ = crate::app::mods::ensure_mod_id(&made.dir);
    select_installed_mod(
        config.game_config(),
        on_mods_page,
        mods,
        dialogs,
        &made.folder,
    );
    let files = made.copied.join(", ");
    let text = tr_fill("VERA:ModMade", &[("mod", &made.folder), ("files", &files)]);
    #[cfg(target_os = "android")]
    mods_notice(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        text,
    );
    #[cfg(not(target_os = "android"))]
    let (open, close) = (tr("VERA:ModOpenItsFolder"), tr("VERA:Close"));
    #[cfg(not(target_os = "android"))]
    open_mods_box(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        text,
        open,
        close,
        ShellMessageBoxPurpose::ModMade(made.dir),
    );
}

#[cfg(target_os = "android")]
fn open_name_dialog(
    mods: &mut Mods,
    dialogs: &mut DialogController,
    dialog: crate::app::mods::NameDialog,
) {
    use vera20k_gui::{Prop, Value};
    let text = match &dialog {
        crate::app::mods::NameDialog::New => String::new(),
        crate::app::mods::NameDialog::Rename(folder) => folder.clone(),
    };
    mods.set_name_dialog(Some(dialog));
    let Some(nodes) = name_dialog_nodes(dialogs) else {
        return;
    };
    let gui = dialogs.gui_mut();
    let _ = gui.set(nodes.edit, Prop::Visible, Value::Bool(true));
    let _ = gui.set(nodes.edit, Prop::Text, Value::Text(text));
    let _ = gui.set_focus(Some(nodes.edit));
}

#[cfg(target_os = "android")]
fn name_dialog_parts(gpu: &GpuContext, shell_art: &ShellArt) -> mods_shell::NameDialogRects {
    let template = ShellBox::message(" ".into(), " ".into(), " ".into(), String::new());
    let parts = crate::app::frontend::shell_layout::shell_box_parts(gpu, &template);
    let aspect = shell_art
        .skirmish_chrome()
        .and_then(|atlas| atlas.ra2_dialog_background)
        .map(|art| art.pixel_size[1] / art.pixel_size[0]);
    mods_shell::NameDialogRects::new(
        parts.dialog,
        parts.body,
        parts.button(0),
        parts.button(1),
        aspect,
    )
}

#[cfg(target_os = "android")]
pub fn sync_name_dialog(
    gpu: &GpuContext,
    shell_art: &ShellArt,
    mods: &Mods,
    dialogs: &mut DialogController,
) {
    use vera20k_gui::{Prop, Value};
    let open = mods.name_dialog().is_some();
    let parts = name_dialog_parts(gpu, shell_art);
    let Some(nodes) = name_dialog_nodes(dialogs) else {
        return;
    };
    let off_screen =
        crate::ui::shell::geom::RectPx::new(-4096, -4096, parts.ok.w.max(1), parts.ok.h.max(1));
    let gui = dialogs.gui_mut();
    for (node, rect) in [
        (nodes.edit, off_screen),
        (nodes.ok, parts.ok),
        (nodes.close, parts.close),
    ] {
        let _ = gui.set(node, Prop::Visible, Value::Bool(open));
        let _ = gui.set(node, Prop::Rect, Value::Rect(rect));
    }
    let _ = gui.set(nodes.ok, Prop::Enabled, Value::Bool(open));
    let _ = gui.set(nodes.close, Prop::Enabled, Value::Bool(open));
}

#[cfg(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
))]
fn ask_add_or_append(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    folder: String,
) {
    let title = tr_fill("VERA:ModAddChoice", &[("mod", &folder)]);
    let shell_box = ShellBox::message(
        title,
        tr("VERA:ModAddCreate"),
        tr("VERA:Cancel"),
        tr_fill("VERA:ModAppendTo", &[("mod", &folder)]),
    );
    let shell_box = crate::app::shell_mod_import::choice_box(shell_box);
    let purpose = ShellMessageBoxPurpose::ModAddChoice(folder);
    super::shell_main_menu::open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        shell_box,
        purpose,
    );
}

#[cfg(target_os = "android")]
pub fn name_dialog_key(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    on_mods_page: bool,
    event: &winit::event::KeyEvent,
) {
    if !event.state.is_pressed() {
        return;
    }
    let winit::keyboard::PhysicalKey::Code(code) = event.physical_key else {
        return;
    };
    name_dialog_input(
        platform,
        config,
        renderer,
        shell_art,
        main_menu,
        mods,
        dialogs,
        process_assets,
        strings,
        settings,
        on_mods_page,
        Some(code),
        event.text.as_deref(),
    );
}

#[cfg(target_os = "android")]
pub fn name_dialog_input(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    on_mods_page: bool,
    code: Option<winit::keyboard::KeyCode>,
    text: Option<&str>,
) {
    use winit::keyboard::KeyCode;
    match code {
        Some(KeyCode::Enter | KeyCode::NumpadEnter) => {
            return answer_name_dialog(
                platform,
                config,
                renderer,
                shell_art,
                main_menu,
                mods,
                dialogs,
                process_assets,
                strings,
                settings,
                on_mods_page,
                true,
            );
        }
        Some(KeyCode::Escape) => {
            return answer_name_dialog(
                platform,
                config,
                renderer,
                shell_art,
                main_menu,
                mods,
                dialogs,
                process_assets,
                strings,
                settings,
                on_mods_page,
                false,
            );
        }
        _ => {}
    }
    let shift = platform.modifiers.live().shift_key();
    for input in crate::ui::shell::controller::gui_inputs(code, shift, text) {
        dialogs.on_input(input);
    }
    platform.window.request_redraw();
}

#[cfg(target_os = "android")]
pub fn answer_name_dialog(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    on_mods_page: bool,
    ok: bool,
) {
    use vera20k_gui::{Prop, Value};
    let Some(dialog) = mods.take_name_dialog() else {
        return;
    };
    let nodes = name_dialog_nodes(dialogs);
    let text = nodes
        .and_then(|nodes| match dialogs.gui().get(nodes.edit, Prop::Text) {
            Ok(Some(Value::Text(text))) => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let _ = dialogs.gui_mut().set_focus(None);
    platform.window.request_redraw();
    if !ok {
        return;
    }
    match dialog {
        crate::app::mods::NameDialog::New => {
            let typed = text.trim();
            let name = if typed.is_empty() {
                tr("VERA:ModNewFolder")
            } else {
                typed.to_owned()
            };
            make_new_mod(
                platform,
                config,
                renderer,
                shell_art,
                main_menu,
                mods,
                dialogs,
                process_assets,
                strings,
                settings,
                on_mods_page,
                &name,
            );
        }
        crate::app::mods::NameDialog::Rename(from) => rename_mod(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            settings,
            on_mods_page,
            &from,
            &text,
        ),
    }
}

#[cfg(target_os = "android")]
fn rename_mod(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    on_mods_page: bool,
    from: &str,
    typed: &str,
) {
    let Some(game_config) = config.game_config() else {
        return;
    };
    let mods_dir = game_config.paths.mods_dir();
    let name = typed.trim();
    if name.is_empty() || name == from {
        return;
    }
    let from_dir = mods_dir.join(from);
    let taken = crate::util::case_insensitive_path::find(&mods_dir, name)
        .is_some_and(|found| found != from_dir);
    let renamed = if crate::app::new_mod::plain_name(name) != name || taken {
        Err(std::io::Error::other("not a free folder name"))
    } else {
        std::fs::rename(&from_dir, mods_dir.join(name))
    };
    if let Err(error) = renamed {
        log::warn!("Mods: could not rename {from} to {name}: {error}");
        mods_notice(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            tr("VERA:ModRenameFailed"),
        );
        return;
    }
    log::info!("Mods: renamed {from} to {name}");
    set_mod_name(&mods_dir.join(name), name);
    let _ = crate::util::mod_actions::forget(from, "");
    if game_config.paths.mod_name() == Some(from) {
        let _ = keep_mod_choice(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            options_profile,
            Some(name),
        );
    }
    select_installed_mod(config.game_config(), on_mods_page, mods, dialogs, name);
}

#[cfg(target_os = "android")]
pub fn draw_name_dialog_over(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    screen: &crate::ui::game_screen::GameScreen,
    mods: &Mods,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    input: &mut MatchInputState,
    match_presentation: &crate::app::presentation::state::MatchPresentationState,
    cursor_ctx: crate::app::frontend::shell_cursor::ShellCursorContext,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    use crate::app::frontend::shell_pass::{ShellComposition, TexturedDraw};
    use crate::render::shell_paint::{self, ModalButton, ModalDepths};
    use crate::render::shell_text::TextRect;
    use crate::ui::shell::geom::{RectPx, ShellAlign};
    let Some(dialog) = mods.name_dialog() else {
        return;
    };
    let Some(atlas) = shell_art.skirmish_chrome() else {
        return;
    };
    let scale = mods_layout(&renderer.gpu, shell_layout.wide()).page.scale;
    let parts = name_dialog_parts(&renderer.gpu, shell_art);
    let mut sprites = Vec::new();
    if let Some(art) = atlas.ra2_dialog_background {
        shell_paint::push_entry_sized(
            &mut sprites,
            art,
            parts.panel.x as f32,
            parts.panel.y as f32,
            [parts.panel.w as f32, parts.panel.h as f32],
            0.00070,
        );
    } else if let Some(white) = atlas.white_pixel {
        shell_paint::push_tinted_entry(
            &mut sprites,
            white,
            parts.panel,
            [0.03, 0.03, 0.04],
            0.00070,
        );
    }
    let frames = crate::app::frontend::skirmish_shell_render::type3_button_frames(atlas);
    let button = |rect| ModalButton {
        rect,
        pressed: false,
        enabled: true,
    };
    sprites.extend(shell_paint::paint_modal_sprites(
        None,
        frames,
        parts.panel,
        &[button(parts.ok), button(parts.close)],
        scale,
        ModalDepths {
            background: 0.00072,
            button: 0.00068,
            text: 0.00060,
        },
    ));
    let font = &renderer.bit_font;
    let enabled = shell_paint::SHELL_TEXT_RGB_ENABLED;
    let line = |text: &str, rect, align| {
        crate::render::shell_text::draw_in_rect_scaled(
            font,
            text,
            TextRect::of(rect),
            enabled,
            align,
            [0.0, 0.0],
            0.00060,
            scale.factor(),
        )
    };
    let body = parts.body;
    let line_h = (font.cell_height() * scale.factor()).round() as i32;
    let inset = (2.0 * scale.factor()).round() as i32;
    let field = RectPx::new(
        body.x,
        body.y + line_h + (line_h / 2).max(4),
        body.w,
        line_h + 2 * inset,
    );
    let mut text = Vec::new();
    let node = dialogs
        .root_in(mods_shell::DIALOG)
        .and_then(|root| find_child(dialogs.gui(), root, mods_shell::NAME_EDIT));
    let edit_state = node
        .and_then(|node| dialogs.gui().edit_state(node))
        .unwrap_or_default();
    let caret = node.is_some_and(|node| dialogs.caret_visible(node));
    crate::app::frontend::skirmish_shell_render::push_new_edit(
        &mut sprites,
        &mut text,
        atlas,
        font,
        &edit_state,
        None,
        field,
        caret,
        enabled,
        0.00060,
        0,
        scale,
    );
    let hint = match dialog {
        crate::app::mods::NameDialog::New => tr("VERA:ModNewNameHint"),
        crate::app::mods::NameDialog::Rename(_) => tr("VERA:ModRenameHint"),
    };
    text.push(line(
        &hint,
        RectPx::new(body.x, body.y, body.w, line_h),
        ShellAlign::NONE,
    ));
    let centred = ShellAlign::H_CENTER | ShellAlign::V_CENTER;
    text.push(line(&tr("TXT_OK"), parts.ok, centred));
    text.push(line(&tr("VERA:Close"), parts.close, centred));
    let draws = [TexturedDraw {
        texture: &atlas.texture,
        instances: sprites,
    }];
    let cursor = crate::app::frontend::shell_cursor::shell_cursor_sprite(
        platform,
        renderer,
        screen,
        input,
        match_presentation,
        cursor_ctx,
        true,
        shell_paint::CURSOR_DEPTH,
    );
    crate::app::frontend::shell_pass::encode_shell_pass_over_page(
        renderer,
        encoder,
        destination,
        "Mods Name Dialog",
        ShellComposition {
            draws: &draws,
            text: &text,
            cursor,
            effects: None,
            smooth_art: false,
        },
    );
}

pub fn select_installed_mod(
    game_config: Option<&GameConfig>,
    on_mods_page: bool,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    folder: &str,
) {
    refresh_mods_page(game_config, on_mods_page, mods, dialogs);
    let selected = mods
        .page()
        .and_then(|rows| rows.iter().position(|row| row.folder.as_deref() == Some(folder)));
    update_mods_list(mods, dialogs, selected, true);
}

pub fn answer_mod_made(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    dir: &std::path::Path,
    open: bool,
) {
    if open && !crate::app::web_link::open_folder(dir) {
        show_folder_is_here(
            window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            dir,
        );
    }
}

/// Close the Mods page, or Get Mods.
pub fn close_mods_page(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    mods.set_page(None);
    mods.clear_multi_draft();
    mods.library_mut().close();
    chrome.set_shell_route(ShellRoute::MainMenu);
}

fn reorder_multi_rows(
    mods: &mut Mods,
    dialogs: &mut DialogController,
    keep_folder: Option<&str>,
) {
    let Some(draft) = mods.multi_draft().map(<[String]>::to_vec) else {
        return;
    };
    let Some(current) = mods.page().map(<[crate::app::mods::Listed]>::to_vec) else {
        return;
    };
    let ordered = crate::app::mods::ordered_rows_for_multi(&current, &draft);
    let selected = keep_folder.and_then(|wanted| {
        ordered.iter().position(|row| {
            row.folder
                .as_deref()
                .is_some_and(|f| f.eq_ignore_ascii_case(wanted))
        })
    });
    mods.set_page(Some(ordered));
    update_mods_list(mods, dialogs, selected, true);
}

#[allow(clippy::too_many_arguments, reason = "matches use_picked_mod")]
fn use_multi_mod_draft(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) {
    let Some(draft) = mods.multi_draft().map(<[String]>::to_vec) else {
        return;
    };
    if !mods.multi_has_changes() {
        return;
    }
    let matches_active = {
        let active = mods.active_multi();
        draft.len() == active.len()
            && draft
                .iter()
                .zip(active.iter())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    };
    if matches_active {
        keep_multi_mod_choice(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            options_profile,
            &draft,
        );
        return;
    }
    let title = if draft.is_empty() {
        tr("VERA:ModRestartOriginal")
    } else {
        tr_fill(
            "VERA:ModRestartMulti",
            &[("count", &draft.len().to_string())],
        )
    };
    let (restart, cancel) = (tr("VERA:ModRestart"), tr("VERA:Cancel"));
    let purpose = ShellMessageBoxPurpose::MultiModRestart(draft);
    open_mods_box(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        title,
        restart,
        cancel,
        purpose,
    );
}

#[allow(clippy::too_many_arguments, reason = "matches keep_mod_choice")]
fn keep_multi_mod_choice(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    folders: &[String],
) -> bool {
    let kept = match config.game_config() {
        Some(config) => mods.keep_multi_choice(&config.paths, folders),
        None => Err(std::io::Error::other("no config was read")),
    };
    let Err(error) = kept else {
        return true;
    };
    log::warn!("Mods: the multi-mod order was not saved: {error}");
    let file = config
        .game_config()
        .map(|config| crate::util::config::profile_path(config.paths.settings_dir()))
        .or_else(crate::util::config::GameConfig::path)
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    super::shell_main_menu::open_shell_notice(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        tr_fill("VERA:ModChoiceNotSaved", &[("file", &file)]),
    );
    false
}

/// Apply the restart-for-multi-mod confirmation. Returns `true` when the caller
/// should run the graceful quit cascade (`confirm_quit`).
#[must_use]
#[allow(clippy::too_many_arguments, reason = "matches answer_mod_restart")]
pub fn answer_multi_mod_restart(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    exit: &mut crate::app::process_exit::ProcessExit,
    folders: Vec<String>,
    restart: bool,
) -> bool {
    if !restart {
        return false;
    }
    if keep_multi_mod_choice(
        platform,
        config,
        renderer,
        shell_art,
        main_menu,
        mods,
        dialogs,
        process_assets,
        strings,
        settings,
        &folders,
    ) {
        log::info!("Mods: restarting to use multi-mod stack {folders:?}");
        exit.ask_restart(crate::app::restart::Restart::Mod);
        close_mods_page(chrome, main_menu, mods, dialogs);
        return true;
    }
    false
}

fn use_picked_mod(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) {
    let selected = mods_selected(dialogs);
    let Some(row) = mods.switch_to(selected) else {
        return;
    };
    let folder = row.folder.clone();
    let title_str = row.title().into_owned();
    let already_in_use = mods.in_use(row);
    if already_in_use {
        keep_mod_choice(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            options_profile,
            folder.as_deref(),
        );
        return;
    }
    let title = match &folder {
        Some(_) => tr_fill("VERA:ModRestartUse", &[("mod", &title_str)]),
        None => tr("VERA:ModRestartOriginal"),
    };
    let (restart, cancel) = (tr("VERA:ModRestart"), tr("VERA:Cancel"));
    let purpose = ShellMessageBoxPurpose::ModRestart(folder);
    open_mods_box(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        title,
        restart,
        cancel,
        purpose,
    );
}

fn keep_mod_choice(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    folder: Option<&str>,
) -> bool {
    let kept = match config.game_config() {
        Some(config) => mods.keep_choice(&config.paths, folder),
        None => Err(std::io::Error::other("no config was read")),
    };
    let Err(error) = kept else {
        return true;
    };
    log::warn!("Mods: the choice was not saved: {error}");
    let file = config
        .game_config()
        .map(|config| crate::util::config::profile_path(config.paths.settings_dir()))
        .or_else(crate::util::config::GameConfig::path)
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    super::shell_main_menu::open_shell_notice(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        tr_fill("VERA:ModChoiceNotSaved", &[("file", &file)]),
    );
    false
}

/// Apply the restart-for-mod confirmation. Returns `true` when the caller
/// should run the graceful quit cascade (`confirm_quit`).
#[must_use]
pub fn answer_mod_restart(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    exit: &mut crate::app::process_exit::ProcessExit,
    folder: Option<String>,
    restart: bool,
) -> bool {
    if !restart {
        return false;
    }
    if keep_mod_choice(
        platform,
        config,
        renderer,
        shell_art,
        main_menu,
        mods,
        dialogs,
        process_assets,
        strings,
        settings,
        folder.as_deref(),
    ) {
        log::info!("Mods: restarting to use {folder:?}");
        exit.ask_restart(crate::app::restart::Restart::Mod);
        close_mods_page(chrome, main_menu, mods, dialogs);
        return true;
    }
    false
}

#[cfg(target_os = "android")]
#[derive(Clone, Copy)]
struct NameDialogNodes {
    edit: vera20k_gui::NodeId,
    ok: vera20k_gui::NodeId,
    close: vera20k_gui::NodeId,
}

#[cfg(target_os = "android")]
fn name_dialog_nodes(controller: &DialogController) -> Option<NameDialogNodes> {
    let gui = controller.gui();
    let root = controller.root_in(mods_shell::DIALOG)?;
    Some(NameDialogNodes {
        edit: find_child(gui, root, mods_shell::NAME_EDIT)?,
        ok: find_child(gui, root, mods_shell::NAME_OK)?,
        close: find_child(gui, root, mods_shell::NAME_CLOSE)?,
    })
}

#[cfg(target_os = "android")]
fn find_child(
    gui: &vera20k_gui::Gui,
    root: vera20k_gui::NodeId,
    id: u16,
) -> Option<vera20k_gui::NodeId> {
    gui.tree()
        .children(root)
        .ok()?
        .iter()
        .copied()
        .find(|node| gui.id_of(*node) == Some(id.into()))
}

#[cfg(target_os = "android")]
fn set_mod_name(dir: &std::path::Path, name: &str) {
    let file = dir.join("mod.ini");
    let Ok(text) = std::fs::read_to_string(&file) else {
        return;
    };
    let shown = |line: &str| {
        let line = line.trim_start();
        !line.starts_with(';') && line.to_ascii_lowercase().starts_with("name=")
    };
    if !text.lines().any(shown) {
        return;
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(text.len() + name.len());
    for line in text.lines() {
        if shown(line) {
            out.push_str("Name=");
            out.push_str(name);
        } else {
            out.push_str(line);
        }
        out.push_str(newline);
    }
    if let Err(error) = std::fs::write(&file, out) {
        log::warn!(
            "Mods: could not set the name in {}: {error}",
            file.display()
        );
    }
}
