//! Input and action controller for VERA's Play Profiles family page
//! (`ui::play_profiles_shell`).
//!
//! Handles switching profiles live, copying/renaming/deleting (with two-click
//! confirmation), clipboard share/import, and entering the three-view Customize
//! page (`Skirmish Menu` and `Options Menu` 1-click Show/Hide and `Settings`
//! 1-click forward / right-click or Left-arrow backward value stepping).

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::frontend_owners::MainMenuOwner;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{ShellLayout, play_profiles_layout};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::input::state::MatchInputState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::persistence::play_profiles as persist;
use crate::app::play_profiles::{
    CustomizeTab, PlayProfiles, PlayProfilesMode, PlayProfilesReturn,
};
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::audio::sfx::SfxPlayer;
use crate::i18n::{tr, tr_fill};
use crate::render::gpu::GpuContext;
use crate::ui::game_screen::GameScreen;
use crate::ui::movies_credits_shell::{
    family_list_node, family_list_selected, find_family_list, set_family_list,
};
use crate::ui::play_profiles_shell::{self, PlayProfilesLayout};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::in_game_options_state::OPTIONS_DETAIL_MAX;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::util::config::GameConfig;
use crate::util::play_profiles::{
    DEFAULT_PROFILE_ID, MAX_NAME_CHARS, OptionsControlKey, PlayProfile, ProfileError, SettingSpec,
    cycle_setting_value, cycle_setting_value_backward, is_reserved_id, sanitize_line, save_profile,
    unique_copy_name, unique_custom_id,
};

/// Whether clipboard import/export is available on this target.
const CLIPBOARD_SUPPORTED: bool = cfg!(not(any(target_arch = "wasm32", target_os = "android")));

/// Effective active profile id among the currently loaded profile list
/// (falls back to `"default"` if `VERA.INI` names a deleted custom profile).
pub fn active_profile_id_in<'a>(
    play_profiles: &'a PlayProfiles,
    settings: &'a RetailOptionsProfile,
) -> &'a str {
    let wanted = settings.active_profile_id();
    if play_profiles
        .profiles()
        .iter()
        .any(|p| p.id.eq_ignore_ascii_case(wanted))
    {
        wanted
    } else {
        DEFAULT_PROFILE_ID
    }
}

/// Host transition requested when leaving the Play Profiles page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayProfilesAction {
    BackToOptions,
    BackToSkirmish,
}

fn back_action_for(play_profiles: &PlayProfiles) -> PlayProfilesAction {
    match play_profiles.return_to() {
        PlayProfilesReturn::Options => PlayProfilesAction::BackToOptions,
        PlayProfilesReturn::Skirmish => PlayProfilesAction::BackToSkirmish,
    }
}

fn settings_dir_of(game_config: Option<&GameConfig>) -> Option<&std::path::Path> {
    game_config.map(|cfg| cfg.paths.settings_dir())
}

/// Open the Play Profiles page, selecting the active profile.
#[allow(clippy::too_many_arguments)]
pub fn open_play_profiles_page(
    config: &crate::app::config::Config,
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    settings: &RetailOptionsProfile,
    return_to: PlayProfilesReturn,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    // When entering from Options before Skirmish has been opened this session,
    // seed `skirmish_shell`'s session from the saved `[Last Setup]` / `[Skirmish]`
    // snapshot so profile switches read real Skirmish rules. When entering from
    // Skirmish directly, keep the live Skirmish page state untouched.
    if return_to == PlayProfilesReturn::Options
        && let Some(saved_session) = multiplayer_shell_runtime.effective_skirmish_session()
    {
        skirmish_shell.set_session(saved_session);
    }
    play_profiles.open(
        settings_dir_of(config.game_config()),
        config.active_mod_profile(),
        settings,
        skirmish_shell.session(),
        return_to,
    );
    super::shell_movies_credits::show_shell_page(
        chrome,
        dialogs,
        ShellRoute::PlayProfiles,
        play_profiles_shell::DIALOG,
    );
    let active_id = active_profile_id_in(play_profiles, settings);
    let active = play_profiles
        .profiles()
        .iter()
        .position(|p| p.id.eq_ignore_ascii_case(active_id))
        .or(Some(0));
    play_profiles.note_selected_row(active);
    sync_page(gpu, play_profiles, dialogs, shell_layout, active, true);
}

/// Tear down the Play Profiles page and clear its state.
pub fn close_play_profiles_page(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    play_profiles.close();
    chrome.set_shell_route(ShellRoute::MainMenu);
}

/// Complete a Back transition out of Play Profiles, returning to Launcher Options or Skirmish.
#[allow(clippy::too_many_arguments)]
pub fn finish_play_profiles_action(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    skirmish_shell: &mut SkirmishShellState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &AppAudioRuntime,
    settings: &RetailOptionsProfile,
    action: PlayProfilesAction,
) {
    close_play_profiles_page(chrome, main_menu, play_profiles, dialogs);
    persist::refresh_skirmish_profile_choices(
        settings_dir_of(config.game_config()),
        config.active_mod_profile(),
        skirmish_shell,
        settings,
    );
    match action {
        PlayProfilesAction::BackToOptions => {
            super::shell_main_menu::open_launcher_options_dialog(
                platform,
                config,
                renderer,
                shell_art,
                chrome,
                main_menu,
                dialogs,
                process_assets,
                strings,
                audio,
                settings,
            );
        }
        PlayProfilesAction::BackToSkirmish => {
            chrome.set_shell_route(ShellRoute::Skirmish);
            dialogs.reset_to(crate::ui::skirmish_shell::page::DIALOG);
            skirmish_shell.statics_mut().reset();
            chrome.set_first_paint_slide(None);
            platform.window.request_redraw();
        }
    }
}

/// Switch the active Play Profile live from the Skirmish setup Profile dropdown.
#[allow(clippy::too_many_arguments)]
pub fn switch_profile_by_id_from_skirmish(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    settings: &mut RetailOptionsProfile,
    target_id: &str,
) {
    let settings_dir = settings_dir_of(config.game_config());
    let mod_ctx = config.active_mod_profile();
    let profiles =
        persist::list_profiles_with_live(settings_dir, mod_ctx, settings, skirmish_shell.session());
    let Some(target) = profiles
        .into_iter()
        .find(|p| p.id.eq_ignore_ascii_case(target_id))
    else {
        return;
    };
    let active_id = persist::resolved_active_profile_id(settings_dir, mod_ctx, settings);
    if target.id.eq_ignore_ascii_case(&active_id) {
        return;
    }
    let mut session = *skirmish_shell.session();
    let result = match settings_dir {
        Some(dir) => {
            persist::switch_active_profile(dir, mod_ctx, &target, settings, &mut session)
        }
        None => {
            persist::apply_portable_settings(&target, settings, &mut session);
            settings.set_active_profile_id(&target.id);
            Ok(())
        }
    };
    match result {
        Ok(()) => {
            apply_live_side_effects(
                platform,
                renderer,
                shell_art,
                shell_layout,
                skirmish_shell,
                multiplayer_shell_runtime,
                match_presentation,
                play_profiles,
                dialogs,
                process_assets,
                settings,
                session,
            );
            persist::refresh_skirmish_profile_choices(
                settings_dir,
                mod_ctx,
                skirmish_shell,
                settings,
            );
            let display_name = persist::localized_profile_name(&target);
            let notice = tr_fill("VERA:ProfileNoticeActivated", &[("name", &display_name)]);
            skirmish_shell
                .statics_mut()
                .hover(&notice, crate::util::time::Instant::now());
        }
        Err(error) => {
            let notice = tr_fill("VERA:ProfileSaveFailed", &[("error", &error.to_string())]);
            skirmish_shell
                .statics_mut()
                .hover(&notice, crate::util::time::Instant::now());
        }
    }
    platform.window.request_redraw();
}

/// Refresh profile files from disk when the window regains focus in List mode.
pub fn refresh_play_profiles_page(
    config: &crate::app::config::Config,
    on_page: bool,
    skirmish_shell: &SkirmishShellState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    settings: &RetailOptionsProfile,
) {
    if !on_page
        || play_profiles.mode() != PlayProfilesMode::List
        || play_profiles.renaming_id().is_some()
    {
        return;
    }
    let selected_id = selected_row(dialogs)
        .and_then(|idx| play_profiles.profiles().get(idx))
        .map(|p| p.id.clone());
    play_profiles.reload(
        settings_dir_of(config.game_config()),
        config.active_mod_profile(),
        settings,
        skirmish_shell.session(),
    );
    let next_selected = selected_id.and_then(|id| {
        play_profiles
            .profiles()
            .iter()
            .position(|p| p.id.eq_ignore_ascii_case(&id))
    });
    update_list_rows(
        dialogs,
        play_profiles.profiles().len(),
        next_selected.or(Some(0)),
        false,
    );
}

/// Active IME target rectangle for desktop/web text composition inside the
/// Play Profiles search or rename bar.
pub fn ime_edit_rect(
    gpu: &GpuContext,
    screen: &GameScreen,
    shell_route: ShellRoute,
    play_profiles: &PlayProfiles,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    blocked: bool,
) -> Option<RectPx> {
    if *screen != GameScreen::MainMenu
        || shell_route != ShellRoute::PlayProfiles
        || blocked
        || !play_profiles.shows_edit_box()
        || !is_edit_focused(play_profiles, dialogs)
    {
        return None;
    }
    let layout = play_profiles_layout(gpu, shell_layout.wide());
    Some(layout.edit)
}

fn is_edit_focused(play_profiles: &PlayProfiles, dialogs: &DialogController) -> bool {
    play_profiles.shows_edit_box()
        && dialogs
            .root_in(play_profiles_shell::DIALOG)
            .and_then(|root| {
                dialogs
                    .gui()
                    .find_id(root, i32::from(play_profiles_shell::EDIT_ID))
            })
            .is_some_and(|node| dialogs.gui().focus() == Some(node))
}

pub fn selected_row(dialogs: &DialogController) -> Option<usize> {
    family_list_selected(dialogs, play_profiles_shell::DIALOG)
}

/// Right-rail button metadata for the active Play Profiles view and selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileButtonState {
    pub id: u16,
    pub label_key: &'static str,
    pub help_key: &'static str,
    pub visible: bool,
    pub enabled: bool,
}

impl ProfileButtonState {
    const fn shown(id: u16, label_key: &'static str, help_key: &'static str, enabled: bool) -> Self {
        Self {
            id,
            label_key,
            help_key,
            visible: true,
            enabled,
        }
    }

    const fn hidden(id: u16) -> Self {
        Self {
            id,
            label_key: "",
            help_key: "",
            visible: false,
            enabled: false,
        }
    }
}

/// Right-rail button table for the current mode & selection.
pub fn button_states(
    play_profiles: &PlayProfiles,
    settings: &RetailOptionsProfile,
    selected: Option<usize>,
) -> [ProfileButtonState; 7] {
    use play_profiles_shell::*;
    match play_profiles.mode() {
        PlayProfilesMode::List => {
            let active_id = active_profile_id_in(play_profiles, settings);
            let picked = selected.and_then(|i| play_profiles.profiles().get(i));
            let can_use = picked.is_some_and(|p| !p.id.eq_ignore_ascii_case(active_id));
            let has_picked = picked.is_some();
            let can_rename = play_profiles.renaming_id().is_some()
                || picked.is_some_and(|p| !p.built_in_preset && !is_reserved_id(&p.id));
            let is_default = picked.is_some_and(|p| p.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID));
            let can_delete = picked.is_some_and(|p| !p.built_in_preset);
            let confirming = picked.is_some_and(|p| play_profiles.is_confirming_delete(&p.id));
            let delete_label = match (is_default, confirming) {
                (true, true) => "VERA:ProfileConfirmReset",
                (true, false) => "VERA:ProfileResetDefault",
                (false, true) => "VERA:ProfileConfirmDelete",
                (false, false) => "VERA:ProfileDelete",
            };
            [
                ProfileButtonState::shown(BTN_PRIMARY, "VERA:ProfileUse", "VERA:ProfileUseHelp", can_use),
                ProfileButtonState::shown(
                    BTN_CUSTOMIZE,
                    "VERA:ProfileCustomize",
                    "VERA:ProfileCustomizeHelp",
                    has_picked,
                ),
                ProfileButtonState::shown(
                    BTN_COPY,
                    "VERA:ProfileCopy",
                    "VERA:ProfileCopyHelp",
                    has_picked,
                ),
                if CLIPBOARD_SUPPORTED {
                    ProfileButtonState::shown(
                        BTN_SHARE,
                        "VERA:ProfileShare",
                        "VERA:ProfileShareHelp",
                        has_picked,
                    )
                } else {
                    ProfileButtonState::hidden(BTN_SHARE)
                },
                if CLIPBOARD_SUPPORTED {
                    ProfileButtonState::shown(
                        BTN_IMPORT,
                        "VERA:ProfileImport",
                        "VERA:ProfileImportHelp",
                        true,
                    )
                } else {
                    ProfileButtonState::hidden(BTN_IMPORT)
                },
                if can_delete {
                    ProfileButtonState::shown(BTN_DELETE, delete_label, "VERA:ProfileDeleteHelp", true)
                } else {
                    ProfileButtonState::hidden(BTN_DELETE)
                },
                if can_rename {
                    ProfileButtonState::shown(
                        BTN_RENAME,
                        "VERA:ProfileRename",
                        "VERA:ProfileRenameHelp",
                        true,
                    )
                } else {
                    ProfileButtonState::hidden(BTN_RENAME)
                },
            ]
        }
        PlayProfilesMode::Customize => {
            let tab = play_profiles.customize_tab();
            [
                ProfileButtonState::shown(
                    BTN_PRIMARY,
                    "VERA:ProfileTabSkirmishMenu",
                    "VERA:ProfileTabSkirmishMenuHelp",
                    tab != CustomizeTab::SkirmishMenu,
                ),
                ProfileButtonState::shown(
                    BTN_CUSTOMIZE,
                    "VERA:ProfileTabOptionsMenu",
                    "VERA:ProfileTabOptionsMenuHelp",
                    tab != CustomizeTab::OptionsMenu,
                ),
                ProfileButtonState::shown(
                    BTN_COPY,
                    "VERA:ProfileTabSettings",
                    "VERA:ProfileTabSettingsHelp",
                    tab != CustomizeTab::Settings,
                ),
                if tab == CustomizeTab::Settings {
                    ProfileButtonState::shown(
                        BTN_SHARE,
                        play_profiles.category().label_key(),
                        "VERA:ProfileCategoryFilterHelp",
                        true,
                    )
                } else {
                    ProfileButtonState::hidden(BTN_SHARE)
                },
                ProfileButtonState::hidden(BTN_IMPORT),
                ProfileButtonState::hidden(BTN_DELETE),
                ProfileButtonState::hidden(BTN_RENAME),
            ]
        }
    }
}

pub fn filtered_specs_with_strings(
    play_profiles: &PlayProfiles,
    strings: &Strings,
) -> Vec<&'static SettingSpec> {
    play_profiles.filtered_specs(|key| resolve_text(strings, key))
}

pub fn customize_row_count(play_profiles: &PlayProfiles, strings: &Strings) -> usize {
    match play_profiles.customize_tab() {
        CustomizeTab::OptionsMenu => OptionsControlKey::ALL.len(),
        CustomizeTab::SkirmishMenu | CustomizeTab::Settings => {
            filtered_specs_with_strings(play_profiles, strings).len()
        }
    }
}

/// Resolve a `VERA:` / `GUI:` / `STT:` key cleanly using VERA's i18n table or retail CSF.
pub fn resolve_text(strings: &Strings, key: &str) -> String {
    if key.starts_with("VERA:") {
        tr(key)
    } else {
        strings.label(key, key)
    }
}

/// Synchronize the Play Profiles widget tree, list geometry, and edit box visibility.
pub fn sync_page(
    gpu: &GpuContext,
    play_profiles: &PlayProfiles,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    select_override: Option<usize>,
    reveal: bool,
) -> PlayProfilesLayout {
    let layout = play_profiles_layout(gpu, shell_layout.wide());
    let with_edit = play_profiles.shows_edit_box();
    let list_rect = layout.list_rect(with_edit);
    dialogs.ensure_active(play_profiles_shell::DIALOG);
    dialogs.set_scale(layout.page.scale);
    if let Some(root) = dialogs.root_in(play_profiles_shell::DIALOG) {
        crate::ui::shell::page::ensure_built(
            dialogs.gui_mut(),
            root,
            play_profiles_shell::nodes,
        );
        crate::ui::shell::page::set(
            dialogs.gui_mut(),
            root,
            play_profiles_shell::EDIT_ID,
            vera20k_gui::Prop::Visible,
            vera20k_gui::Value::Bool(with_edit),
        );
        let edit_text = if play_profiles.mode() == PlayProfilesMode::Customize {
            play_profiles.search().to_owned()
        } else {
            play_profiles.rename_draft().to_owned()
        };
        if let Some(edit_node) = dialogs
            .gui()
            .find_id(root, i32::from(play_profiles_shell::EDIT_ID))
        {
            let current = match dialogs.gui().get(edit_node, vera20k_gui::Prop::Text) {
                Ok(Some(vera20k_gui::Value::Text(t))) => t.as_str(),
                _ => "",
            };
            if current != edit_text {
                let _ = dialogs.gui_mut().set(
                    edit_node,
                    vera20k_gui::Prop::Text,
                    vera20k_gui::Value::Text(edit_text),
                );
            }
        }
    }
    let rows = match play_profiles.mode() {
        PlayProfilesMode::List => play_profiles.profiles().len(),
        PlayProfilesMode::Customize => {
            find_family_list(dialogs, play_profiles_shell::DIALOG)
                .and_then(|node| dialogs.gui().list_view(node).map(|v| v.rows))
                .unwrap_or(crate::util::play_profiles::SETTING_SPECS.len())
        }
    };
    let current_selected = select_override.or_else(|| selected_row(dialogs));
    let clamped_selected = current_selected
        .filter(|&i| i < rows)
        .or_else(|| (rows > 0).then_some(0));
    let built = find_family_list(dialogs, play_profiles_shell::DIALOG).is_none();
    let node = family_list_node(
        dialogs,
        play_profiles_shell::DIALOG,
        list_rect,
        (rows, clamped_selected, 0),
    );
    if let Some(node) = node {
        let gui = dialogs.gui_mut();
        crate::ui::shell::page::set_if_changed(
            gui,
            node,
            vera20k_gui::Prop::Id,
            vera20k_gui::Value::Int(play_profiles_shell::LIST_ID),
        );
        if (built || reveal)
            && let Some(row) = clamped_selected
        {
            let _ = gui.ensure_row_visible(node, row);
        }
    }
    layout
}

fn update_list_rows(
    dialogs: &mut DialogController,
    rows: usize,
    selected: Option<usize>,
    reveal: bool,
) {
    let Some(node) = find_family_list(dialogs, play_profiles_shell::DIALOG) else {
        return;
    };
    let clamped = selected
        .filter(|&i| i < rows)
        .or_else(|| (rows > 0).then_some(0));
    let gui = dialogs.gui_mut();
    let current = gui.list_view(node).map_or(0, |view| view.top);
    set_family_list(gui, node, rows, clamped, if reveal { 0 } else { current });
    if let Some(row) = clamped
        && reveal
    {
        let _ = gui.ensure_row_visible(node, row);
    } else {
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

fn focus_edit_box(dialogs: &mut DialogController) {
    let Some(root) = dialogs.root_in(play_profiles_shell::DIALOG) else {
        return;
    };
    if let Some(edit) = dialogs
        .gui()
        .find_id(root, i32::from(play_profiles_shell::EDIT_ID))
    {
        let _ = dialogs.gui_mut().set_focus(Some(edit));
    }
}

fn blur_edit_box(dialogs: &mut DialogController) {
    let Some(root) = dialogs.root_in(play_profiles_shell::DIALOG) else {
        return;
    };
    if let Some(edit) = dialogs
        .gui()
        .find_id(root, i32::from(play_profiles_shell::EDIT_ID))
        && dialogs.gui().focus() == Some(edit)
    {
        let _ = dialogs.gui_mut().set_focus(None);
    }
}

fn read_edit_text(dialogs: &DialogController) -> String {
    let Some(root) = dialogs.root_in(play_profiles_shell::DIALOG) else {
        return String::new();
    };
    let Some(edit) = dialogs
        .gui()
        .find_id(root, i32::from(play_profiles_shell::EDIT_ID))
    else {
        return String::new();
    };
    match dialogs.gui().get(edit, vera20k_gui::Prop::Text) {
        Ok(Some(vera20k_gui::Value::Text(text))) => text.clone(),
        _ => String::new(),
    }
}

pub fn handle_play_profiles_wheel(
    gpu: &GpuContext,
    play_profiles: &PlayProfiles,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lines: f32,
) {
    sync_page(gpu, play_profiles, dialogs, shell_layout, None, false);
    let Some(node) = find_family_list(dialogs, play_profiles_shell::DIALOG) else {
        return;
    };
    let now = dialogs.now();
    let gui = dialogs.gui_mut();
    let _ = gui.set(
        node,
        vera20k_gui::Prop::WheelStep,
        vera20k_gui::Value::Int(1),
    );
    gui.wheel_list(node, crate::ui::shell::page::wheel_rows(lines), now);
    gui.drain_events();
}

/// Row index currently under `(cx, cy)` inside the Play Profiles list content area.
pub fn hovered_list_row(dialogs: &DialogController, cx: i32, cy: i32) -> Option<usize> {
    hit_list_row(dialogs, cx, cy).map(|(row, _)| row)
}

/// Hit-test a point inside the Play Profiles list's content rows (explicitly
/// excluding the scrollbar, frame borders, and empty space below the last row).
fn hit_list_row(dialogs: &DialogController, cx: i32, cy: i32) -> Option<(usize, RectPx)> {
    let node = find_family_list(dialogs, play_profiles_shell::DIALOG)?;
    let gui = dialogs.gui();
    let geometry = gui.list_geometry(node)?;
    let view = gui.list_view(node)?;
    if !geometry.content.contains(cx, cy) || geometry.metrics.row_h <= 0 {
        return None;
    }
    let rel_y = cy - geometry.content.y;
    if rel_y < 0 {
        return None;
    }
    let visible_index = (rel_y / geometry.metrics.row_h) as usize;
    let row_index = view.top.saturating_add(visible_index);
    if visible_index >= geometry.visible_rows || row_index >= view.rows {
        return None;
    }
    let row_rect = geometry.row(visible_index);
    row_rect.contains(cx, cy).then_some((row_index, row_rect))
}

/// Apply live side effects whenever an active profile is switched or edited.
#[allow(clippy::too_many_arguments)]
fn apply_live_side_effects(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    settings: &RetailOptionsProfile,
    session: crate::skirmish_launch::SessionOptions,
) {
    skirmish_shell.set_session(session);
    if !session.bases {
        skirmish_shell.set_short_game(false);
    }
    multiplayer_shell_runtime.sync_skirmish_session_options(session);
    persist::sync_process_assets_from_options(settings, process_assets);

    // Sync presentation projections that are seeded once at startup rather than re-read per match.
    {
        let in_game = match_presentation.in_game_options_mut();
        in_game.tooltips = settings.tooltips();
        in_game.unit_action_lines = settings.unit_action_lines();
        in_game.show_hidden = settings.show_hidden();
        in_game.scroll_rate = settings.scroll_rate().max(0) as u32;
        in_game.detail_level = settings.detail_level().clamp(0, OPTIONS_DETAIL_MAX as i32) as u32;
    }
    match_presentation.tooltips_mut().set_enabled(settings.tooltips());
    match_presentation
        .effects_mut()
        .target_lines_mut()
        .set_unit_action_lines_enabled(settings.unit_action_lines());
    platform.choose_cursor_lock(settings.lock_cursor());
    crate::app::renderer_state::sync_zoom_pass(platform, renderer, settings);

    shell_layout.latch(settings);
    let _ = super::shell_skirmish::ensure_skirmish_shell_chrome(
        renderer,
        shell_art,
        process_assets,
        settings,
    );
    if play_profiles.is_open() {
        let _ = sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout, None, false);
    }
}

/// Handle a left-button pointer move/press/release on the Play Profiles page.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn handle_play_profiles_mouse(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    shell_layout: &mut ShellLayout,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &mut RetailOptionsProfile,
    down: Option<bool>,
) -> Option<PlayProfilesAction> {
    let layout = sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout, None, false);
    if play_profiles.mode() == PlayProfilesMode::Customize {
        let count = customize_row_count(play_profiles, strings);
        update_list_rows(dialogs, count, selected_row(dialogs), false);
    }
    let selected = selected_row(dialogs);
    let buttons = button_states(play_profiles, settings, selected);
    let enabled: [(u16, bool); 7] = buttons.map(|b| (b.id, b.enabled));
    let show_edit = play_profiles.shows_edit_box();
    let show_button = |id| buttons.iter().any(|b| b.id == id && b.visible);
    let rect_of = |id| layout.rect_of(id, show_edit, show_button);
    let mut sounds = UiSounds::default();
    let pressed = super::shell_main_menu::screen_page_pointer(
        chrome,
        dialogs,
        input,
        &mut sounds,
        play_profiles_shell::DIALOG,
        play_profiles_shell::nodes,
        rect_of,
        &enabled,
        down,
    );

    if down == Some(true) {
        play_profiles.note_selected_row(selected_row(dialogs));
    }

    let (cx, cy) = input.cursor_px();
    if down == Some(true) {
        if play_profiles.shows_edit_box() && layout.edit.contains(cx, cy) {
            play_profiles.clear_confirm_delete();
            focus_edit_box(dialogs);
        } else if let Some((row, _)) = hit_list_row(dialogs, cx, cy) {
            if play_profiles.renaming_id().is_some() {
                play_profiles.cancel_rename();
                blur_edit_box(dialogs);
                let _ = sync_page(
                    &renderer.gpu,
                    play_profiles,
                    dialogs,
                    shell_layout,
                    Some(row),
                    false,
                );
            } else {
                blur_edit_box(dialogs);
                match play_profiles.mode() {
                    PlayProfilesMode::List => {
                        let now_ms = dialogs.now();
                        if play_profiles.note_row_click(row, now_ms)
                            && activate_selected(
                                platform,
                                config,
                                renderer,
                                shell_art,
                                shell_layout,
                                skirmish_shell,
                                multiplayer_shell_runtime,
                                match_presentation,
                                play_profiles,
                                dialogs,
                                process_assets,
                                settings,
                                row,
                            )
                        {
                            sounds.push(UiSound::GuiMainButton);
                        }
                    }
                    PlayProfilesMode::Customize => {
                        // Single-click anywhere on a row toggles/steps forward immediately.
                        let toggled = toggle_customize_row(
                            platform,
                            config,
                            renderer,
                            shell_art,
                            shell_layout,
                            skirmish_shell,
                            multiplayer_shell_runtime,
                            match_presentation,
                            play_profiles,
                            dialogs,
                            process_assets,
                            strings,
                            settings,
                            row,
                            true,
                        );
                        if toggled {
                            sounds.push(UiSound::GuiCheckbox);
                        }
                    }
                }
            }
        }
    }

    play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
    let action = pressed.and_then(|id| {
        if id != play_profiles_shell::BTN_DELETE {
            play_profiles.clear_confirm_delete();
        }
        if play_profiles.renaming_id().is_some()
            && id != play_profiles_shell::BTN_RENAME
            && id != play_profiles_shell::BACK
        {
            play_profiles.cancel_rename();
            blur_edit_box(dialogs);
            let _ = sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout, None, false);
        }
        dispatch_button(
            platform,
            config,
            renderer,
            shell_art,
            shell_layout,
            skirmish_shell,
            multiplayer_shell_runtime,
            match_presentation,
            play_profiles,
            dialogs,
            process_assets,
            strings,
            settings,
            id,
        )
    });
    platform.window.request_redraw();
    action
}

/// Handle a right-click press on Play Profiles: steps a range/choice setting
/// backward in Customize → Settings (avoids 20-click forward wraps).
#[allow(clippy::too_many_arguments)]
pub fn handle_play_profiles_right_click(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    shell_layout: &mut ShellLayout,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &mut RetailOptionsProfile,
) {
    if play_profiles.mode() != PlayProfilesMode::Customize
        || play_profiles.customize_tab() != CustomizeTab::Settings
    {
        return;
    }
    if play_profiles.is_open() {
        let _ = sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout, None, false);
    }
    let (cx, cy) = input.cursor_px();
    let Some((row, _)) = hit_list_row(dialogs, cx, cy) else {
        return;
    };
    let count = filtered_specs_with_strings(play_profiles, strings).len();
    update_list_rows(dialogs, count, Some(row), false);
    if step_selected_value(
        platform,
        config,
        renderer,
        shell_art,
        shell_layout,
        skirmish_shell,
        multiplayer_shell_runtime,
        match_presentation,
        play_profiles,
        dialogs,
        process_assets,
        strings,
        settings,
        row,
        false,
    ) {
        let mut sounds = UiSounds::default();
        sounds.push(UiSound::GuiCheckbox);
        play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
        platform.window.request_redraw();
    }
}

/// Handle a key press or text input (including Android soft-keyboard / desktop IME commits)
/// on the Play Profiles page.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn handle_play_profiles_key(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    settings: &mut RetailOptionsProfile,
    code: Option<winit::keyboard::KeyCode>,
    text: Option<&str>,
) -> Option<PlayProfilesAction> {
    use winit::keyboard::KeyCode;

    let edit_focused = is_edit_focused(play_profiles, dialogs);
    let modifiers = platform.modifiers.live();
    let shortcut = modifiers.control_key() || modifiers.super_key();
    let alt = modifiers.alt_key();

    match code {
        Some(KeyCode::Escape) => {
            if play_profiles.renaming_id().is_some() {
                play_profiles.cancel_rename();
                blur_edit_box(dialogs);
                let _ = sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout, None, false);
                platform.window.request_redraw();
                return None;
            }
            if play_profiles.mode() == PlayProfilesMode::Customize {
                // First Escape clears an active search query; second Escape leaves Customize.
                if !play_profiles.search().is_empty() {
                    play_profiles.set_search(String::new());
                    let count = customize_row_count(play_profiles, strings);
                    let _ = sync_page(
                        &renderer.gpu,
                        play_profiles,
                        dialogs,
                        shell_layout,
                        Some(0),
                        true,
                    );
                    update_list_rows(dialogs, count, (count > 0).then_some(0), true);
                    platform.window.request_redraw();
                    return None;
                }
                leave_customize_view(
                    config,
                    &renderer.gpu,
                    shell_layout,
                    skirmish_shell,
                    play_profiles,
                    dialogs,
                    settings,
                );
                platform.window.request_redraw();
                return None;
            }
            if selected_row(dialogs)
                .and_then(|i| play_profiles.profiles().get(i))
                .is_some_and(|p| play_profiles.is_confirming_delete(&p.id))
            {
                play_profiles.clear_confirm_delete();
                play_profiles.set_status_notice(None);
                platform.window.request_redraw();
                return None;
            }
            return Some(back_action_for(play_profiles));
        }
        Some(KeyCode::Tab) if play_profiles.shows_edit_box() => {
            if edit_focused {
                blur_edit_box(dialogs);
            } else {
                focus_edit_box(dialogs);
            }
            platform.window.request_redraw();
            return None;
        }
        Some(KeyCode::Enter | KeyCode::NumpadEnter) => {
            if play_profiles.renaming_id().is_some() {
                let draft = read_edit_text(dialogs);
                commit_rename(
                    config,
                    &renderer.gpu,
                    shell_layout,
                    skirmish_shell,
                    play_profiles,
                    dialogs,
                    settings,
                    &draft,
                );
                blur_edit_box(dialogs);
                platform.window.request_redraw();
                return None;
            }
            if let Some(row) = selected_row(dialogs) {
                match play_profiles.mode() {
                    PlayProfilesMode::List => {
                        let _ = activate_selected(
                            platform,
                            config,
                            renderer,
                            shell_art,
                            shell_layout,
                            skirmish_shell,
                            multiplayer_shell_runtime,
                            match_presentation,
                            play_profiles,
                            dialogs,
                            process_assets,
                            settings,
                            row,
                        );
                    }
                    PlayProfilesMode::Customize => {
                        let _ = toggle_customize_row(
                            platform,
                            config,
                            renderer,
                            shell_art,
                            shell_layout,
                            skirmish_shell,
                            multiplayer_shell_runtime,
                            match_presentation,
                            play_profiles,
                            dialogs,
                            process_assets,
                            strings,
                            settings,
                            row,
                            true,
                        );
                    }
                }
                platform.window.request_redraw();
                return None;
            }
        }
        Some(KeyCode::Space)
            if !edit_focused && play_profiles.mode() == PlayProfilesMode::Customize =>
        {
            if let Some(row) = selected_row(dialogs) {
                let _ = toggle_customize_row(
                    platform,
                    config,
                    renderer,
                    shell_art,
                    shell_layout,
                    skirmish_shell,
                    multiplayer_shell_runtime,
                    match_presentation,
                    play_profiles,
                    dialogs,
                    process_assets,
                    strings,
                    settings,
                    row,
                    true,
                );
                platform.window.request_redraw();
            }
            return None;
        }
        Some(key @ (KeyCode::ArrowLeft | KeyCode::ArrowRight))
            if !edit_focused
                && play_profiles.mode() == PlayProfilesMode::Customize
                && play_profiles.customize_tab() == CustomizeTab::Settings =>
        {
            if let Some(row) = selected_row(dialogs) {
                let forward = key == KeyCode::ArrowRight;
                let _ = step_selected_value(
                    platform,
                    config,
                    renderer,
                    shell_art,
                    shell_layout,
                    skirmish_shell,
                    multiplayer_shell_runtime,
                    match_presentation,
                    play_profiles,
                    dialogs,
                    process_assets,
                    strings,
                    settings,
                    row,
                    forward,
                );
                platform.window.request_redraw();
            }
            return None;
        }
        Some(KeyCode::Backspace | KeyCode::Delete)
            if !edit_focused
                && play_profiles.mode() == PlayProfilesMode::Customize
                && play_profiles.customize_tab() == CustomizeTab::Settings =>
        {
            if let Some(row) = selected_row(dialogs) {
                let _ = reset_selected_setting_to_default(
                    platform,
                    config,
                    renderer,
                    shell_art,
                    shell_layout,
                    skirmish_shell,
                    multiplayer_shell_runtime,
                    match_presentation,
                    play_profiles,
                    dialogs,
                    process_assets,
                    strings,
                    settings,
                    row,
                );
                platform.window.request_redraw();
            }
            return None;
        }
        Some(key @ (KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::PageUp | KeyCode::PageDown))
            if play_profiles.renaming_id().is_none() =>
        {
            let count = match play_profiles.mode() {
                PlayProfilesMode::List => play_profiles.profiles().len(),
                PlayProfilesMode::Customize => customize_row_count(play_profiles, strings),
            };
            if count > 0 {
                let page_step = find_family_list(dialogs, play_profiles_shell::DIALOG)
                    .and_then(|node| dialogs.gui().list_geometry(node))
                    .map(|g| g.visible_rows.max(1))
                    .unwrap_or(6);
                let current = selected_row(dialogs).unwrap_or(0);
                let next = match key {
                    KeyCode::ArrowUp => current.saturating_sub(1),
                    KeyCode::ArrowDown => (current + 1).min(count - 1),
                    KeyCode::PageUp => current.saturating_sub(page_step),
                    KeyCode::PageDown => current.saturating_add(page_step).min(count - 1),
                    _ => current,
                };
                update_list_rows(dialogs, count, Some(next), true);
                play_profiles.note_selected_row(Some(next));
                platform.window.request_redraw();
            }
            return None;
        }
        Some(KeyCode::KeyV) if shortcut && !alt && CLIPBOARD_SUPPORTED => {
            if edit_focused {
                if let Some(clip) = platform.clipboard.text() {
                    let filtered: String = clip.chars().filter(|c| !c.is_control()).collect();
                    if !filtered.is_empty() {
                        dialogs.on_input(vera20k_gui::InputEvent::Text(filtered));
                        sync_edit_text_after_input(play_profiles, dialogs, strings);
                        platform.window.request_redraw();
                    }
                }
            } else if play_profiles.mode() == PlayProfilesMode::List {
                import_from_clipboard(
                    platform,
                    config,
                    skirmish_shell,
                    play_profiles,
                    dialogs,
                    settings,
                );
                platform.window.request_redraw();
            }
            return None;
        }
        _ => {}
    }

    if edit_focused && !shortcut && !alt {
        let mut forwarded = false;
        if let Some(gui_key) = code.and_then(map_edit_key) {
            dialogs.on_input(vera20k_gui::InputEvent::Key(gui_key));
            forwarded = true;
        }
        if let Some(text) = text {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if !filtered.is_empty() {
                dialogs.on_input(vera20k_gui::InputEvent::Text(filtered));
                forwarded = true;
            }
        }
        if forwarded {
            sync_edit_text_after_input(play_profiles, dialogs, strings);
            platform.window.request_redraw();
        }
    }
    None
}

fn sync_edit_text_after_input(
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    strings: &Strings,
) {
    dialogs.drain_events();
    let updated = read_edit_text(dialogs);
    if play_profiles.mode() == PlayProfilesMode::Customize {
        play_profiles.set_search(updated);
        let count = filtered_specs_with_strings(play_profiles, strings).len();
        update_list_rows(dialogs, count, (count > 0).then_some(0), true);
    } else if play_profiles.renaming_id().is_some() {
        play_profiles.set_rename_draft(updated);
    }
}

fn map_edit_key(code: winit::keyboard::KeyCode) -> Option<vera20k_gui::Key> {
    use winit::keyboard::KeyCode;
    Some(match code {
        KeyCode::Backspace => vera20k_gui::Key::Backspace,
        KeyCode::Delete => vera20k_gui::Key::Delete,
        KeyCode::ArrowLeft => vera20k_gui::Key::Left,
        KeyCode::ArrowRight => vera20k_gui::Key::Right,
        KeyCode::Home => vera20k_gui::Key::Home,
        KeyCode::End => vera20k_gui::Key::End,
        _ => return None,
    })
}

#[allow(clippy::too_many_arguments)]
fn dispatch_button(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    settings: &mut RetailOptionsProfile,
    id: u16,
) -> Option<PlayProfilesAction> {
    use play_profiles_shell::*;

    if id == BACK {
        if play_profiles.renaming_id().is_some() {
            play_profiles.cancel_rename();
            blur_edit_box(dialogs);
            let _ = sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout, None, false);
            return None;
        }
        if play_profiles.mode() == PlayProfilesMode::Customize {
            leave_customize_view(
                config,
                &renderer.gpu,
                shell_layout,
                skirmish_shell,
                play_profiles,
                dialogs,
                settings,
            );
            return None;
        }
        return Some(back_action_for(play_profiles));
    }

    match play_profiles.mode() {
        PlayProfilesMode::List => {
            let selected = selected_row(dialogs);
            match id {
                BTN_PRIMARY => {
                    if let Some(row) = selected {
                        let _ = activate_selected(
                            platform,
                            config,
                            renderer,
                            shell_art,
                            shell_layout,
                            skirmish_shell,
                            multiplayer_shell_runtime,
                            match_presentation,
                            play_profiles,
                            dialogs,
                            process_assets,
                            settings,
                            row,
                        );
                    }
                }
                BTN_CUSTOMIZE => {
                    if let Some(row) = selected {
                        let active_id = active_profile_id_in(play_profiles, settings).to_owned();
                        let is_active = play_profiles
                            .profiles()
                            .get(row)
                            .is_some_and(|p| p.id.eq_ignore_ascii_case(&active_id));
                        if play_profiles.enter_customize(row, is_active) {
                            blur_edit_box(dialogs);
                            let count = customize_row_count(play_profiles, strings);
                            let _ = sync_page(
                                &renderer.gpu,
                                play_profiles,
                                dialogs,
                                shell_layout,
                                Some(0),
                                true,
                            );
                            update_list_rows(dialogs, count, (count > 0).then_some(0), true);
                        }
                    }
                }
                BTN_COPY => {
                    if let Some(row) = selected {
                        copy_selected(config, skirmish_shell, play_profiles, dialogs, settings, row);
                    }
                }
                BTN_SHARE if CLIPBOARD_SUPPORTED => {
                    if let Some(profile) =
                        selected.and_then(|i| play_profiles.profiles().get(i)).cloned()
                    {
                        copy_share_code(platform, play_profiles, &profile);
                    }
                }
                BTN_IMPORT if CLIPBOARD_SUPPORTED => {
                    import_from_clipboard(
                        platform,
                        config,
                        skirmish_shell,
                        play_profiles,
                        dialogs,
                        settings,
                    );
                }
                BTN_DELETE => {
                    if let Some(row) = selected {
                        confirm_or_delete_selected(
                            platform,
                            config,
                            renderer,
                            shell_art,
                            shell_layout,
                            skirmish_shell,
                            multiplayer_shell_runtime,
                            match_presentation,
                            play_profiles,
                            dialogs,
                            process_assets,
                            settings,
                            row,
                        );
                    }
                }
                BTN_RENAME => {
                    if play_profiles.renaming_id().is_some() {
                        let draft = read_edit_text(dialogs);
                        commit_rename(
                            config,
                            &renderer.gpu,
                            shell_layout,
                            skirmish_shell,
                            play_profiles,
                            dialogs,
                            settings,
                            &draft,
                        );
                        blur_edit_box(dialogs);
                    } else if let Some(row) = selected
                        && play_profiles.begin_rename(row)
                    {
                        let _ = sync_page(
                            &renderer.gpu,
                            play_profiles,
                            dialogs,
                            shell_layout,
                            Some(row),
                            false,
                        );
                        focus_edit_box(dialogs);
                    }
                }
                _ => {}
            }
        }
        PlayProfilesMode::Customize => match id {
            BTN_PRIMARY => {
                play_profiles.set_customize_tab(CustomizeTab::SkirmishMenu);
                blur_edit_box(dialogs);
                let count = customize_row_count(play_profiles, strings);
                let _ = sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout, Some(0), true);
                update_list_rows(dialogs, count, (count > 0).then_some(0), true);
            }
            BTN_CUSTOMIZE => {
                play_profiles.set_customize_tab(CustomizeTab::OptionsMenu);
                blur_edit_box(dialogs);
                let count = customize_row_count(play_profiles, strings);
                let _ = sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout, Some(0), true);
                update_list_rows(dialogs, count, (count > 0).then_some(0), true);
            }
            BTN_COPY => {
                play_profiles.set_customize_tab(CustomizeTab::Settings);
                let count = customize_row_count(play_profiles, strings);
                let _ = sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout, Some(0), true);
                update_list_rows(dialogs, count, (count > 0).then_some(0), true);
            }
            BTN_SHARE if play_profiles.customize_tab() == CustomizeTab::Settings => {
                play_profiles.cycle_category();
                let count = customize_row_count(play_profiles, strings);
                update_list_rows(dialogs, count, (count > 0).then_some(0), true);
            }
            _ => {}
        },
    }
    None
}

fn leave_customize_view(
    config: &crate::app::config::Config,
    gpu: &GpuContext,
    shell_layout: &ShellLayout,
    skirmish_shell: &SkirmishShellState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    settings: &RetailOptionsProfile,
) {
    let edited_id = play_profiles.leave_customize();
    blur_edit_box(dialogs);
    play_profiles.reload(
        settings_dir_of(config.game_config()),
        config.active_mod_profile(),
        settings,
        skirmish_shell.session(),
    );
    let next_selected = edited_id
        .and_then(|id| {
            play_profiles
                .profiles()
                .iter()
                .position(|p| p.id.eq_ignore_ascii_case(&id))
        })
        .or(Some(0));
    play_profiles.note_selected_row(next_selected);
    let _ = sync_page(gpu, play_profiles, dialogs, shell_layout, next_selected, true);
    update_list_rows(dialogs, play_profiles.profiles().len(), next_selected, true);
}

/// Activate profile `row`. Returns `false` if it is already active (guarding Enter/double-click).
#[allow(clippy::too_many_arguments)]
fn activate_selected(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    settings: &mut RetailOptionsProfile,
    row: usize,
) -> bool {
    let Some(target) = play_profiles.profiles().get(row).cloned() else {
        return false;
    };
    let active_id = active_profile_id_in(play_profiles, settings);
    if target.id.eq_ignore_ascii_case(active_id) {
        return false;
    }
    let mut session = *skirmish_shell.session();
    let result = match settings_dir_of(config.game_config()) {
        Some(dir) => persist::switch_active_profile(
            dir,
            config.active_mod_profile(),
            &target,
            settings,
            &mut session,
        ),
        None => {
            persist::apply_portable_settings(&target, settings, &mut session);
            settings.set_active_profile_id(&target.id);
            Ok(())
        }
    };
    match result {
        Ok(()) => {
            apply_live_side_effects(
                platform,
                renderer,
                shell_art,
                shell_layout,
                skirmish_shell,
                multiplayer_shell_runtime,
                match_presentation,
                play_profiles,
                dialogs,
                process_assets,
                settings,
                session,
            );
            play_profiles.reload(
                settings_dir_of(config.game_config()),
                config.active_mod_profile(),
                settings,
                skirmish_shell.session(),
            );
            let display_name = persist::localized_profile_name(&target);
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileNoticeActivated",
                &[("name", &display_name)],
            )));
            true
        }
        Err(error) => {
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileSaveFailed",
                &[("error", &error.to_string())],
            )));
            false
        }
    }
}

fn copy_selected(
    config: &crate::app::config::Config,
    skirmish_shell: &SkirmishShellState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    settings: &RetailOptionsProfile,
    row: usize,
) {
    let Some(source) = play_profiles.profiles().get(row).cloned() else {
        return;
    };
    let Some(dir) = settings_dir_of(config.game_config()) else {
        return;
    };
    let active_id = active_profile_id_in(play_profiles, settings);
    let source_is_active_default = source.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID)
        && active_id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID);
    let new_name = unique_copy_name(
        play_profiles.profiles().iter().map(|p| p.name.as_str()),
        &source.name,
        "Copy",
    );
    let new_id = unique_custom_id(dir, &new_name);
    let mut copy = source.duplicate_as(&new_name, new_id.clone());
    if source_is_active_default {
        persist::snapshot_live_overrides_into_copy(&mut copy, settings, skirmish_shell.session());
    }
    match save_profile(dir, &copy) {
        Ok(_) => {
            play_profiles.reload(
                Some(dir),
                config.active_mod_profile(),
                settings,
                skirmish_shell.session(),
            );
            let pos = play_profiles
                .profiles()
                .iter()
                .position(|p| p.id == new_id);
            update_list_rows(dialogs, play_profiles.profiles().len(), pos, true);
            play_profiles.note_selected_row(pos);
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileNoticeCloned",
                &[("name", &copy.name)],
            )));
        }
        Err(error) => {
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileSaveFailed",
                &[("error", &error.to_string())],
            )));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_rename(
    config: &crate::app::config::Config,
    gpu: &GpuContext,
    shell_layout: &ShellLayout,
    skirmish_shell: &SkirmishShellState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    settings: &RetailOptionsProfile,
    draft: &str,
) {
    let Some(old_id) = play_profiles.renaming_id().map(str::to_owned) else {
        return;
    };
    play_profiles.cancel_rename();
    let new_name = sanitize_line(draft, MAX_NAME_CHARS);
    if new_name.is_empty() {
        let _ = sync_page(gpu, play_profiles, dialogs, shell_layout, None, false);
        return;
    }
    let Some(dir) = settings_dir_of(config.game_config()) else {
        let _ = sync_page(gpu, play_profiles, dialogs, shell_layout, None, false);
        return;
    };
    let Some(mut profile) = play_profiles
        .profiles()
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(&old_id))
        .cloned()
    else {
        let _ = sync_page(gpu, play_profiles, dialogs, shell_layout, None, false);
        return;
    };
    if profile.built_in_preset || is_reserved_id(&profile.id) {
        let _ = sync_page(gpu, play_profiles, dialogs, shell_layout, None, false);
        return;
    }
    profile.name = new_name.clone();
    match save_profile(dir, &profile) {
        Ok(_) => {
            play_profiles.reload(
                Some(dir),
                config.active_mod_profile(),
                settings,
                skirmish_shell.session(),
            );
            let pos = play_profiles
                .profiles()
                .iter()
                .position(|p| p.id.eq_ignore_ascii_case(&old_id));
            let _ = sync_page(gpu, play_profiles, dialogs, shell_layout, pos, true);
            update_list_rows(dialogs, play_profiles.profiles().len(), pos, true);
            play_profiles.note_selected_row(pos);
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileNoticeRenamed",
                &[("name", &new_name)],
            )));
        }
        Err(error) => {
            let _ = sync_page(gpu, play_profiles, dialogs, shell_layout, None, false);
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileSaveFailed",
                &[("error", &error.to_string())],
            )));
        }
    }
}

/// Two-click confirmation guard for Delete / Reset Default.
#[allow(clippy::too_many_arguments)]
fn confirm_or_delete_selected(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    settings: &mut RetailOptionsProfile,
    row: usize,
) {
    let Some(picked) = play_profiles.profiles().get(row).cloned() else {
        return;
    };
    if picked.built_in_preset {
        return;
    }
    let now_ms = dialogs.now();
    if !play_profiles.is_confirming_delete(&picked.id) {
        play_profiles.arm_confirm_delete(picked.id.clone(), now_ms);
        let notice = if picked.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
            tr("VERA:ProfileNoticeConfirmReset")
        } else {
            tr_fill("VERA:ProfileNoticeConfirmDelete", &[("name", &picked.name)])
        };
        play_profiles.set_status_notice(Some(notice));
        return;
    }
    if !play_profiles.confirm_delete_ready(&picked.id, now_ms) {
        return;
    }
    play_profiles.clear_confirm_delete();
    delete_or_reset_selected(
        platform,
        config,
        renderer,
        shell_art,
        shell_layout,
        skirmish_shell,
        multiplayer_shell_runtime,
        match_presentation,
        play_profiles,
        dialogs,
        process_assets,
        settings,
        row,
    );
}

#[allow(clippy::too_many_arguments)]
fn delete_or_reset_selected(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    settings: &mut RetailOptionsProfile,
    row: usize,
) {
    let Some(picked) = play_profiles.profiles().get(row).cloned() else {
        return;
    };
    if picked.built_in_preset {
        return;
    }
    let Some(dir) = settings_dir_of(config.game_config()) else {
        return;
    };

    if picked.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        let mut session = *skirmish_shell.session();
        match persist::reset_default_profile(
            dir,
            config.active_mod_profile(),
            settings,
            &mut session,
        ) {
            Ok(was_active) => {
                if was_active {
                    apply_live_side_effects(
                        platform,
                        renderer,
                        shell_art,
                        shell_layout,
                        skirmish_shell,
                        multiplayer_shell_runtime,
                        match_presentation,
                        play_profiles,
                        dialogs,
                        process_assets,
                        settings,
                        session,
                    );
                }
                play_profiles.reload(
                    Some(dir),
                    config.active_mod_profile(),
                    settings,
                    skirmish_shell.session(),
                );
                let default_row = play_profiles
                    .profiles()
                    .iter()
                    .position(|p| p.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID))
                    .unwrap_or(0);
                update_list_rows(
                    dialogs,
                    play_profiles.profiles().len(),
                    Some(default_row),
                    true,
                );
                play_profiles.note_selected_row(Some(default_row));
                play_profiles.set_status_notice(Some(tr("VERA:ProfileNoticeReset")));
            }
            Err(error) => {
                play_profiles.set_status_notice(Some(tr_fill(
                    "VERA:ProfileSaveFailed",
                    &[("error", &error.to_string())],
                )));
            }
        }
        return;
    }

    let mut session = *skirmish_shell.session();
    match persist::delete_profile_and_switch_if_active(
        dir,
        config.active_mod_profile(),
        &picked,
        settings,
        &mut session,
    ) {
        Ok((true, switched_live)) => {
            if switched_live {
                apply_live_side_effects(
                    platform,
                    renderer,
                    shell_art,
                    shell_layout,
                    skirmish_shell,
                    multiplayer_shell_runtime,
                    match_presentation,
                    play_profiles,
                    dialogs,
                    process_assets,
                    settings,
                    session,
                );
            }
            play_profiles.reload(
                Some(dir),
                config.active_mod_profile(),
                settings,
                skirmish_shell.session(),
            );
            let next = row.min(play_profiles.profiles().len().saturating_sub(1));
            update_list_rows(dialogs, play_profiles.profiles().len(), Some(next), true);
            play_profiles.note_selected_row(Some(next));
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileNoticeDeleted",
                &[("name", &picked.name)],
            )));
        }
        Ok((false, _)) => {}
        Err(error) => {
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileSaveFailed",
                &[("error", &error.to_string())],
            )));
        }
    }
}

fn copy_share_code(
    platform: &mut PlatformState,
    play_profiles: &mut PlayProfiles,
    profile: &PlayProfile,
) {
    if !CLIPBOARD_SUPPORTED {
        return;
    }
    match profile.to_share_code() {
        Ok(code) => {
            if platform.clipboard.copy_text(&code) {
                play_profiles.set_status_notice(Some(tr("VERA:ProfileNoticeCodeCopied")));
            } else {
                play_profiles.set_status_notice(Some(tr("VERA:ProfileNoticeClipboardFailed")));
            }
        }
        Err(error) => {
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileSaveFailed",
                &[("error", &error.to_string())],
            )));
        }
    }
}

fn import_error_notice(error: &ProfileError) -> String {
    match error {
        ProfileError::TooLarge | ProfileError::HudLayoutTooLarge | ProfileError::TooLargeForShareCode => {
            tr("VERA:ProfileNoticeImportTooLarge")
        }
        ProfileError::UnsupportedVersion(_) => tr("VERA:ProfileNoticeImportVersion"),
        ProfileError::ShareCodeChecksumMismatch | ProfileError::InvalidShareCodePayload => {
            tr("VERA:ProfileNoticeImportChecksum")
        }
        ProfileError::InvalidShareCodePrefix
        | ProfileError::InvalidJson(_)
        | ProfileError::EmptyProfile => tr("VERA:ProfileNoticeImportBad"),
    }
}

fn import_from_clipboard(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    skirmish_shell: &SkirmishShellState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    settings: &RetailOptionsProfile,
) {
    if !CLIPBOARD_SUPPORTED {
        return;
    }
    let Some(raw) = platform.clipboard.text() else {
        play_profiles.set_status_notice(Some(tr("VERA:ProfileNoticeClipboardFailed")));
        return;
    };
    let trimmed = raw.trim();
    let parsed = if trimmed.starts_with('{') {
        PlayProfile::from_clipboard_json_bytes(trimmed.as_bytes())
    } else {
        PlayProfile::from_share_code(trimmed)
            .or_else(|share_err| match share_err {
                ProfileError::InvalidShareCodePrefix => {
                    PlayProfile::from_clipboard_json_bytes(trimmed.as_bytes())
                }
                other => Err(other),
            })
    };
    let mut imported = match parsed {
        Ok(profile) => profile,
        Err(error) => {
            play_profiles.set_status_notice(Some(import_error_notice(&error)));
            return;
        }
    };
    let Some(dir) = settings_dir_of(config.game_config()) else {
        return;
    };
    imported.id = unique_custom_id(dir, &imported.name);
    imported.built_in_preset = false;
    match save_profile(dir, &imported) {
        Ok(_) => {
            let new_id = imported.id.clone();
            let new_name = imported.name.clone();
            play_profiles.reload(
                Some(dir),
                config.active_mod_profile(),
                settings,
                skirmish_shell.session(),
            );
            let pos = play_profiles
                .profiles()
                .iter()
                .position(|p| p.id == new_id);
            update_list_rows(dialogs, play_profiles.profiles().len(), pos, true);
            play_profiles.note_selected_row(pos);
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileNoticeImported",
                &[("name", &new_name)],
            )));
        }
        Err(error) => {
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileSaveFailed",
                &[("error", &error.to_string())],
            )));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_editing_change(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    settings: &mut RetailOptionsProfile,
    change: persist::EditChange,
    extra_notice: Option<String>,
) {
    let Some(dir) = settings_dir_of(config.game_config()) else {
        return;
    };
    let was_active = play_profiles.editing_is_active();
    let Some(editing) = play_profiles.editing_mut() else {
        return;
    };
    let mut session = *skirmish_shell.session();
    match persist::save_edited_profile(
        dir,
        config.active_mod_profile(),
        editing,
        was_active,
        change,
        settings,
        &mut session,
    ) {
        Ok(outcome) => {
            let cloned_name = outcome.cloned.then(|| editing.name.clone());
            // Keep the loaded profile list synchronized right away when a clone is created
            // so active-id lookups and subsequent edits never go stale.
            if outcome.cloned {
                play_profiles.reload(Some(dir), config.active_mod_profile(), settings, &session);
            }
            if outcome.applied_live {
                apply_live_side_effects(
                    platform,
                    renderer,
                    shell_art,
                    shell_layout,
                    skirmish_shell,
                    multiplayer_shell_runtime,
                    match_presentation,
                    play_profiles,
                    dialogs,
                    process_assets,
                    settings,
                    session,
                );
            }
            if let Some(name) = cloned_name {
                play_profiles.set_status_notice(Some(tr_fill(
                    "VERA:ProfileNoticeCloned",
                    &[("name", &name)],
                )));
            } else if extra_notice.is_some() {
                play_profiles.set_status_notice(extra_notice);
            }
        }
        Err(error) => {
            play_profiles.set_status_notice(Some(tr_fill(
                "VERA:ProfileSaveFailed",
                &[("error", &error.to_string())],
            )));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn toggle_customize_row(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    settings: &mut RetailOptionsProfile,
    row: usize,
    forward: bool,
) -> bool {
    match play_profiles.customize_tab() {
        CustomizeTab::SkirmishMenu => toggle_selected_pin(
            platform,
            config,
            renderer,
            shell_art,
            shell_layout,
            skirmish_shell,
            multiplayer_shell_runtime,
            match_presentation,
            play_profiles,
            dialogs,
            process_assets,
            strings,
            settings,
            row,
        ),
        CustomizeTab::OptionsMenu => toggle_selected_options_pin(
            platform,
            config,
            renderer,
            shell_art,
            shell_layout,
            skirmish_shell,
            multiplayer_shell_runtime,
            match_presentation,
            play_profiles,
            dialogs,
            process_assets,
            settings,
            row,
        ),
        CustomizeTab::Settings => step_selected_value(
            platform,
            config,
            renderer,
            shell_art,
            shell_layout,
            skirmish_shell,
            multiplayer_shell_runtime,
            match_presentation,
            play_profiles,
            dialogs,
            process_assets,
            strings,
            settings,
            row,
            forward,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn step_selected_value(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    settings: &mut RetailOptionsProfile,
    row: usize,
    forward: bool,
) -> bool {
    let specs = filtered_specs_with_strings(play_profiles, strings);
    let Some(spec) = specs.get(row).copied() else {
        return false;
    };
    let is_active = play_profiles.editing_is_active();
    let live_session = *skirmish_shell.session();
    let Some(editing) = play_profiles.editing() else {
        return false;
    };
    let current = persist::displayed_setting_value(editing, is_active, spec, settings, &live_session);
    let next = if forward {
        cycle_setting_value(spec, &current)
    } else {
        cycle_setting_value_backward(spec, &current)
    };
    commit_editing_change(
        platform,
        config,
        renderer,
        shell_art,
        shell_layout,
        skirmish_shell,
        multiplayer_shell_runtime,
        match_presentation,
        play_profiles,
        dialogs,
        process_assets,
        settings,
        persist::EditChange::SetSetting {
            key: spec.key,
            value: next,
        },
        None,
    );
    true
}

#[allow(clippy::too_many_arguments)]
fn reset_selected_setting_to_default(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    settings: &mut RetailOptionsProfile,
    row: usize,
) -> bool {
    let specs = filtered_specs_with_strings(play_profiles, strings);
    let Some(spec) = specs.get(row).copied() else {
        return false;
    };
    let default_val = spec.default.to_value();
    let is_active = play_profiles.editing_is_active();
    let live_session = *skirmish_shell.session();
    let Some(editing) = play_profiles.editing() else {
        return false;
    };
    let has_override = editing.settings.contains_key(spec.key);
    let live_differs = is_active
        && persist::displayed_setting_value(editing, true, spec, settings, &live_session)
            != default_val;
    if !has_override && !live_differs {
        return false;
    }
    commit_editing_change(
        platform,
        config,
        renderer,
        shell_art,
        shell_layout,
        skirmish_shell,
        multiplayer_shell_runtime,
        match_presentation,
        play_profiles,
        dialogs,
        process_assets,
        settings,
        persist::EditChange::UnsetSetting { key: spec.key },
        None,
    );
    true
}

#[allow(clippy::too_many_arguments)]
fn toggle_selected_pin(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    settings: &mut RetailOptionsProfile,
    row: usize,
) -> bool {
    let specs = filtered_specs_with_strings(play_profiles, strings);
    let Some(control) = specs.get(row).and_then(|spec| spec.skirmish_control) else {
        return false;
    };
    let Some(editing) = play_profiles.editing_mut() else {
        return false;
    };
    let now_visible = !editing.visible.shows_skirmish_control(control);
    editing
        .visible
        .set_skirmish_control_visible(control, now_visible);
    commit_editing_change(
        platform,
        config,
        renderer,
        shell_art,
        shell_layout,
        skirmish_shell,
        multiplayer_shell_runtime,
        match_presentation,
        play_profiles,
        dialogs,
        process_assets,
        settings,
        persist::EditChange::VisibilityOnly,
        None,
    );
    true
}

#[allow(clippy::too_many_arguments)]
fn toggle_selected_options_pin(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    shell_layout: &mut ShellLayout,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    match_presentation: &mut MatchPresentationState,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    settings: &mut RetailOptionsProfile,
    row: usize,
) -> bool {
    let Some(&control) = OptionsControlKey::ALL.get(row) else {
        return false;
    };
    let Some(editing) = play_profiles.editing_mut() else {
        return false;
    };
    let now_visible = !editing.visible.shows_options_control(control);
    editing
        .visible
        .set_options_control_visible(control, now_visible);
    commit_editing_change(
        platform,
        config,
        renderer,
        shell_art,
        shell_layout,
        skirmish_shell,
        multiplayer_shell_runtime,
        match_presentation,
        play_profiles,
        dialogs,
        process_assets,
        settings,
        persist::EditChange::VisibilityOnly,
        None,
    );
    true
}

#[cfg(all(test, tests_app_frontend_pages))]
mod tests {
    use super::*;
    use crate::skirmish_launch::SessionOptions;

    #[test]
    fn customize_button_states_reflect_all_three_tabs() {
        let mut play_profiles = PlayProfiles::default();
        let settings = RetailOptionsProfile::default();
        let skirmish = SessionOptions::default();
        play_profiles.open(None, None, &settings, &skirmish, PlayProfilesReturn::Options);
        assert!(play_profiles.enter_customize(0, true));

        // Opened from Options -> starts on OptionsMenu tab.
        let opts_buttons = button_states(&play_profiles, &settings, Some(0));
        assert!(opts_buttons[0].visible && opts_buttons[0].enabled); // Skirmish Menu
        assert!(opts_buttons[1].visible && !opts_buttons[1].enabled); // Options Menu (active)
        assert!(opts_buttons[2].visible && opts_buttons[2].enabled); // Settings
        assert!(!opts_buttons[3].visible); // Filter hidden outside Settings

        play_profiles.set_customize_tab(CustomizeTab::SkirmishMenu);
        let sk_buttons = button_states(&play_profiles, &settings, Some(0));
        assert!(sk_buttons[0].visible && !sk_buttons[0].enabled); // Skirmish Menu (active)
        assert!(sk_buttons[1].visible && sk_buttons[1].enabled); // Options Menu
        assert!(sk_buttons[2].visible && sk_buttons[2].enabled); // Settings
        assert!(!sk_buttons[3].visible);

        play_profiles.set_customize_tab(CustomizeTab::Settings);
        let set_buttons = button_states(&play_profiles, &settings, Some(0));
        assert!(set_buttons[0].visible && set_buttons[0].enabled); // Skirmish Menu
        assert!(set_buttons[1].visible && set_buttons[1].enabled); // Options Menu
        assert!(set_buttons[2].visible && !set_buttons[2].enabled); // Settings (active)
        assert!(set_buttons[3].visible && set_buttons[3].enabled); // Filter shown on Settings
    }
}
