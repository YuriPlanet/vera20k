//! Input and actions for the single Play Profiles editor. Profile choices
//! select a draft. The settings list only handles individual cell actions.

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
use crate::app::play_profiles::{PlayProfiles, PlayProfilesReturn, ProfileEdit};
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
    ADVANCED_PROFILE_ID, DEFAULT_PROFILE_ID, MAX_NAME_CHARS, PlayProfile, ProfileError,
    is_reserved_id, sanitize_line, save_profile, unique_copy_name, unique_custom_id,
};

/// Whether clipboard import/export is available on this target.
const CLIPBOARD_SUPPORTED: bool = cfg!(not(any(target_arch = "wasm32", target_os = "android")));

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

/// Open directly on the active profile's settings.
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
        return_to,
    );
    super::shell_movies_credits::show_shell_page(
        chrome,
        dialogs,
        ShellRoute::PlayProfiles,
        play_profiles_shell::DIALOG,
    );
    sync_page(gpu, play_profiles, dialogs, shell_layout);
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

/// Shared by the profile editor and both quick selectors.
#[allow(clippy::too_many_arguments)]
pub fn switch_profile_by_id(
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
) -> Result<Option<String>, String> {
    let settings_dir = settings_dir_of(config.game_config());
    let mod_ctx = config.active_mod_profile();
    let Some(target) = persist::available_profiles(settings_dir, mod_ctx, settings)
        .into_iter()
        .find(|p| p.id.eq_ignore_ascii_case(target_id))
    else {
        return Ok(None);
    };
    if target.id.eq_ignore_ascii_case(settings.active_profile_id()) {
        return Ok(None);
    }
    let mut session = *skirmish_shell.session();
    if let Some(dir) = settings_dir {
        persist::switch_active_profile(dir, mod_ctx, &target, settings, &mut session)
            .map_err(|error| tr_fill("VERA:ProfileSaveFailed", &[("error", &error.to_string())]))?;
    } else {
        persist::apply_portable_settings(&target, settings, &mut session);
        settings.set_active_profile_id(&target.id);
    }
    apply_live_side_effects(
        platform,
        settings_dir,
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
    persist::refresh_skirmish_profile_choices(settings_dir, mod_ctx, skirmish_shell, settings);
    let name = persist::localized_profile_name(&target);
    platform.window.request_redraw();
    Ok(Some(tr_fill(
        "VERA:ProfileNoticeActivated",
        &[("name", &name)],
    )))
}

/// Preserve the profile by ID if another window reordered the saved files.
pub fn refresh_play_profiles_page(
    config: &crate::app::config::Config,
    on_page: bool,
    play_profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    settings: &RetailOptionsProfile,
) {
    if !on_page || play_profiles.rename_draft().is_some() {
        return;
    }
    dialogs.gui_mut().close_popup();
    let id = play_profiles.editing().map(|p| p.id.clone());
    play_profiles.reload(
        settings_dir_of(config.game_config()),
        config.active_mod_profile(),
        settings,
        id.as_deref(),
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
        || !play_profiles.is_open()
        || !is_edit_focused(play_profiles, dialogs)
    {
        return None;
    }
    let layout = play_profiles_layout(gpu, shell_layout.wide());
    Some(layout.edit)
}

fn is_edit_focused(play_profiles: &PlayProfiles, dialogs: &DialogController) -> bool {
    play_profiles.is_open()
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
    const fn shown(
        id: u16,
        label_key: &'static str,
        help_key: &'static str,
        enabled: bool,
    ) -> Self {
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

pub fn button_states(
    profiles: &PlayProfiles,
    settings: &RetailOptionsProfile,
) -> [ProfileButtonState; 6] {
    use play_profiles_shell::*;
    let picked = profiles.editing();
    let active = profiles.is_active(settings);
    let can_rename = picked.is_some_and(|p| !p.built_in_preset && !is_reserved_id(&p.id));
    let can_delete = picked.is_some_and(|p| !p.built_in_preset);
    let reset = picked.is_some_and(|p| p.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID));
    let confirming = picked.is_some_and(|p| profiles.is_confirming_delete(&p.id));
    let delete_label = match (reset, confirming) {
        (true, true) => "VERA:ProfileConfirmReset",
        (true, false) => "VERA:ProfileResetDefault",
        (false, true) => "VERA:ProfileConfirmDelete",
        (false, false) => "VERA:ProfileDelete",
    };
    let use_label = if active {
        "VERA:ProfileActiveTag"
    } else {
        "VERA:ProfileUse"
    };
    [
        ProfileButtonState::shown(
            BTN_PRIMARY,
            use_label,
            if active {
                "VERA:ProfileStatusActive"
            } else {
                "VERA:ProfileUseHelp"
            },
            !active && picked.is_some(),
        ),
        ProfileButtonState::shown(
            BTN_COPY,
            "VERA:ProfileCopy",
            "VERA:ProfileCopyHelp",
            picked.is_some(),
        ),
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
        if CLIPBOARD_SUPPORTED {
            ProfileButtonState::shown(
                BTN_SHARE,
                "VERA:ProfileShare",
                "VERA:ProfileShareHelp",
                picked.is_some(),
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
    ]
}

/// Resolve a `VERA:` / `GUI:` / `STT:` key cleanly using VERA's i18n table or retail CSF.
pub fn resolve_text(strings: &Strings, key: &str) -> String {
    if key.starts_with("VERA:") {
        tr(key)
    } else {
        strings.label(key, key)
    }
}

fn sync_page(
    gpu: &GpuContext,
    profiles: &PlayProfiles,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
) -> PlayProfilesLayout {
    let layout = play_profiles_layout(gpu, shell_layout.wide());
    dialogs.ensure_active(play_profiles_shell::DIALOG);
    sync_editor(profiles, dialogs, &layout);
    layout
}

/// Picker, search and list stay on the same dialog for input and painting.
/// Only filtering changes row count. Changing profiles preserves the scroll.
pub fn sync_editor(
    profiles: &PlayProfiles,
    dialogs: &mut DialogController,
    layout: &PlayProfilesLayout,
) {
    use crate::ui::shell::page;
    use play_profiles_shell::{DIALOG, EDIT_ID, LIST_ID, PICKER};
    use vera20k_gui::{Prop, Value};
    dialogs.set_scale(layout.page.scale);
    let Some(root) = dialogs.root_in(DIALOG) else {
        return;
    };
    let gui = dialogs.gui_mut();
    page::ensure_built(gui, root, play_profiles_shell::nodes);
    page::set_text(gui, root, EDIT_ID, Prop::Text, profiles.edit_text());
    if let Some(node) = gui.find_id(root, PICKER.into()) {
        if !matches!(gui.get(node,Prop::Items), Ok(Some(Value::Items(labels))) if labels.as_slice()==profiles.picker_labels())
        {
            let _ = gui.set(
                node,
                Prop::Items,
                Value::Items(profiles.picker_labels().to_vec()),
            );
        }
        page::set_if_changed(
            gui,
            node,
            Prop::Selected,
            Value::Int(profiles.selected_index() as i32),
        );
        let name = profiles
            .editing()
            .map(persist::localized_profile_name)
            .unwrap_or_default();
        page::set_node_text(
            gui,
            node,
            Prop::Text,
            &tr_fill("VERA:ProfileEditing", &[("name", &name)]),
        );
    }
    let count = profiles.rows().len();
    if let Some(node) = family_list_node(dialogs, DIALOG, layout.list, (count, None, 0)) {
        page::set_if_changed(dialogs.gui_mut(), node, Prop::Id, Value::Int(LIST_ID));
        if dialogs
            .gui()
            .list_view(node)
            .is_some_and(|view| view.rows != count)
        {
            update_list_rows(dialogs, count, Some(0), true);
        }
    }
}

fn accept_picker(profiles: &mut PlayProfiles, dialogs: &mut DialogController) {
    use crate::ui::shell::page;
    use play_profiles_shell::{DIALOG, PICKER};
    let Some(root) = dialogs.root_in(DIALOG) else {
        return;
    };
    if let Some(index) = page::int(dialogs.gui(), root, PICKER, vera20k_gui::Prop::Selected)
        .and_then(|i| usize::try_from(i).ok())
        && index != profiles.selected_index()
    {
        profiles.select(index);
    }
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
    sync_page(gpu, play_profiles, dialogs, shell_layout);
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
    if dialogs.gui().popup().is_some() {
        return None;
    }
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

/// Only the indicated action cell responds. Pressing a label, scrollbar or
/// unavailable cell cannot edit a setting, even after scrolling or filtering.
fn edit_at(
    profiles: &PlayProfiles,
    row: usize,
    rect: RectPx,
    x: i32,
    y: i32,
    backwards: bool,
) -> Option<ProfileEdit> {
    let item = *profiles.rows().get(row)?;
    let [_, menu, value] = play_profiles_shell::columns(rect);
    if !backwards && item.has_menu() && menu.contains(x, y) {
        Some(ProfileEdit::Visibility)
    } else if let Some(setting) = item.setting()
        && value.contains(x, y)
    {
        let previous = !matches!(setting.kind, crate::util::play_profiles::SettingKind::Bool)
            && play_profiles_shell::steps(value)[0].contains(x, y);
        Some(if backwards || previous {
            ProfileEdit::Previous
        } else {
            ProfileEdit::Next
        })
    } else {
        None
    }
}

/// Apply live side effects whenever an active profile is switched or edited.
#[allow(clippy::too_many_arguments)]
fn apply_live_side_effects(
    platform: &mut PlatformState,
    settings_dir: Option<&std::path::Path>,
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
    if *skirmish_shell.session() != session {
        let prev_bases = skirmish_shell.session().bases;
        let short_game_override = if !session.bases {
            Some(false)
        } else if !prev_bases {
            settings_dir.and_then(persist::read_ini_short_game)
        } else {
            None
        };
        skirmish_shell.set_session(session);
        if let Some(short_game) = short_game_override {
            skirmish_shell.set_short_game(short_game);
        }
        multiplayer_shell_runtime
            .sync_skirmish_session_options_with_short_game(session, short_game_override);
    }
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
    match_presentation
        .tooltips_mut()
        .set_enabled(settings.tooltips());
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
        sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout);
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
    _strings: &Strings,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &mut RetailOptionsProfile,
    down: Option<bool>,
) -> Option<PlayProfilesAction> {
    let layout = sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout);
    let buttons = button_states(play_profiles, settings);
    let enabled = buttons.map(|b| (b.id, b.enabled));
    let show_button = |id| buttons.iter().any(|b| b.id == id && b.visible);
    let rect_of = |id| layout.rect_of(id, play_profiles.rows().len(), show_button);
    let mut sounds = UiSounds::default();
    let picking = dialogs.gui().popup().is_some();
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
    let (cx, cy) = input.cursor_px();
    if picking {
        // The popup overlaps the upper rows. A pick or dismissal owns the click.
        accept_picker(play_profiles, dialogs);
    } else if down == Some(true) {
        if layout.edit.contains(cx, cy) {
            play_profiles.clear_confirm_delete();
            focus_edit_box(dialogs);
        } else if layout.picker.contains(cx, cy) {
            play_profiles.clear_confirm_delete();
            play_profiles.cancel_rename();
            blur_edit_box(dialogs);
        } else if let Some((row, rect)) = hit_list_row(dialogs, cx, cy) {
            blur_edit_box(dialogs);
            play_profiles.clear_confirm_delete();
            if play_profiles.rename_draft().is_some() {
                play_profiles.cancel_rename();
            } else if let Some(edit) = edit_at(play_profiles, row, rect, cx, cy, false)
                && edit_row(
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
                    edit,
                )
            {
                sounds.push(UiSound::GuiCheckbox);
            }
        }
    }
    play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
    let action = pressed.filter(|_| !picking).and_then(|id| {
        if id != play_profiles_shell::BTN_DELETE {
            play_profiles.clear_confirm_delete();
        }
        if id != play_profiles_shell::BTN_RENAME && id != play_profiles_shell::BACK {
            play_profiles.cancel_rename();
            blur_edit_box(dialogs);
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
            settings,
            id,
        )
    });
    platform.window.request_redraw();
    action
}

/// Step a choice or number backwards by right-clicking its value.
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
    _strings: &Strings,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &mut RetailOptionsProfile,
) {
    if play_profiles.rename_draft().is_some() || dialogs.gui().popup().is_some() {
        return;
    }
    sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout);
    let (x, y) = input.cursor_px();
    let Some((row, rect)) = hit_list_row(dialogs, x, y) else {
        return;
    };
    let Some(edit) = edit_at(play_profiles, row, rect, x, y, true) else {
        return;
    };
    blur_edit_box(dialogs);
    update_list_rows(dialogs, play_profiles.rows().len(), Some(row), false);
    if edit_row(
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
        edit,
    ) {
        let mut sounds = UiSounds::default();
        sounds.push(UiSound::GuiCheckbox);
        play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
        platform.window.request_redraw();
    }
}

/// A popup consumes keys before the settings list or search field.
fn picker_key(
    profiles: &mut PlayProfiles,
    dialogs: &mut DialogController,
    code: Option<winit::keyboard::KeyCode>,
) -> bool {
    use vera20k_gui::Key;
    use winit::keyboard::KeyCode;
    if dialogs.gui().popup().is_some() {
        let key = match code {
            Some(KeyCode::ArrowUp) => Key::Up,
            Some(KeyCode::ArrowDown) => Key::Down,
            Some(KeyCode::Enter | KeyCode::NumpadEnter) => Key::Enter,
            Some(KeyCode::Escape | KeyCode::F4) => Key::Escape,
            _ => return true,
        };
        let now = dialogs.now();
        dialogs.gui_mut().key_popup(key, now);
        dialogs.gui_mut().drain_events();
        accept_picker(profiles, dialogs);
        return true;
    }
    if code == Some(KeyCode::F4) {
        if let Some(node) = dialogs
            .root_in(play_profiles_shell::DIALOG)
            .and_then(|root| {
                dialogs
                    .gui()
                    .find_id(root, play_profiles_shell::PICKER.into())
            })
        {
            blur_edit_box(dialogs);
            profiles.cancel_rename();
            profiles.clear_confirm_delete();
            let top = profiles.selected_index().saturating_sub(7);
            let _ = dialogs.gui_mut().open_popup(node, top);
        }
        return true;
    }
    false
}

/// Enter submits an edit field. Only a second key with list focus can
/// change a setting. Space controls visibility, arrows change its value.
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
    if picker_key(play_profiles, dialogs, code) {
        platform.window.request_redraw();
        return None;
    }
    let edit_focused = is_edit_focused(play_profiles, dialogs);
    let modifiers = platform.modifiers.live();
    let shortcut = modifiers.control_key() || modifiers.super_key();
    let alt = modifiers.alt_key();
    if code == Some(KeyCode::Escape) {
        if play_profiles.rename_draft().is_some() {
            play_profiles.cancel_rename();
        } else if play_profiles
            .editing()
            .is_some_and(|p| play_profiles.is_confirming_delete(&p.id))
        {
            play_profiles.clear_confirm_delete();
        } else if !play_profiles.search().is_empty() {
            play_profiles.set_search(String::new(), |key| resolve_text(strings, key));
            update_list_rows(dialogs, play_profiles.rows().len(), Some(0), true);
        } else if !edit_focused {
            return Some(back_action_for(play_profiles));
        }
        blur_edit_box(dialogs);
        sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout);
        platform.window.request_redraw();
        return None;
    }
    if code == Some(KeyCode::Tab) || (code == Some(KeyCode::KeyF) && shortcut && !alt) {
        if edit_focused && code == Some(KeyCode::Tab) {
            blur_edit_box(dialogs);
        } else {
            focus_edit_box(dialogs);
        }
        platform.window.request_redraw();
        return None;
    }
    if matches!(code, Some(KeyCode::Enter | KeyCode::NumpadEnter))
        && (edit_focused || play_profiles.rename_draft().is_some())
    {
        if play_profiles.rename_draft().is_some() {
            commit_rename(config, play_profiles, settings);
            sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout);
        }
        blur_edit_box(dialogs);
        platform.window.request_redraw();
        return None;
    }

    if code == Some(KeyCode::KeyV) && shortcut && !alt && CLIPBOARD_SUPPORTED {
        if edit_focused {
            if let Some(clip) = platform.clipboard.text() {
                let filtered: String = clip.chars().filter(|c| !c.is_control()).collect();
                if !filtered.is_empty() {
                    dialogs.on_input(vera20k_gui::InputEvent::Text(filtered));
                    sync_edit_text_after_input(play_profiles, dialogs, strings);
                }
            }
        } else if play_profiles.rename_draft().is_none() {
            import_from_clipboard(platform, config, play_profiles, settings);
        }
        platform.window.request_redraw();
        return None;
    }
    if let Some(
        key @ (KeyCode::ArrowUp
        | KeyCode::ArrowDown
        | KeyCode::PageUp
        | KeyCode::PageDown
        | KeyCode::Home
        | KeyCode::End),
    ) = code
        && play_profiles.rename_draft().is_none()
        && (!edit_focused || !matches!(key, KeyCode::Home | KeyCode::End))
    {
        let count = play_profiles.rows().len();
        if count > 0 {
            play_profiles.clear_confirm_delete();
            blur_edit_box(dialogs);
            let page_step = find_family_list(dialogs, play_profiles_shell::DIALOG)
                .and_then(|node| dialogs.gui().list_geometry(node))
                .map_or(6, |g| g.visible_rows.max(1));
            let current = selected_row(dialogs).unwrap_or(0);
            let next = match key {
                KeyCode::ArrowUp => current.saturating_sub(1),
                KeyCode::ArrowDown => {
                    selected_row(dialogs).map_or(0, |row| (row + 1).min(count - 1))
                }
                KeyCode::PageUp => current.saturating_sub(page_step),
                KeyCode::PageDown => current.saturating_add(page_step).min(count - 1),
                KeyCode::Home => 0,
                KeyCode::End => count - 1,
                _ => current,
            };
            update_list_rows(dialogs, count, Some(next), true);
            platform.window.request_redraw();
        }
        return None;
    }
    if edit_focused && !shortcut && !alt {
        if let Some(gui_key) = code.and_then(map_edit_key) {
            dialogs.on_input(vera20k_gui::InputEvent::Key(gui_key));
        }
        if let Some(text) = text {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if !filtered.is_empty() {
                dialogs.on_input(vera20k_gui::InputEvent::Text(filtered));
            }
        }
        sync_edit_text_after_input(play_profiles, dialogs, strings);
        platform.window.request_redraw();
    } else if !edit_focused
        && play_profiles.rename_draft().is_none()
        && let Some(row) = selected_row(dialogs)
        && let Some(item) = play_profiles.rows().get(row)
    {
        let edit = match code {
            Some(KeyCode::Space) if item.has_menu() => ProfileEdit::Visibility,
            Some(KeyCode::Enter | KeyCode::NumpadEnter) if item.setting().is_none() => {
                ProfileEdit::Visibility
            }
            Some(KeyCode::Space | KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::ArrowRight) => {
                ProfileEdit::Next
            }
            Some(KeyCode::ArrowLeft) => ProfileEdit::Previous,
            Some(KeyCode::Delete | KeyCode::Backspace) => ProfileEdit::Reset,
            _ => return None,
        };
        edit_row(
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
            edit,
        );
        platform.window.request_redraw();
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
    if play_profiles.rename_draft().is_some() {
        play_profiles.set_rename_draft(updated);
    } else if play_profiles.search() != updated {
        play_profiles.set_search(updated, |key| resolve_text(strings, key));
        update_list_rows(dialogs, play_profiles.rows().len(), Some(0), true);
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
    settings: &mut RetailOptionsProfile,
    id: u16,
) -> Option<PlayProfilesAction> {
    use play_profiles_shell::*;
    let row = play_profiles.selected_index();
    match id {
        BACK => {
            if play_profiles.rename_draft().is_none() {
                return Some(back_action_for(play_profiles));
            }
            play_profiles.cancel_rename();
            blur_edit_box(dialogs);
        }
        BTN_PRIMARY => {
            if let Some(target) = play_profiles.editing()
                && !play_profiles.is_active(settings)
            {
                let result = switch_profile_by_id(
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
                    &target.id,
                );
                match result {
                    Ok(Some(notice)) => {
                        play_profiles.reload(
                            settings_dir_of(config.game_config()),
                            config.active_mod_profile(),
                            settings,
                            None,
                        );
                        play_profiles.set_status_notice(Some(notice));
                    }
                    Ok(None) => {}
                    Err(notice) => play_profiles.set_status_notice(Some(notice)),
                }
            }
        }
        BTN_COPY => copy_selected(config, skirmish_shell, play_profiles, settings),
        BTN_SHARE if CLIPBOARD_SUPPORTED => copy_share_code(platform, play_profiles),
        BTN_IMPORT if CLIPBOARD_SUPPORTED => {
            import_from_clipboard(platform, config, play_profiles, settings)
        }
        BTN_DELETE => confirm_or_delete_selected(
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
        BTN_RENAME => {
            if play_profiles.rename_draft().is_some() {
                commit_rename(config, play_profiles, settings);
                blur_edit_box(dialogs);
            } else if play_profiles.begin_rename() {
                sync_page(&renderer.gpu, play_profiles, dialogs, shell_layout);
                focus_edit_box(dialogs);
            }
        }
        _ => {}
    }
    None
}

fn copy_selected(
    config: &crate::app::config::Config,
    skirmish_shell: &SkirmishShellState,
    play_profiles: &mut PlayProfiles,
    settings: &RetailOptionsProfile,
) {
    let Some(source) = play_profiles.editing().cloned() else {
        return;
    };
    let Some(dir) = settings_dir_of(config.game_config()) else {
        return;
    };
    let active_id = persist::active_id_in(play_profiles.profiles(), settings);
    let snapshot_live = source.id.eq_ignore_ascii_case(active_id)
        && matches!(active_id, DEFAULT_PROFILE_ID | ADVANCED_PROFILE_ID);
    let new_name = unique_copy_name(
        play_profiles.profiles().iter().map(|p| p.name.as_str()),
        &source.name,
        "Copy",
    );
    let new_id = unique_custom_id(dir, &new_name);
    let mut copy = source.duplicate_as(&new_name, new_id.clone());
    if snapshot_live {
        persist::snapshot_live_overrides_into_copy(&mut copy, settings, skirmish_shell.session());
    }

    save_and_select(
        config,
        play_profiles,
        settings,
        &copy,
        "VERA:ProfileNoticeCloned",
    );
}

fn commit_rename(
    config: &crate::app::config::Config,
    profiles: &mut PlayProfiles,
    settings: &RetailOptionsProfile,
) {
    let Some(draft) = profiles.rename_draft() else {
        return;
    };
    let name = sanitize_line(draft, MAX_NAME_CHARS);
    profiles.cancel_rename();
    let Some(mut profile) = profiles.editing().cloned() else {
        return;
    };
    if name.is_empty() || profile.built_in_preset || is_reserved_id(&profile.id) {
        return;
    }
    profile.name = name;
    save_and_select(
        config,
        profiles,
        settings,
        &profile,
        "VERA:ProfileNoticeRenamed",
    );
}

fn save_and_select(
    config: &crate::app::config::Config,
    profiles: &mut PlayProfiles,
    settings: &RetailOptionsProfile,
    profile: &PlayProfile,
    message: &str,
) {
    let Some(dir) = settings_dir_of(config.game_config()) else {
        return;
    };
    let notice = match save_profile(dir, profile) {
        Ok(_) => {
            profiles.reload(
                Some(dir),
                config.active_mod_profile(),
                settings,
                Some(&profile.id),
            );
            tr_fill(message, &[("name", &profile.name)])
        }
        Err(error) => tr_fill("VERA:ProfileSaveFailed", &[("error", &error.to_string())]),
    };
    profiles.set_status_notice(Some(notice));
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
                        Some(dir),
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
                    Some(DEFAULT_PROFILE_ID),
                );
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
                    Some(dir),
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

            play_profiles.reload(Some(dir), config.active_mod_profile(), settings, None);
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

fn copy_share_code(platform: &mut PlatformState, play_profiles: &mut PlayProfiles) {
    if !CLIPBOARD_SUPPORTED {
        return;
    }
    let Some(profile) = play_profiles.editing() else {
        return;
    };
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
        ProfileError::TooLarge
        | ProfileError::HudLayoutTooLarge
        | ProfileError::TooLargeForShareCode => tr("VERA:ProfileNoticeImportTooLarge"),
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
    play_profiles: &mut PlayProfiles,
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
        PlayProfile::from_share_code(trimmed).or_else(|share_err| match share_err {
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

    save_and_select(
        config,
        play_profiles,
        settings,
        &imported,
        "VERA:ProfileNoticeImported",
    );
}

#[allow(clippy::too_many_arguments)]
fn edit_row(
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
    edit: ProfileEdit,
) -> bool {
    play_profiles.clear_confirm_delete();
    let Some(dir) = settings_dir_of(config.game_config()) else {
        return false;
    };
    let was_active = play_profiles.is_active(settings);
    let mut session = *skirmish_shell.session();
    let Some((mut draft, change)) = play_profiles.draft_edit(row, edit, settings, &session) else {
        return false;
    };
    match persist::save_edited_profile(
        dir,
        config.active_mod_profile(),
        &mut draft,
        was_active,
        change,
        settings,
        &mut session,
    ) {
        Ok(outcome) => {
            let cloned_name = outcome.cloned.then(|| draft.name.clone());
            if outcome.cloned || draft.id == DEFAULT_PROFILE_ID {
                play_profiles.reload(
                    Some(dir),
                    config.active_mod_profile(),
                    settings,
                    Some(&draft.id),
                );
            } else {
                let baseline = outcome
                    .applied_live
                    .then(|| crate::util::play_profiles::load_baseline(dir));
                play_profiles.accept_edit(draft, baseline);
            }
            if outcome.applied_live {
                apply_live_side_effects(
                    platform,
                    Some(dir),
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
            }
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

#[cfg(all(test, tests_app_frontend_pages))]
mod tests {
    use super::*;
    use crate::app::play_profiles::ProfileRow;
    use crate::ui::play_profiles_shell::{DIALOG, PICKER, columns, compute_layout};
    use winit::keyboard::KeyCode;

    fn editor() -> (PlayProfiles, DialogController, PlayProfilesLayout) {
        let options = RetailOptionsProfile::default();
        let mut profiles = PlayProfiles::default();
        profiles.open(None, None, &options, PlayProfilesReturn::Options);
        let mut dialogs = DialogController::default();
        dialogs.ensure_active(DIALOG);
        let layout = compute_layout(800, 600);
        sync_editor(&profiles, &mut dialogs, &layout);
        let buttons = button_states(&profiles, &options);
        crate::ui::shell::menu_page::sync_nodes(
            &mut dialogs,
            DIALOG,
            play_profiles_shell::nodes,
            |id| {
                layout.rect_of(id, profiles.rows().len(), |id| {
                    buttons.iter().any(|b| b.id == id && b.visible)
                })
            },
            &buttons.map(|b| (b.id, b.enabled)),
        );
        (profiles, dialogs, layout)
    }

    #[test]
    fn opening_profiles_goes_straight_to_one_scrollable_editor() {
        let (mut profiles, mut dialogs, layout) = editor();
        let options = RetailOptionsProfile::default();
        let list = find_family_list(&dialogs, DIALOG).unwrap();
        let view = dialogs.gui().list_view(list).unwrap();
        assert_eq!(view.rows, profiles.rows().len());
        assert!(view.rows > dialogs.gui().list_geometry(list).unwrap().visible_rows);
        let buttons = button_states(&profiles, &options);
        assert!(!buttons[0].enabled);
        assert!(
            !buttons
                .iter()
                .any(|b| b.visible && b.id == play_profiles_shell::BTN_DELETE)
        );
        let now = dialogs.now();
        dialogs.gui_mut().wheel_list(list, -16, now);
        let top = dialogs.gui().list_view(list).unwrap().top;
        assert!(top > 0);
        profiles.select(1);
        sync_editor(&profiles, &mut dialogs, &layout);
        assert_eq!(dialogs.gui().list_view(list).unwrap().top, top);
        assert!(button_states(&profiles, &options)[0].enabled);
        assert_eq!(profiles.editing().unwrap().id, ADVANCED_PROFILE_ID);
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        profiles.set_search("no matches".into(), str::to_owned);
        sync_editor(&profiles, &mut dialogs, &layout);
        let view = dialogs.gui().list_view(list).unwrap();
        assert_eq!((view.rows, view.top, view.selected), (0, 0, None));
        profiles.set_search("TechLevel".into(), str::to_owned);
        sync_editor(&profiles, &mut dialogs, &layout);
        assert_eq!(dialogs.gui().list_view(list).unwrap().selected, Some(0));
    }

    #[test]
    fn picker_clicks_cannot_reach_the_settings_underneath() {
        let (mut profiles, mut dialogs, layout) = editor();
        let x = layout.picker.x + 10;
        let y = layout.picker.y + 8;
        dialogs.on_pointer_down(x, y);
        dialogs.on_pointer_up(x, y);
        let node = dialogs.gui().popup().expect("profile list opened");
        assert_eq!(dialogs.gui().id_of(node), Some(i32::from(PICKER)));
        let popup = dialogs.gui().combo_drop_down(node).unwrap().popup;
        let second = popup.row_rect(1).unwrap();
        let x = second.x + 10;
        let y = second.y + second.h / 2;
        assert!(layout.list.contains(x, y));
        assert!(hit_list_row(&dialogs, x, y).is_none());
        dialogs.on_pointer_down(x, y);
        dialogs.on_pointer_up(x, y);
        accept_picker(&mut profiles, &mut dialogs);
        assert_eq!(profiles.selected_index(), 1);
        assert_eq!(profiles.editing(), Some(&PlayProfile::advanced_profile()));
        assert!(dialogs.gui().popup().is_none());
        assert!(picker_key(&mut profiles, &mut dialogs, Some(KeyCode::F4)));
        assert!(picker_key(
            &mut profiles,
            &mut dialogs,
            Some(KeyCode::ArrowUp)
        ));
        assert!(picker_key(
            &mut profiles,
            &mut dialogs,
            Some(KeyCode::Escape)
        ));
        assert_eq!(profiles.selected_index(), 1);
    }

    #[test]
    fn left_and_right_arrows_move_values_in_opposite_directions() {
        let (mut profiles, mut dialogs, layout) = editor();
        profiles.set_search("TechLevel".into(), str::to_owned);
        sync_editor(&profiles, &mut dialogs, &layout);
        let list = find_family_list(&dialogs, DIALOG).unwrap();
        let row = dialogs.gui().list_geometry(list).unwrap().row(0);
        let [left, middle, right] = play_profiles_shell::steps(columns(row)[2]);
        for (area, edit) in [
            (left, ProfileEdit::Previous),
            (middle, ProfileEdit::Next),
            (right, ProfileEdit::Next),
        ] {
            let (x, y) = (area.x + area.w / 2, area.y + area.h / 2);
            assert_eq!(edit_at(&profiles, 0, row, x, y, false), Some(edit));
            assert_eq!(
                edit_at(&profiles, 0, row, x, y, true),
                Some(ProfileEdit::Previous)
            );
        }
    }

    #[test]
    fn individual_cells_use_the_rendered_columns_and_the_filtered_row() {
        let (mut profiles, mut dialogs, layout) = editor();
        profiles.set_search("FogOfWar".into(), str::to_owned);
        sync_editor(&profiles, &mut dialogs, &layout);
        let list = find_family_list(&dialogs, DIALOG).unwrap();
        let rect = dialogs.gui().list_geometry(list).unwrap().row(0);
        let [label, visibility, value] = columns(rect);
        let hit = |cell: RectPx, backward| {
            edit_at(
                &profiles,
                0,
                rect,
                cell.x + cell.w / 2,
                cell.y + cell.h / 2,
                backward,
            )
        };
        assert_eq!(hit(label, false), None);
        assert_eq!(hit(visibility, false), Some(ProfileEdit::Visibility));
        assert_eq!(hit(visibility, true), None);
        assert_eq!(hit(value, false), Some(ProfileEdit::Next));
        assert_eq!(hit(value, true), Some(ProfileEdit::Previous));
        assert!(hit_list_row(&dialogs, rect.x + 20, rect.y + rect.h + 5).is_none());
        assert!(matches!(profiles.rows(), [ProfileRow::Control(_, Some(_))]));
    }
}
