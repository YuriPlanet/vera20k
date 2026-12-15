//! VERA's Esc menu helpers: building the menu box, routing pointer/list input
//! on its embedded quick-settings panel, and keeping Full Screen / Performance
//! Stats toggles synchronized.

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::{
    MainMenuOwner, ShellMessageBox, ShellMessageBoxPurpose,
};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout;
use crate::app::input::state::MatchInputState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::ui::main_menu_dialogs::options::LauncherOptionsFrameOutput;
use crate::ui::main_menu_dialogs::{OptionsDialogState, shell_menu};
use crate::ui::shell::controller::DialogController;

pub fn open_shell_menu(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    launcher_audio_available: bool,
    options_profile: &RetailOptionsProfile,
) {
    super::shell_skirmish::ensure_skirmish_shell_chrome(
        renderer,
        shell_art,
        process_assets,
        options_profile,
    );
    if shell_art.skirmish_chrome().is_none() {
        return;
    }
    let csf = |key: &str, fallback: &str| strings.label(key, fallback);
    let shell_box = shell_menu(&csf);
    let mut settings = Box::new(super::shell_main_menu::launcher_options_from_state(
        platform,
        &renderer.performance_overlay,
        chrome.shell_route(),
        strings,
        launcher_audio_available,
        options_profile,
        None,
    ));
    let plan = crate::app::persistence::play_profiles::menu_plan(
        config.game_config().map(|cfg| cfg.paths.settings_dir()),
        config.active_mod_profile(),
        options_profile,
    );
    settings.set_menu_plan(plan);
    super::shell_main_menu::open_shell_message_box(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        shell_box,
        ShellMessageBoxPurpose::ShellMenu(settings),
    );
}

/// Route a pointer message over the Esc menu's embedded settings controls.
/// Returns `(took_open_list_press, drained_output)`.
pub fn shell_menu_pointer_output(
    gpu: &GpuContext,
    bit_font: &BitFont,
    main_menu: &mut MainMenuOwner,
    input: &MatchInputState,
    pressed: Option<bool>,
) -> (bool, Option<LauncherOptionsFrameOutput>) {
    let size = shell_layout::shell_screen_size(gpu);
    let Some(dialog) = main_menu
        .shell_message_box_mut()
        .and_then(ShellMessageBox::menu_settings_mut)
    else {
        return (false, None);
    };
    let layout = shell_layout::shell_menu_settings_layout(size, bit_font, dialog.menu_plan());
    let (x, y) = input.cursor_px();
    let list_open = dialog.shell_list_open();
    match pressed {
        Some(true) => dialog.shell_mouse_down(x, y, &layout),
        Some(false) => dialog.shell_mouse_up(x, y, &layout),
        None => dialog.shell_mouse_move(x, y, &layout),
    }
    let output = dialog.drain_output();
    (list_open && pressed == Some(true), Some(output))
}

/// Route a mouse-wheel event over an open drop-down inside the Esc shell menu.
pub fn shell_menu_wheel(
    gpu: &GpuContext,
    bit_font: &BitFont,
    main_menu: &mut MainMenuOwner,
    input: &MatchInputState,
    lines: f32,
) -> bool {
    let size = shell_layout::shell_screen_size(gpu);
    let Some(dialog) = main_menu
        .shell_message_box_mut()
        .and_then(ShellMessageBox::menu_settings_mut)
    else {
        return false;
    };
    let layout = shell_layout::shell_menu_settings_layout(size, bit_font, dialog.menu_plan());
    let (x, y) = input.cursor_px();
    let handled = dialog.shell_mouse_wheel(lines, x, y, &layout);
    let _ = dialog.drain_output();
    handled
}

/// Close an open dropdown inside the Esc menu, returning its drained output if
/// a list was open.
pub fn close_shell_menu_list_output(
    main_menu: &mut MainMenuOwner,
) -> Option<LauncherOptionsFrameOutput> {
    let dialog = shell_menu_settings(main_menu.shell_message_box_mut())?;
    if !dialog.shell_close_list() {
        return None;
    }
    Some(dialog.drain_output())
}

/// Refresh the Esc menu box and embedded option labels after a language change.
pub fn refresh_shell_menu_labels(
    chrome: &ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    strings: &Strings,
) {
    let csf = |key: &str, fallback: &str| strings.label(key, fallback);
    let shell_box = shell_menu(&csf);
    let option_labels =
        super::shell_main_menu::launcher_options_labels(chrome.shell_route(), strings);
    if let Some(message_box) = main_menu.shell_message_box_mut() {
        message_box.shell_box = shell_box;
        if let Some(dialog) = message_box.menu_settings_mut() {
            dialog.set_labels(option_labels);
        }
    }
}

fn shell_menu_settings(
    message_box: Option<&mut ShellMessageBox>,
) -> Option<&mut OptionsDialogState> {
    message_box.and_then(ShellMessageBox::menu_settings_mut)
}

/// Sync the Esc menu's Full Screen toggle after the window changes state.
pub fn shell_menu_follow_full_screen(
    config: &crate::app::config::Config,
    shell_message_box: Option<&mut ShellMessageBox>,
    options_profile: &RetailOptionsProfile,
    full_screen: bool,
    changed: bool,
) {
    let Some(settings) = shell_menu_settings(shell_message_box) else {
        return;
    };
    settings.sync_full_screen(full_screen);
    if changed {
        crate::app::persistence::options::persist_options_profile(config, options_profile);
    }
}

/// Sync the Esc menu's Performance Stats toggle after the stats hotkey fires.
pub fn shell_menu_follow_performance_stats(
    message_box: Option<&mut ShellMessageBox>,
    shown: bool,
) {
    if let Some(settings) = shell_menu_settings(message_box) {
        settings.sync_performance_stats(shown);
    }
}
