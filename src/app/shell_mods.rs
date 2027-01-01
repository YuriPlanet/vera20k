//! VERA's Mods page (`ui::mods_shell`), opened by the Mods button of Options:
//! lists what is in the `Mods` folder, and provides buttons to switch mods
//! and to open/export/rename/delete/pin them. A new mod is made here for Add
//! Mod's box (`app::shell_mod_import`).

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::{MainMenuOwner, ShellMessageBoxPurpose};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{ShellLayout, mods_layout};
use crate::app::input::state::MatchInputState;
use crate::app::mod_library::{Place, Removal};
use crate::app::mods::{Listed, Mods, NameDialog};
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

/// Host effect requested by the Mods page.
#[derive(Clone, Copy)]
pub enum ModsAction {
    /// Slide the Mods page out, close it, and reopen launcher Options.
    BackToOptions,
    /// Slide the Mods page out and open Mix Mods.
    MixMods,
    /// Slide the Mods page out and open Get Mods.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    GetMods,
}

pub(super) fn installed_mods(game_config: Option<&GameConfig>) -> Vec<crate::app::mods::Listed> {
    game_config
        .map(|config| crate::app::mods::installed(&config.paths))
        .unwrap_or_default()
}

/// Open the Mods page with what `Mods` holds now and what this run plays
/// selected, or the mod Get Mods has just added.
pub fn open_mods_page(
    game_config: Option<&GameConfig>,
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    let rows = mods.rows(installed_mods(game_config));
    mods.set_page(Some(rows));
    super::shell_movies_credits::show_shell_page(chrome, dialogs, ShellRoute::Mods, mods_shell::DIALOG);
    mods_sync(gpu, mods, dialogs, shell_layout);
    if let Some(folder) = mods.library_mut().take_added() {
        select_installed_mod(game_config, false, mods, dialogs, &folder);
    }
    if let Some(row) = mods.take_made() {
        update_mods_list(mods, dialogs, Some(row), true);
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
    let rows = mods.rows(installed_mods(game_config));
    replace_rows(mods, dialogs, mods_shell::DIALOG, rows);
}

/// `dialog`'s list shows `rows` now, with the same mod picked where it is
/// still there.
pub(super) fn replace_rows(
    mods: &mut Mods,
    dialogs: &mut DialogController,
    dialog: DialogResourceId,
    rows: Vec<crate::app::mods::Listed>,
) {
    let selected = family_list_selected(dialogs, dialog);
    let in_use = rows.iter().position(|row| mods.in_use(row));
    let Some(page) = mods.page_mut() else {
        return;
    };
    if *page == rows {
        return;
    }
    let picked = selected
        .and_then(|row| page.get(row))
        .map(Listed::order);
    // A deleted mod's row leaves the selection to what this run plays.
    let selected = picked
        .and_then(|order| rows.iter().position(|row| row.order() == order))
        .or(in_use);
    let count = rows.len();
    *page = rows;
    update_list(dialogs, dialog, count, selected, false);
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

fn mods_sync(
    gpu: &GpuContext,
    mods: &Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
) -> ModsLayout {
    let layout = mods_layout(gpu, shell_layout.wide());
    let rows = mods
        .page()
        .map(|rows| (rows.len(), rows.iter().position(|row| mods.in_use(row))));
    sync_list(dialogs, mods_shell::DIALOG, mods_shell::nodes, &layout, rows);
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
    down: Option<bool>,
) -> Option<ModsAction> {
    let layout = mods_sync(&renderer.gpu, mods, dialogs, shell_layout);
    let selected = mods_selected(dialogs);
    let picked_row = selected.and_then(|idx| mods.page().and_then(|rows| rows.get(idx)));
    let picked_mix = picked_row
        .map(|row| row.mix.clone())
        .filter(|mix| !mix.is_empty());
    #[cfg(target_os = "android")]
    let (picked, naming) = (
        picked_folder(mods, dialogs).is_some(),
        mods.name_dialog().is_some(),
    );
    let enabled = [
        (
            mods_shell::USE,
            picked_row.is_some_and(|row| mods.can_switch_to(row)),
        ),
        (
            mods_shell::MIX,
            picked_row.is_some_and(|row| !row.mix.is_empty()) || mods.can_mix(),
        ),
        (
            mods_shell::DELETE,
            picked_row.is_some_and(|row| !row.is_original()),
        ),
        #[cfg(target_os = "android")]
        (mods_shell::RENAME, picked),
        #[cfg(target_os = "android")]
        (mods_shell::OPEN_FOLDER, picked),
        #[cfg(target_os = "android")]
        (mods_shell::PIN, picked),
        #[cfg(target_os = "android")]
        (mods_shell::NAME_OK, naming),
        #[cfg(target_os = "android")]
        (mods_shell::NAME_CLOSE, naming),
    ];
    let naming = open_name_dialog_parts(renderer, shell_art, mods, layout.page.scale);
    let rect_of = |id| page_rect(&layout, naming.as_ref(), id);
    let mut sounds = UiSounds::default();
    let pressed = super::shell_main_menu::screen_page_pointer(
        chrome,
        dialogs,
        input,
        &mut sounds,
        mods_shell::DIALOG,
        mods_shell::nodes,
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
        Some(mods_shell::USE) => {
            if let Some(order) = picked_row.map(Listed::order) {
                ask_play(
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
                    order,
                );
            }
        }
        Some(mods_shell::MIX) => {
            if let Some(mix) = picked_mix.as_deref() {
                seed_mix_draft(mods, mix);
            }
            return Some(ModsAction::MixMods);
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        Some(mods_shell::GET) => return Some(ModsAction::GetMods),
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        Some(mods_shell::ADD) => {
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
        Some(mods_shell::NAME_OK) => _ = answer_name_dialog(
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
            // The button is the shown page's own.
            true,
            true,
        ),
        #[cfg(target_os = "android")]
        Some(mods_shell::NAME_CLOSE) => _ = answer_name_dialog(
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
            // The button is the shown page's own.
            true,
            false,
        ),
        #[cfg(target_os = "android")]
        Some(mods_shell::RENAME) => {
            if let Some(folder) = picked_folder(mods, dialogs) {
                open_name_dialog(mods, dialogs, crate::app::mods::NameDialog::Rename(folder));
            }
        }
        Some(mods_shell::DELETE) => ask_delete_picked_mod(
            platform,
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

fn ask_delete_picked_mod(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) {
    let picked = mods_selected(dialogs).and_then(|row| mods.page()?.get(row));
    let Some(row) = picked.filter(|row| !row.is_original()) else {
        return;
    };
    let place = match &row.folder {
        Some(folder) => Place::Folder(folder.clone()),
        None => Place::Mix(row.mix.clone()),
    };
    let removal = Removal {
        title: row.title().into_owned(),
        place,
    };
    let question = match &removal.place {
        Place::Mix(_) => "VERA:MixDeleteConfirm",
        _ => "VERA:ModDeleteConfirm",
    };
    let question = format!("{}\n\n{}", removal.named(), tr(question));
    ask_removal(
        platform,
        renderer,
        shell_art,
        main_menu,
        mods,
        dialogs,
        process_assets,
        strings,
        options_profile,
        question,
        tr("VERA:ModDelete"),
        removal,
    );
}

/// Ask `question` before `removal`, with `confirm` on the button that agrees,
/// and name the mixes a mod goes from.
/// The desktop game does not take away a mod it is playing: it still reads
/// that folder, and Windows would refuse.
pub(super) fn ask_removal(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    mut question: String,
    confirm: String,
    removal: Removal,
) {
    let playing = match &removal.place {
        Place::Folder(folder) => mods.plays(folder) && !cfg!(target_os = "android"),
        // Its row says what this run plays.
        Place::Mix(folders) => mods.plays_order(folders),
        Place::File(_) => false,
    };
    if playing {
        mods_notice(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            tr_fill("VERA:ModDeleteInUse", &[("mod", &removal.title)]),
        );
        return;
    }
    if let Place::Folder(folder) = &removal.place
        && let Some(mixes) = mods.mixes_with(folder)
    {
        question += "\n\n";
        question += &tr_fill("VERA:ModDeleteMixes", &[("mixes", &mixes)]);
    }
    open_mods_box(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        question,
        confirm,
        tr("VERA:Cancel"),
        ShellMessageBoxPurpose::ModDelete(removal),
    );
}

/// The answer to [`ask_removal`], on the Mods page or on Get Mods.
pub fn answer_removal(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &mut RetailOptionsProfile,
    on_mods_page: bool,
    removal: &Removal,
    agreed: bool,
) {
    platform.window.request_redraw();
    if !agreed {
        return;
    }
    let Some(game_config) = config.game_config() else {
        return;
    };
    let removed = match &removal.place {
        Place::Folder(folder) => {
            #[cfg(target_os = "android")]
            let id = crate::app::mods::mod_id(&game_config.paths.mods_dir().join(folder))
                .unwrap_or_default();
            let removed = crate::app::mods::delete_folder(&game_config.paths, folder);
            #[cfg(target_os = "android")]
            if removed.is_ok() && !crate::util::mod_actions::forget(folder, &id) {
                log::warn!("Mods: the shortcuts of {folder} were not dropped");
            }
            removed
        }
        Place::File(path) => std::fs::remove_file(path),
        // Its mods stay where they are.
        Place::Mix(_) => Ok(()),
    };
    let text = match &removed {
        Ok(()) => {
            log::info!("Mods: deleted {:?}", removal.place);
            tr_fill("VERA:ModDeleted", &[("mod", &removal.title)])
        }
        Err(error) => {
            log::warn!("Mods: could not delete {:?}: {error}", removal.place);
            tr_fill("VERA:ModDeleteFailed", &[("mod", &removal.title)])
        }
    };
    // The next start must not ask for a folder that is gone.
    let paths = &game_config.paths;
    let saved = match &removal.place {
        Place::File(_)
            if removed.is_ok()
                && removal.removes_copilot(&paths.copilots_dir(), options_profile.copilot()) =>
        {
            // Reinstalling the same file should still require a new selection.
            // Allow Automation belongs to the other modules as well.
            options_profile.choose_copilot(String::new());
            crate::app::persistence::options::persist_options_profile(config, options_profile);
            Ok(())
        }
        Place::Folder(folder) if removed.is_ok() => mods.replace_folder(paths, folder, None),
        Place::Mix(folders) => mods.drop_mix(paths, folders),
        _ => Ok(()),
    };
    refresh_mods_page(config.game_config(), on_mods_page, mods, dialogs);
    super::shell_get_mods::refresh_get_mods_page(config.game_config(), mods);
    if let Err(error) = saved {
        say_not_saved(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            &error,
        );
        return;
    }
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
    let shell_box = ShellBox::readable_question(text, confirm, cancel);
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

/// Make Your Own in Add Mod's box, and Android's name dialog after it: a
/// folder `name` in `Mods` with the original game's files to change.
pub fn make_new_mod(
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

pub fn open_name_dialog(
    mods: &mut Mods,
    dialogs: &mut DialogController,
    dialog: crate::app::mods::NameDialog,
) {
    use vera20k_gui::{Prop, Value};
    let text = match &dialog {
        // Its name as it is, picked whole so that typing replaces it.
        NameDialog::Mix(folders) => {
            let folders = mods.edit_origin().unwrap_or(folders.as_slice());
            mods.mix_title(folders)
        }
        #[cfg(target_os = "android")]
        NameDialog::New => String::new(),
        #[cfg(target_os = "android")]
        NameDialog::Rename(folder) => folder.clone(),
    };
    let nodes = name_dialog_nodes(dialogs, dialog.page());
    let mix = matches!(dialog, NameDialog::Mix(_));
    // Android's keyboard edits the text it finds there, and would lose the whole
    // name with its first Backspace.
    let whole = mix && !cfg!(target_os = "android");
    mods.set_name_dialog(Some(dialog));
    let Some(nodes) = nodes else {
        return;
    };
    let gui = dialogs.gui_mut();
    let _ = gui.set(nodes.edit, Prop::Visible, Value::Bool(true));
    let _ = gui.set(nodes.edit, Prop::MaxLen, Value::Int(if mix { MIX_NAME_LEN } else { 0 }));
    // From the name's start, with the caret after it: the last one may have
    // been scrolled.
    let end = i32::try_from(text.chars().count()).unwrap_or(i32::MAX);
    let _ = gui.set(nodes.edit, Prop::Text, Value::Text(text));
    let _ = gui.set(nodes.edit, Prop::Caret, Value::Int(end));
    let _ = gui.set(nodes.edit, Prop::Top, Value::Int(0));
    let _ = gui.set_focus(Some(nodes.edit));
    let _ = gui.set(nodes.edit, Prop::AllSelected, Value::Bool(whole));
}

/// The most letters a mix's name takes.
const MIX_NAME_LEN: i32 = 64;

/// The name dialog on a page of `scale`.
pub fn name_dialog_parts(
    renderer: &RendererState,
    shell_art: &ShellArt,
    scale: crate::ui::shell::geom::ShellScale,
) -> mods_shell::NameDialogRects {
    let template = ShellBox::message(" ".into(), " ".into(), " ".into(), String::new());
    let parts = crate::app::frontend::shell_layout::shell_box_parts(&renderer.gpu, &template);
    let line = (renderer.bit_font.cell_height() * scale.factor()).round() as i32;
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
        (line, name_field_inset(scale)),
    )
}

/// [`name_dialog_parts`] while the dialog is open.
pub(super) fn open_name_dialog_parts(
    renderer: &RendererState,
    shell_art: &ShellArt,
    mods: &Mods,
    scale: crate::ui::shell::geom::ShellScale,
) -> Option<mods_shell::NameDialogRects> {
    mods.name_dialog().map(|_| name_dialog_parts(renderer, shell_art, scale))
}

/// Control `id`'s window. The name dialog's controls have one only while it is
/// open (`naming`): with one they would take the pointer from the list.
pub(super) fn page_rect(
    layout: &ModsLayout,
    naming: Option<&mods_shell::NameDialogRects>,
    id: u16,
) -> Option<crate::ui::shell::geom::RectPx> {
    naming.and_then(|naming| naming.rect_of(id)).or_else(|| layout.rect_of(id))
}

fn name_field_inset(scale: crate::ui::shell::geom::ShellScale) -> i32 {
    (2.0 * scale.factor()).round() as i32
}

/// Where the input method's window goes: the name's field while it takes keys.
#[cfg(not(any(target_os = "android", target_os = "horizon")))]
pub fn ime_name_rect(
    renderer: &RendererState,
    shell_art: &ShellArt,
    screen: &crate::ui::game_screen::GameScreen,
    mods: &Mods,
    shell_layout: &ShellLayout,
    blocked: bool,
) -> Option<crate::ui::shell::geom::RectPx> {
    let takes_keys = *screen == crate::ui::game_screen::GameScreen::MainMenu && !blocked;
    (takes_keys && mods.name_dialog().is_some()).then(|| {
        let scale = mods_layout(&renderer.gpu, shell_layout.wide()).page.scale;
        name_dialog_parts(renderer, shell_art, scale).field
    })
}

/// Show or hide the name dialog's widgets of `page`, which has none on a page
/// that names nothing.
pub fn sync_name_dialog(
    renderer: &RendererState,
    shell_art: &ShellArt,
    mods: &Mods,
    dialogs: &mut DialogController,
    page: DialogResourceId,
    scale: crate::ui::shell::geom::ShellScale,
) {
    use vera20k_gui::{Prop, Value};
    let Some(nodes) = name_dialog_nodes(dialogs, page) else {
        return;
    };
    let open = mods.name_dialog().is_some_and(|dialog| dialog.page() == page);
    let parts = name_dialog_parts(renderer, shell_art, scale);
    let gui = dialogs.gui_mut();
    for (node, rect) in [
        (nodes.edit, parts.field),
        (nodes.ok, parts.ok),
        (nodes.close, parts.close),
    ] {
        let _ = gui.set(node, Prop::Visible, Value::Bool(open));
        let _ = gui.set(node, Prop::Rect, Value::Rect(rect));
    }
    let _ = gui.set(nodes.ok, Prop::Enabled, Value::Bool(open));
    let _ = gui.set(nodes.close, Prop::Enabled, Value::Bool(open));
    if open && !picked_whole(gui, nodes.edit) {
        let font = &renderer.bit_font;
        let _ = gui.keep_caret_in_view(nodes.edit, &|text| font.text_width(text));
    }
}

/// Whether the name offered is still picked whole, for typing to replace it.
fn picked_whole(gui: &vera20k_gui::Gui, edit: vera20k_gui::NodeId) -> bool {
    let whole = gui.get(edit, vera20k_gui::Prop::AllSelected);
    matches!(whole, Ok(Some(vera20k_gui::Value::Bool(true))))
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

/// A key while the name dialog is up; whether it made a mix.
#[must_use]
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
) -> bool {
    if !event.state.is_pressed() {
        return false;
    }
    let winit::keyboard::PhysicalKey::Code(code) = event.physical_key else {
        return false;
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
    )
}

/// [`name_dialog_key`], or `text` from an input method.
#[must_use]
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
) -> bool {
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
    false
}

/// The name dialog is closed, with its name taken where `ok`; whether that made
/// a mix, which the Mods page then opens on.
#[must_use]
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
) -> bool {
    use vera20k_gui::{Prop, Value};
    let Some(dialog) = mods.take_name_dialog() else {
        return false;
    };
    let nodes = name_dialog_nodes(dialogs, dialog.page());
    let text = nodes
        .and_then(|nodes| match dialogs.gui().get(nodes.edit, Prop::Text) {
            Ok(Some(Value::Text(text))) => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let _ = dialogs.gui_mut().set_focus(None);
    if let Some(nodes) = nodes {
        let _ = dialogs.gui_mut().set(nodes.edit, Prop::Visible, Value::Bool(false));
    }
    platform.window.request_redraw();
    if !ok {
        return false;
    }
    #[cfg(not(target_os = "android"))]
    let _ = on_mods_page;
    match dialog {
        NameDialog::Mix(folders) => {
            return make_mix(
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
                text.trim(),
                folders,
            );
        }
        #[cfg(target_os = "android")]
        NameDialog::New => {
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
        #[cfg(target_os = "android")]
        NameDialog::Rename(from) => rename_mod(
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
    #[cfg(target_os = "android")]
    false
}

/// Keep the mix of `folders` as `name`; says so and returns `false` where
/// VERA.INI could not be written.
fn make_mix(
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
    name: &str,
    folders: Vec<String>,
) -> bool {
    // A name left as it was offered goes on following the mods; an edited
    // mix keeps its stored name when left as offered.
    let name = mods.stored_mix_name(name, &folders);
    let made = match config.game_config() {
        Some(config) => mods.keep_mix(&config.paths, &name, folders),
        None => Err(std::io::Error::other("no config was read")),
    };
    let Err(error) = made else {
        return true;
    };
    say_not_saved(
        platform,
        config,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        &error,
    );
    false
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
    if let Err(error) = mods.replace_folder(&game_config.paths, from, Some(name)) {
        say_not_saved(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            &error,
        );
    }
    select_installed_mod(config.game_config(), on_mods_page, mods, dialogs, name);
}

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
    let scale = mods_layout(&renderer.gpu, shell_layout.wide())
        .page
        .scale;
    let parts = name_dialog_parts(renderer, shell_art, scale);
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
    let (field, inset) = (parts.field, name_field_inset(scale));
    let mut text = Vec::new();
    let node = dialogs
        .root_in(dialog.page())
        .and_then(|root| find_child(dialogs.gui(), root, mods_shell::NAME_EDIT));
    let edit_state = node
        .and_then(|node| dialogs.gui().edit_state(node))
        .unwrap_or_default();
    // The name offered is picked whole, which its fill shows.
    let whole = node.is_some_and(|node| picked_whole(dialogs.gui(), node));
    if let Some(white) = atlas.white_pixel.filter(|_| whole) {
        let width = (font.text_width(&edit_state.painted_text()) as f32 * scale.factor()).round();
        let fill = RectPx::new(
            field.x + inset,
            field.y + inset,
            (width as i32).min(field.w - 2 * inset),
            field.h - 2 * inset,
        );
        shell_paint::push_tinted_entry(
            &mut sprites,
            white,
            fill,
            [1.0, 0.0, 0.0],
            0.00050,
        );
    }
    let caret = !whole && node.is_some_and(|node| dialogs.caret_visible(node));
    crate::app::frontend::skirmish_shell_render::push_new_edit(
        &mut sprites,
        &mut text,
        atlas,
        font,
        &edit_state,
        platform.ime.open_composition(),
        field,
        caret,
        enabled,
        0.00060,
        0,
        scale,
    );
    let hint = match dialog {
        NameDialog::Mix(_) => tr("VERA:MixNameHint"),
        #[cfg(target_os = "android")]
        NameDialog::New => tr("VERA:ModNewNameHint"),
        #[cfg(target_os = "android")]
        NameDialog::Rename(_) => tr("VERA:ModRenameHint"),
    };
    text.push(line(
        &hint,
        RectPx::new(parts.body.x, parts.body.y, parts.body.w, field.y - parts.body.y),
        ShellAlign::NONE,
    ));
    let centred = ShellAlign::H_CENTER | ShellAlign::V_CENTER;
    text.push(line(&tr("TXT_OK"), parts.ok, centred));
    let close = match dialog {
        NameDialog::Mix(_) => "VERA:Cancel",
        #[cfg(target_os = "android")]
        NameDialog::New | NameDialog::Rename(_) => "VERA:Close",
    };
    text.push(line(&tr(close), parts.close, centred));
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
    // It can be gone again: added on Get Mods and uninstalled there.
    if selected.is_some() {
        update_mods_list(mods, dialogs, selected, true);
    }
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

/// Close the Mods page, Mix Mods or Get Mods.
pub fn close_mods_page(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    mods.set_page(None);
    mods.clear_draft();
    mods.library_mut().close();
    chrome.set_shell_route(ShellRoute::MainMenu);
}

/// Ask to restart with `order`, or only keep it for the next start where this
/// run already plays it.
pub(super) fn ask_play(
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
    order: Vec<String>,
) {
    if mods.plays_order(&order) {
        let _ = keep_order(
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
            &order,
        );
        return;
    }
    let title = match order.as_slice() {
        [] => tr("VERA:ModRestartOriginal"),
        [folder] => tr_fill("VERA:ModRestartUse", &[("mod", &mods.title_of(folder))]),
        many => tr_fill("VERA:ModRestartMix", &[("mod", &mods.mix_title(many))]),
    };
    let (restart, cancel) = (tr("VERA:ModRestart"), tr("VERA:Cancel"));
    let purpose = ShellMessageBoxPurpose::ModRestart(order);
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

/// Keep `folders` for the next start; says so and returns `false` where
/// VERA.INI could not be written.
fn keep_order(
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
        Some(config) => mods.keep_order(&config.paths, folders),
        None => Err(std::io::Error::other("no config was read")),
    };
    let Err(error) = kept else {
        return true;
    };
    say_not_saved(
        platform,
        config,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        &error,
    );
    false
}

/// VERA.INI could not be written.
fn say_not_saved(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    error: &std::io::Error,
) {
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
    folders: Vec<String>,
    restart: bool,
) -> bool {
    if !restart {
        return false;
    }
    if keep_order(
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
        log::info!("Mods: restarting to use {folders:?}");
        exit.ask_restart(crate::app::restart::Restart::Mod);
        close_mods_page(chrome, main_menu, mods, dialogs);
        return true;
    }
    false
}

#[derive(Clone, Copy)]
struct NameDialogNodes {
    edit: vera20k_gui::NodeId,
    ok: vera20k_gui::NodeId,
    close: vera20k_gui::NodeId,
}

fn name_dialog_nodes(
    controller: &DialogController,
    page: DialogResourceId,
) -> Option<NameDialogNodes> {
    let gui = controller.gui();
    let root = controller.root_in(page)?;
    Some(NameDialogNodes {
        edit: find_child(gui, root, mods_shell::NAME_EDIT)?,
        ok: find_child(gui, root, mods_shell::NAME_OK)?,
        close: find_child(gui, root, mods_shell::NAME_CLOSE)?,
    })
}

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

/// Start Mix Mods from the selected mix's mods when a mix is selected; the
/// same page edits them. Otherwise the draft is left as it was.
fn seed_mix_draft(mods: &mut Mods, mix: &[String]) {
    if !mix.is_empty() {
        mods.edit_mix(mix);
    }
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

#[cfg(all(test, tests_app_frontend_pages))]
mod tests {
    use super::*;

    #[test]
    fn a_selected_mix_seeds_the_mix_mods_page_in_its_order() {
        let mut mods = Mods::default();
        let expected = ["Gamma".to_owned(), "Alpha".to_owned()];
        seed_mix_draft(&mut mods, &expected);
        assert!(mods.editing_mix());
        assert_eq!(mods.draft(), Some(&expected[..]));
        assert_eq!(mods.edit_origin(), Some(&expected[..]));
        // No mix selected leaves a draft the player left on the page alone.
        seed_mix_draft(&mut mods, &[]);
        assert_eq!(mods.draft(), Some(&expected[..]));
        assert!(mods.editing_mix());
    }
}
