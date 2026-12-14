//! Renderer for VERA's Play Profiles family page (`ui::play_profiles_shell`).
//!
//! Draws both the Profiles List view and the three-view Customize page
//! (`Skirmish Menu` and `Options Menu` 1-click Show/Hide and `Settings` 1-click
//! forward / right-click backward value stepping) using the shared `FamilyFrame`
//! and `CellRow` list painting used by `Mods`.

use anyhow::Result;

use crate::app::frontend::main_menu_shell_render as main_menu;
use crate::app::frontend::menu_page_render::{
    FamilyFrame, encode_family_page, family_art_ready, page_panel_state, page_tree,
};
use crate::app::frontend::movies_credits_render::family_list_hovered;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::{ShellChromeOwner, ShellSlideKind};
use crate::app::frontend::shell_cursor::ShellCursorContext;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::skirmish_shell_render::gui_paint::{
    CellRow, EditFace, GuiStyle, paint_gui_into,
};
use crate::app::input::state::MatchInputState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::persistence::play_profiles::{
    displayed_setting_value, localized_profile_description, localized_profile_name,
};
use crate::app::play_profiles::{CustomizeTab, PlayProfiles, PlayProfilesMode};
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_play_profiles::{
    ProfileButtonState, active_profile_id_in, button_states, filtered_specs_with_strings,
    hovered_list_row, resolve_text,
};
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::i18n::{tr, tr_fill};
use crate::render::hud_paint::Material;
use crate::render::movie_backdrop::WidePage;
use crate::render::shell_paint::SHELL_TEXT_RGB_ENABLED;
use crate::skirmish_launch::SessionOptions;
use crate::ui::movies_credits_shell::{family_list_node, family_list_selected, find_family_list};
use crate::ui::play_profiles_shell::{self, PAGE, ROW_TEXT_INSET};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::menu_page;
use crate::ui::shell::slide::ShellFrameWave;
use crate::util::play_profiles::{
    DEFAULT_PROFILE_ID, MOD_PROFILE_ID, OptionsControlKey, PlayProfile, SettingKind, SettingScope,
    SettingSpec, SettingValue,
};
use vera20k_gui::{Prop, Value};

const HINT_RGB: [f32; 3] = [0.76, 0.68, 0.24];
const ACCENT_RGB: [f32; 3] = [0.55, 0.92, 0.58];
const MUTED_RGB: [f32; 3] = [0.72, 0.72, 0.72];

fn format_setting_value(spec: &SettingSpec, value: &SettingValue) -> (String, [f32; 3]) {
    match (spec.kind, value) {
        (SettingKind::Bool, SettingValue::Bool(true)) => (tr("VERA:ProfileValueOn"), ACCENT_RGB),
        (SettingKind::Bool, SettingValue::Bool(false)) => (tr("VERA:ProfileValueOff"), MUTED_RGB),
        (SettingKind::OffOrRange { .. }, SettingValue::Int(0)) => {
            (tr("VERA:SuperweaponLimitOff"), MUTED_RGB)
        }
        (SettingKind::Pow2OrOff { .. }, SettingValue::Int(0 | 1)) => {
            (tr("VERA:UpgradeCrateLimitOff"), MUTED_RGB)
        }
        (_, SettingValue::Int(n)) => (n.to_string(), SHELL_TEXT_RGB_ENABLED),
        (_, SettingValue::Choice(choice)) => {
            let text = match (spec.key, choice.as_str()) {
                ("Sidebar", "Normal") => tr("VERA:SidebarNormal"),
                ("Sidebar", "Large") => tr("VERA:SidebarLarge"),
                ("Sidebar", "XL") => tr("VERA:SidebarExtraLarge"),
                ("HealthBars", "Original") => tr("VERA:HealthBarsOriginal"),
                ("HealthBars", "AllUnits") => tr("VERA:HealthBarsAll"),
                ("HealthBars", "AllUnitsNotFull") => tr("VERA:HealthBarsNotFull"),
                ("ColorVisionMode", "Off") => tr("VERA:ColorVisionOff"),
                ("ColorVisionMode", "Generic") => tr("VERA:ColorVisionGeneric"),
                ("ColorVisionMode", "Deuteranopia") => tr("VERA:ColorVisionDeuteranopia"),
                ("ColorVisionMode", "Protanopia") => tr("VERA:ColorVisionProtanopia"),
                ("ColorVisionMode", "Tritanopia") => tr("VERA:ColorVisionTritanopia"),
                ("LeftSupportPowerLayout", "split") => tr("VERA:LeftSupportPowerLayoutSplit"),
                ("LeftSupportPowerLayout", "flow") => tr("VERA:LeftSupportPowerLayoutFlow"),
                ("LeftSupportPowerScale", "75") => tr("VERA:LeftSupportPowerScale75"),
                ("LeftSupportPowerScale", "100") => tr("VERA:LeftSupportPowerScale100"),
                _ => choice.clone(),
            };
            let color = if choice.eq_ignore_ascii_case("Off") {
                MUTED_RGB
            } else {
                SHELL_TEXT_RGB_ENABLED
            };
            (text, color)
        }
        _ => (String::new(), SHELL_TEXT_RGB_ENABLED),
    }
}

fn prompt_key_for(play_profiles: &PlayProfiles) -> &'static str {
    match play_profiles.mode() {
        PlayProfilesMode::List => play_profiles_shell::LIST_PROMPT_KEY,
        PlayProfilesMode::Customize => match play_profiles.customize_tab() {
            CustomizeTab::SkirmishMenu => play_profiles_shell::CUSTOMIZE_SKIRMISH_PROMPT_KEY,
            CustomizeTab::OptionsMenu => play_profiles_shell::CUSTOMIZE_OPTIONS_PROMPT_KEY,
            CustomizeTab::Settings => play_profiles_shell::CUSTOMIZE_SETTINGS_PROMPT_KEY,
        },
    }
}

fn list_detail_lines(
    profile: &PlayProfile,
    active: bool,
    notice: Option<&str>,
) -> [String; 3] {
    let status = if active {
        tr("VERA:ProfileStatusActive")
    } else if profile.id.eq_ignore_ascii_case(MOD_PROFILE_ID) {
        tr("VERA:ProfileStatusMod")
    } else if profile.built_in_preset {
        tr("VERA:ProfileStatusPreset")
    } else if profile.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        tr("VERA:ProfileStatusDefault")
    } else {
        tr("VERA:ProfileStatusCustom")
    };
    let footer = if let Some(notice) = notice {
        notice.to_owned()
    } else {
        let shown = profile.visible.effective_skirmish_game_options().len();
        let summary = tr_fill("VERA:ProfileSummary", &[("shown", &shown.to_string())]);
        format!("{status} · {summary}")
    };
    [
        localized_profile_name(profile),
        localized_profile_description(profile),
        footer,
    ]
}

fn customize_detail_lines(
    play_profiles: &PlayProfiles,
    spec: Option<&SettingSpec>,
    strings: &Strings,
) -> [String; 3] {
    let profile_name = play_profiles
        .editing()
        .map(localized_profile_name)
        .unwrap_or_else(|| tr("VERA:ProfileNameDefault"));
    let editing_line = tr_fill("VERA:ProfileEditing", &[("name", &profile_name)]);
    let Some(spec) = spec else {
        let footer = play_profiles
            .status_notice()
            .map(str::to_owned)
            .unwrap_or(editing_line);
        return [profile_name, String::new(), footer];
    };
    let title = resolve_text(strings, spec.label_key);
    let help = resolve_text(strings, spec.help_key);
    let footer = if let Some(notice) = play_profiles.status_notice() {
        notice.to_owned()
    } else if play_profiles.customize_tab() == CustomizeTab::Settings {
        let scope = match spec.scope {
            SettingScope::Local => tr("VERA:ProfileScopeLocal"),
            SettingScope::Skirmish => tr("VERA:ProfileScopeSkirmish"),
        };
        format!("{editing_line} · {scope}")
    } else {
        editing_line
    };
    [title, help, footer]
}

fn customize_options_detail_lines(
    play_profiles: &PlayProfiles,
    control: Option<OptionsControlKey>,
    strings: &Strings,
) -> [String; 3] {
    let profile_name = play_profiles
        .editing()
        .map(localized_profile_name)
        .unwrap_or_else(|| tr("VERA:ProfileNameDefault"));
    let editing_line = tr_fill("VERA:ProfileEditing", &[("name", &profile_name)]);
    let footer = play_profiles
        .status_notice()
        .map(str::to_owned)
        .unwrap_or(editing_line);
    let Some(control) = control else {
        return [profile_name, String::new(), footer];
    };
    [
        resolve_text(strings, control.label_key()),
        resolve_text(strings, control.help_key()),
        footer,
    ]
}

fn sync_dynamic_controls(
    play_profiles: &PlayProfiles,
    dialogs: &mut DialogController,
    buttons: &[ProfileButtonState; 7],
    detail: &[String; 3],
) {
    let Some(root) = dialogs.root_in(PAGE.dialog) else {
        return;
    };
    let gui = dialogs.gui_mut();
    for button in buttons {
        if let Some(node) = gui.find_id(root, i32::from(button.id)) {
            crate::ui::shell::page::set_if_changed(
                gui,
                node,
                Prop::Label,
                Value::Text(button.label_key.to_owned()),
            );
            crate::ui::shell::page::set_if_changed(
                gui,
                node,
                Prop::Enabled,
                Value::Bool(button.enabled),
            );
        }
    }
    let prompt_key = prompt_key_for(play_profiles);
    if let Some(node) = gui.find_id(root, i32::from(play_profiles_shell::PROMPT_TEXT)) {
        crate::ui::shell::page::set_if_changed(
            gui,
            node,
            Prop::Label,
            Value::Text(prompt_key.to_owned()),
        );
    }
    if let Some(node) = gui.find_id(root, i32::from(play_profiles_shell::EDIT_ID)) {
        crate::ui::shell::page::set_if_changed(
            gui,
            node,
            Prop::Visible,
            Value::Bool(play_profiles.shows_edit_box()),
        );
    }
    for (index, &id) in play_profiles_shell::DETAIL_TEXTS.iter().enumerate() {
        if let Some(node) = gui.find_id(root, i32::from(id)) {
            crate::ui::shell::page::set_if_changed(
                gui,
                node,
                Prop::Text,
                Value::Text(detail[index].clone()),
            );
        }
    }
}

fn status_help_key(
    play_profiles: &PlayProfiles,
    dialogs: &DialogController,
    buttons: &[ProfileButtonState; 7],
) -> Option<&'static str> {
    if dialogs.top_id() != Some(PAGE.dialog) {
        return None;
    }
    if family_list_hovered(dialogs, PAGE.dialog) {
        return Some(prompt_key_for(play_profiles));
    }
    let hovered = menu_page::hovered_id(dialogs, PAGE.dialog)?;
    if let Some(button) = buttons.iter().find(|b| b.id == hovered && b.visible) {
        return (!button.help_key.is_empty()).then_some(button.help_key);
    }
    PAGE.button(hovered).map(|b| b.tooltip_key)
}

/// Paint the Play Profiles page. Returns `false` when shell chrome is unavailable.
#[allow(clippy::too_many_arguments)]
pub fn render_play_profiles_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    play_profiles: &PlayProfiles,
    skirmish_session: &SessionOptions,
    exit_wave: Option<&ShellFrameWave>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &mut MatchInputState,
    match_presentation: &MatchPresentationState,
    cursor_ctx: ShellCursorContext,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<bool> {
    if !family_art_ready(renderer, shell_art, process_assets, settings) {
        return Ok(false);
    }
    let layout = crate::app::frontend::shell_layout::play_profiles_layout(
        &renderer.gpu,
        shell_layout.wide(),
    );
    let (scale, dialog) = (layout.page.scale, PAGE.dialog);
    let with_edit = play_profiles.shows_edit_box();
    let list_rect = layout.list_rect(with_edit);
    let selected = family_list_selected(dialogs, dialog);
    let active_id = active_profile_id_in(play_profiles, settings);
    let buttons = button_states(play_profiles, settings, selected);
    let enabled: [(u16, bool); 7] = buttons.map(|b| (b.id, b.enabled));
    let show_button = |id| buttons.iter().any(|b| b.id == id && b.visible);
    let rect_of = |id| layout.rect_of(id, with_edit, show_button);
    let tree = page_tree(dialogs, dialog, play_profiles_shell::nodes, rect_of, &enabled);

    let specs = if play_profiles.mode() == PlayProfilesMode::Customize
        && play_profiles.customize_tab() != CustomizeTab::OptionsMenu
    {
        filtered_specs_with_strings(play_profiles, strings)
    } else {
        Vec::new()
    };
    let row_count = match play_profiles.mode() {
        PlayProfilesMode::List => play_profiles.profiles().len(),
        PlayProfilesMode::Customize => match play_profiles.customize_tab() {
            CustomizeTab::OptionsMenu => OptionsControlKey::ALL.len(),
            CustomizeTab::SkirmishMenu | CustomizeTab::Settings => specs.len(),
        },
    };
    dialogs.set_scale(scale);
    if let Some(root) = dialogs.root_in(dialog) {
        crate::ui::shell::page::set(
            dialogs.gui_mut(),
            root,
            play_profiles_shell::EDIT_ID,
            Prop::Visible,
            Value::Bool(with_edit),
        );
    }
    let _ = family_list_node(dialogs, dialog, list_rect, (row_count, selected, 0));

    let (cx, cy) = input.cursor_px();
    let preview_row = hovered_list_row(dialogs, cx, cy).or(selected);
    let detail = match play_profiles.mode() {
        PlayProfilesMode::List => selected
            .and_then(|i| play_profiles.profiles().get(i))
            .map(|p| {
                list_detail_lines(
                    p,
                    p.id.eq_ignore_ascii_case(active_id),
                    play_profiles.status_notice(),
                )
            })
            .unwrap_or_default(),
        PlayProfilesMode::Customize => match play_profiles.customize_tab() {
            CustomizeTab::OptionsMenu => {
                let picked = preview_row.and_then(|i| OptionsControlKey::ALL.get(i).copied());
                customize_options_detail_lines(play_profiles, picked, strings)
            }
            CustomizeTab::SkirmishMenu | CustomizeTab::Settings => {
                let picked = preview_row.and_then(|i| specs.get(i).copied());
                customize_detail_lines(play_profiles, picked, strings)
            }
        },
    };
    sync_dynamic_controls(play_profiles, dialogs, &buttons, &detail);

    let status = status_help_key(play_profiles, dialogs, &buttons);
    let panel = page_panel_state(
        shell_art,
        chrome,
        exit_wave,
        strings,
        ShellSlideKind::PlayProfiles,
        true,
        status,
        layout.page.status_help,
        None,
        None,
    );
    let leaving = panel.leaving;
    let mut frame = FamilyFrame::new("Play Profiles Shell", &layout.page, panel, PAGE.title_key)
        .on(dialogs, dialog, &tree);
    let is_wide = layout.page.is_wide();
    frame.backdrop = !is_wide;
    frame.wide = main_menu::wide_still_draws(
        renderer,
        shell_art,
        None,
        &layout.page,
        WidePage::Options,
    );

    let controller = &*dialogs;
    let gui = controller.gui();
    if !leaving
        && let Some(node) = find_family_list(controller, dialog)
        && let (Some(geometry), Some(view)) = (gui.list_geometry(node), gui.list_view(node))
    {
        let shown = view.top..view.top + geometry.visible_rows;
        let row0 = geometry.row(0);
        let text_w = (row0.w - 2 * ROW_TEXT_INSET).max(0);
        let active_tag = tr("VERA:ProfileActiveTag");
        let preset_tag = tr("VERA:ProfilePresetTag");
        let shown_tag = tr("VERA:ProfileShown");
        let hidden_tag = tr("VERA:ProfileHidden");
        let unchanged_tag = tr("VERA:ProfileUnchanged");
        let editing_is_active = play_profiles.editing_is_active();

        let rows: Vec<CellRow> = match play_profiles.mode() {
            PlayProfilesMode::List => play_profiles
                .profiles()
                .iter()
                .enumerate()
                .map(|(index, profile)| {
                    let mut row = CellRow {
                        window: true,
                        ..CellRow::default()
                    };
                    if !shown.contains(&index) {
                        return row;
                    }
                    let is_active = profile.id.eq_ignore_ascii_case(active_id);
                    let display_name = localized_profile_name(profile);
                    let tag = if is_active {
                        Some((active_tag.as_str(), ACCENT_RGB))
                    } else if profile.built_in_preset {
                        Some((preset_tag.as_str(), MUTED_RGB))
                    } else {
                        None
                    };
                    if let Some((tag_text, tag_rgb)) = tag {
                        let name_w = (text_w * 3) / 4;
                        row.text(
                            ROW_TEXT_INSET,
                            name_w,
                            &display_name,
                            ShellAlign::NONE,
                            SHELL_TEXT_RGB_ENABLED,
                        );
                        row.text(
                            ROW_TEXT_INSET + name_w,
                            text_w - name_w,
                            tag_text,
                            ShellAlign::H_RIGHT,
                            tag_rgb,
                        );
                    } else {
                        row.text(
                            ROW_TEXT_INSET,
                            text_w,
                            &display_name,
                            ShellAlign::NONE,
                            SHELL_TEXT_RGB_ENABLED,
                        );
                    }
                    row
                })
                .collect(),
            PlayProfilesMode::Customize
                if play_profiles.customize_tab() == CustomizeTab::OptionsMenu =>
            {
                OptionsControlKey::ALL
                    .iter()
                    .enumerate()
                    .map(|(index, &control)| {
                        let mut row = CellRow {
                            window: true,
                            ..CellRow::default()
                        };
                        if !shown.contains(&index) {
                            return row;
                        }
                        let name = resolve_text(strings, control.label_key());
                        let name_w = (text_w * 3) / 4;
                        let visible = play_profiles
                            .editing()
                            .is_some_and(|p| p.visible.shows_options_control(control));
                        let (tag, rgb) = if visible {
                            (shown_tag.as_str(), ACCENT_RGB)
                        } else {
                            (hidden_tag.as_str(), MUTED_RGB)
                        };
                        row.text(
                            ROW_TEXT_INSET,
                            name_w,
                            &name,
                            ShellAlign::NONE,
                            SHELL_TEXT_RGB_ENABLED,
                        );
                        row.text(
                            ROW_TEXT_INSET + name_w,
                            text_w - name_w,
                            tag,
                            ShellAlign::H_RIGHT,
                            rgb,
                        );
                        row
                    })
                    .collect()
            }
            PlayProfilesMode::Customize => specs
                .iter()
                .enumerate()
                .map(|(index, spec)| {
                    let mut row = CellRow {
                        window: true,
                        ..CellRow::default()
                    };
                    if !shown.contains(&index) {
                        return row;
                    }
                    let name = resolve_text(strings, spec.label_key);
                    match play_profiles.customize_tab() {
                        CustomizeTab::SkirmishMenu => {
                            let name_w = (text_w * 3) / 4;
                            let visible = spec.skirmish_control.is_some_and(|control| {
                                play_profiles
                                    .editing()
                                    .is_some_and(|p| p.visible.shows_skirmish_control(control))
                            });
                            let (tag, rgb) = if visible {
                                (shown_tag.as_str(), ACCENT_RGB)
                            } else {
                                (hidden_tag.as_str(), MUTED_RGB)
                            };
                            row.text(
                                ROW_TEXT_INSET,
                                name_w,
                                &name,
                                ShellAlign::NONE,
                                SHELL_TEXT_RGB_ENABLED,
                            );
                            row.text(
                                ROW_TEXT_INSET + name_w,
                                text_w - name_w,
                                tag,
                                ShellAlign::H_RIGHT,
                                rgb,
                            );
                        }
                        CustomizeTab::Settings => {
                            let name_w = (text_w * 72) / 100;
                            let is_override = play_profiles
                                .editing()
                                .is_some_and(|p| p.settings.contains_key(spec.key));
                            let label = if is_override {
                                format!("* {name}")
                            } else {
                                name
                            };
                            let (value_text, value_rgb) = if !is_override && !editing_is_active {
                                (unchanged_tag.clone(), MUTED_RGB)
                            } else {
                                let value = play_profiles
                                    .editing()
                                    .map(|p| {
                                        displayed_setting_value(
                                            p,
                                            editing_is_active,
                                            spec,
                                            settings,
                                            skirmish_session,
                                        )
                                    })
                                    .unwrap_or_else(|| spec.default.to_value());
                                let (text, rgb) = format_setting_value(spec, &value);
                                if is_override {
                                    (text, rgb)
                                } else {
                                    (text, MUTED_RGB)
                                }
                            };
                            row.text(
                                ROW_TEXT_INSET,
                                name_w,
                                &label,
                                ShellAlign::NONE,
                                if is_override {
                                    SHELL_TEXT_RGB_ENABLED
                                } else {
                                    MUTED_RGB
                                },
                            );
                            row.text(
                                ROW_TEXT_INSET + name_w,
                                text_w - name_w,
                                &value_text,
                                ShellAlign::H_RIGHT,
                                value_rgb,
                            );
                        }
                        CustomizeTab::OptionsMenu => {}
                    }
                    row
                })
                .collect(),
        };

        let cells_of = |id: i32| {
            (id == play_profiles_shell::LIST_ID).then(|| {
                rows.iter()
                    .map(|r| CellRow {
                        texts: r.texts.clone(),
                        icons: r.icons.clone(),
                        filled: r.filled,
                        window: r.window,
                    })
                    .collect()
            })
        };
        let list_style = GuiStyle {
            cells_of: Some(&cells_of),
            ..Default::default()
        };
        let atlas = shell_art.skirmish_chrome();
        if let Some(atlas) = atlas {
            paint_gui_into(
                &mut frame.over,
                &platform.ime,
                &renderer.bit_font,
                shell_art,
                dialogs,
                rules,
                strings,
                Some(atlas),
                gui,
                node,
                scale,
                &[],
                list_style,
            );
        }
        if is_wide {
            if with_edit {
                let grounds = [layout.edit, list_rect, layout.details];
                frame.under.extend(main_menu::wide_grounds(shell_art, &grounds));
            } else {
                let grounds = [list_rect, layout.details];
                frame.under.extend(main_menu::wide_grounds(shell_art, &grounds));
            }
        } else {
            if with_edit {
                frame.list_boxes.push((layout.edit, None));
            }
            frame.list_boxes.push((list_rect, geometry.scrollbar));
            frame.list_boxes.push((layout.details, None));
        }
        if let Some(atlas) = atlas {
            frame.over.draw(Material::Controls, |details, _| {
                crate::app::frontend::skirmish_shell_render::paint_list_frame(
                    details,
                    atlas,
                    layout.details,
                )
            });
            if with_edit {
                frame.over.draw(Material::Controls, |edit_frame, _| {
                    crate::app::frontend::skirmish_shell_render::paint_list_frame(
                        edit_frame,
                        atlas,
                        layout.edit,
                    )
                });
            }
        }
        if let (Some((gui, root)), Some(atlas)) = (frame.buttons, atlas) {
            let edit_value = if play_profiles.mode() == PlayProfilesMode::Customize {
                play_profiles.search()
            } else {
                play_profiles.rename_draft()
            };
            let edit_empty = edit_value.is_empty();
            let edit_hint = if play_profiles.mode() == PlayProfilesMode::Customize {
                tr("VERA:ProfileSearchHint")
            } else {
                tr("VERA:ProfileRenameHint")
            };
            let hint_of = |id: i32| {
                (id == i32::from(play_profiles_shell::EDIT_ID) && edit_empty)
                    .then(|| (edit_hint.clone(), play_profiles_shell::EDIT_INSET_X))
            };
            let edit_face_of = |id: i32| {
                (id == i32::from(play_profiles_shell::EDIT_ID)).then_some(EditFace::SearchLine)
            };
            #[cfg(not(target_os = "android"))]
            let ime_target = Some(crate::app::types::ImeTarget::PlayProfiles);
            #[cfg(target_os = "android")]
            let ime_target = Some(crate::app::types::ImeTarget::Gui);
            let overlay_style = GuiStyle {
                hint_of: Some(&hint_of),
                hint_rgb: Some(HINT_RGB),
                edit_face_of: Some(&edit_face_of),
                ime_target,
                ..Default::default()
            };
            paint_gui_into(
                &mut frame.over,
                &platform.ime,
                &renderer.bit_font,
                shell_art,
                dialogs,
                rules,
                strings,
                Some(atlas),
                gui,
                root,
                scale,
                &[],
                overlay_style,
            );
        }
    }
    encode_family_page(
        platform,
        renderer,
        shell_art,
        chrome,
        dialogs,
        input,
        match_presentation,
        cursor_ctx,
        rules,
        strings,
        encoder,
        destination,
        frame,
    );
    Ok(true)
}
