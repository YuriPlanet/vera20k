//! VERA's Get Mods page (`ui::get_mods_shell`), opened by Get Mods on the Mods
//! page: lists the mod library (`app::mod_library`) and downloads the mod
//! picked there. The download runs in Add Mod's box
//! (`app::shell_mod_import`), which then installs it and asks whether to play
//! it.

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::MainMenuOwner;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{ShellLayout, get_mods_layout};
use crate::app::input::state::MatchInputState;
use crate::app::mods::Mods;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_mods::{installed_mods, sync_list, update_list, wheel_list};
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::mod_library::Standing;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::audio::sfx::SfxPlayer;
#[cfg(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
))]
use crate::i18n::{tr, tr_fill};
use crate::render::gpu::GpuContext;
use crate::ui::get_mods_shell::{BACK, DIALOG, DOWNLOAD, nodes};
use crate::ui::mods_shell::ModsLayout;
use crate::ui::movies_credits_shell::family_list_selected;
use crate::ui::shell::controller::DialogController;
use crate::util::config::GameConfig;
use crate::util::mod_library::LibraryMod;
use crate::util::time::Instant;

/// Open the page and ask the library what it offers now.
pub fn open_get_mods_page(
    game_config: Option<&GameConfig>,
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    mods.set_page(Some(installed_mods(game_config)));
    mods.library_mut().open();
    super::shell_movies_credits::show_shell_page(chrome, dialogs, ShellRoute::GetMods, DIALOG);
    sync(gpu, mods, dialogs, shell_layout);
}

/// The mod the page's list has picked.
pub fn picked<'a>(mods: &'a Mods, dialogs: &DialogController) -> Option<&'a LibraryMod> {
    mods.library()
        .mods()
        .get(family_list_selected(dialogs, DIALOG)?)
}

/// How the mod picked stands on this computer.
fn standing(mods: &Mods, dialogs: &DialogController) -> Option<Standing> {
    let installed = mods.page().unwrap_or_default();
    Some(mods.library().standing(picked(mods, dialogs)?, installed))
}

/// Whether Download, or Uninstall in its place, has something to do for the
/// mod picked.
pub fn can_act(mods: &Mods, dialogs: &DialogController) -> bool {
    standing(mods, dialogs)
        .is_some_and(|standing| standing.can_download() || standing == Standing::Installed)
}

fn first_row(mods: &Mods) -> Option<usize> {
    (!mods.library().mods().is_empty()).then_some(0)
}

fn sync(
    gpu: &GpuContext,
    mods: &Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
) -> ModsLayout {
    let layout = get_mods_layout(gpu, shell_layout.wide());
    let rows = (mods.library().mods().len(), first_row(mods));
    sync_list(dialogs, DIALOG, nodes, &layout, Some(rows));
    layout
}

/// Read the library while the page shows, and list what it answers. The next
/// time to look again.
pub fn poll_get_mods(
    window: &crate::app::state::PlatformWindow,
    game_config: Option<&GameConfig>,
    mods: &mut Mods,
    dialogs: &mut DialogController,
) -> Option<Instant> {
    let kept = picked(mods, dialogs).map(|offered| offered.sha256.clone());
    if mods.library_mut().poll(game_config?.paths.settings_dir()) {
        let rows = mods.library().mods();
        let again = kept.and_then(|sha256| rows.iter().position(|row| row.sha256 == sha256));
        let selected = again.or_else(|| first_row(mods));
        update_list(dialogs, DIALOG, rows.len(), selected, true);
        window.request_redraw();
    }
    mods.library().next_poll()
}

/// `Mods` may hold other folders than when the page opened.
pub fn refresh_get_mods_page(game_config: Option<&GameConfig>, mods: &mut Mods) {
    if mods.library().is_open() {
        mods.set_page(Some(installed_mods(game_config)));
        if let Some(config) = game_config {
            mods.library_mut()
                .refresh_modules(config.paths.settings_dir());
        }
    }
}

pub fn handle_get_mods_wheel(
    gpu: &GpuContext,
    mods: &Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lines: f32,
) {
    sync(gpu, mods, dialogs, shell_layout);
    wheel_list(dialogs, DIALOG, lines);
}

/// Handle one pointer message on the page; whether it pressed Back.
#[must_use]
pub fn handle_get_mods_mouse(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &RetailOptionsProfile,
    down: Option<bool>,
) -> bool {
    let layout = sync(&renderer.gpu, mods, dialogs, shell_layout);
    let enabled = [(DOWNLOAD, can_act(mods, dialogs))];
    let mut sounds = UiSounds::default();
    let pressed = super::shell_main_menu::screen_page_pointer(
        chrome,
        dialogs,
        input,
        &mut sounds,
        DIALOG,
        nodes,
        |id| layout.rect_of(id),
        &enabled,
        down,
    );
    play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    if pressed == Some(DOWNLOAD)
        && let Some(offered) = picked(mods, dialogs).cloned()
    {
        if standing(mods, dialogs) == Some(Standing::Installed) {
            let installed = mods.page().unwrap_or_default();
            let removal = config.game_config().and_then(|config| {
                let settings = config.paths.settings_dir();
                mods.library().installed_as(&offered, installed, settings)
            });
            if let Some((removal, newer)) = removal {
                // The folder too where the name does not tell it: the player
                // may have made a mod of the same name.
                let named = match &removal.place {
                    crate::app::mod_library::Place::Folder(folder) if !folder.eq_ignore_ascii_case(&removal.title) => {
                        format!("{} (Mods/{folder})", removal.title)
                    }
                    _ => removal.title.clone(),
                };
                let question = if newer {
                    tr_fill(
                        "VERA:ModUninstallNewer",
                        &[("mod", &named), ("version", &offered.version)],
                    )
                } else {
                    tr_fill("VERA:ModUninstallConfirm", &[("mod", &named)])
                };
                super::shell_mods::ask_removal(
                    platform,
                    renderer,
                    shell_art,
                    main_menu,
                    mods,
                    dialogs,
                    process_assets,
                    strings,
                    settings,
                    question,
                    tr("VERA:ModUninstall"),
                    removal,
                );
            }
            return false;
        }
        super::shell_mod_import::download_mod(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            settings,
            offered,
        );
    }
    #[cfg(not(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    )))]
    let _ = (platform, config, shell_art, main_menu, strings, settings);
    pressed == Some(BACK)
}
