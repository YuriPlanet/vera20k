//! One Play Profiles table. Visibility and portable settings have distinct
//! columns, with the same geometry used by the shell's pointer handler.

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
    localized_profile_description, localized_profile_name, profile_menu_plan,
};
use crate::app::play_profiles::{PlayProfiles, ProfileRow};
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_play_profiles::{
    ProfileButtonState, button_states, hovered_list_row, resolve_text, sync_editor,
};
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::i18n::tr;
use crate::render::hud_paint::Material;
use crate::render::movie_backdrop::WidePage;
use crate::render::shell_paint::SHELL_TEXT_RGB_ENABLED;
use crate::skirmish_launch::SessionOptions;
use crate::ui::movies_credits_shell::{family_list_selected, find_family_list};
use crate::ui::play_profiles_shell::{self, PAGE, ROW_TEXT_INSET};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::{RectPx, ShellAlign};
use crate::ui::shell::menu_page;
use crate::ui::shell::slide::ShellFrameWave;
use crate::util::play_profiles::{
    BattleElement, DEFAULT_PROFILE_ID, MOD_PROFILE_ID, OptionsControlKey, PlayProfile, SettingKind,
    SettingSpec, SettingValue, SkirmishControlKey, UiElement,
};
use vera20k_gui::{Prop, Value};

const HINT_RGB: [f32; 3] = [0.76, 0.68, 0.24];
const ACCENT_RGB: [f32; 3] = [0.55, 0.92, 0.58];
const MUTED_RGB: [f32; 3] = [0.72, 0.72, 0.72];

fn format_setting_value(spec: &SettingSpec, value: &SettingValue) -> (String, [f32; 3]) {
    match (spec.kind, value) {
        (SettingKind::Bool, SettingValue::Bool(true)) => (tr("VERA:ProfileValueOn"), ACCENT_RGB),
        (SettingKind::Bool, SettingValue::Bool(false)) => (tr("VERA:ProfileValueOff"), MUTED_RGB),
        (SettingKind::Steps(_), SettingValue::Int(0)) => (tr("VERA:ProfileValueOff"), MUTED_RGB),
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

/// Keep the game's checkbox plate and its caption aligned in every row.
fn checkbox_cell(cell: RectPx) -> (RectPx, RectPx) {
    let size = (cell.h * 3 / 4).max(1);
    let x = cell.x + (cell.w / 2 - cell.h * 3 / 2).max(0);
    let lamp = RectPx::new(x, cell.y + (cell.h - size) / 2, size, size);
    let label_x = lamp.x + lamp.w + cell.h / 4;
    (
        lamp,
        RectPx::new(label_x, cell.y, cell.x + cell.w - label_x, cell.h),
    )
}

fn menu_row_display_name(item: ProfileRow, strings: &Strings) -> String {
    let base = resolve_text(strings, item.label_key());
    let scope_key = match item {
        ProfileRow::Control(UiElement::Rule(SkirmishControlKey::BuildingProductionQueue), _) => {
            Some("GUI:Skirmish")
        }
        ProfileRow::Control(
            UiElement::Options(
                OptionsControlKey::BuildingProductionQueue | OptionsControlKey::ExperimentalPage,
            ),
            _,
        ) => Some("GUI:Options"),
        ProfileRow::Control(UiElement::Battle(BattleElement::ExperimentalLink), _) => {
            Some("GUI:GameControls")
        }
        _ => None,
    };
    match scope_key {
        Some(key) => format!("{base} ({})", resolve_text(strings, key)),
        None => base,
    }
}

fn detail_lines(
    profiles: &PlayProfiles,
    profile: &PlayProfile,
    row: Option<ProfileRow>,
    strings: &Strings,
    active: bool,
) -> [String; 3] {
    let (title, help) = if profiles.rename_draft().is_some() {
        (
            localized_profile_name(profile),
            tr("VERA:ProfileRenameHint"),
        )
    } else if let Some(item) = row {
        (
            menu_row_display_name(item, strings),
            resolve_text(strings, item.help_key()),
        )
    } else {
        (
            localized_profile_name(profile),
            localized_profile_description(profile),
        )
    };
    let footer = if let Some(notice) = profiles.status_notice() {
        notice.to_owned()
    } else if profile.id.eq_ignore_ascii_case(MOD_PROFILE_ID) {
        tr("VERA:ProfileStatusMod")
    } else if profile.built_in_preset {
        tr("VERA:ProfileStatusPreset")
    } else if row
        .and_then(ProfileRow::setting)
        .is_some_and(|s| profile.settings.contains_key(s.key))
    {
        tr("VERA:ProfileOverrideHelp")
    } else if profile.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        tr("VERA:ProfileStatusDefault")
    } else if active {
        tr("VERA:ProfileStatusActive")
    } else {
        tr("VERA:ProfileInspectHelp")
    };
    [title, help, footer]
}

fn sync_dynamic_controls(
    dialogs: &mut DialogController,
    buttons: &[ProfileButtonState; 6],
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
    dialogs: &DialogController,
    buttons: &[ProfileButtonState; 6],
    item: Option<ProfileRow>,
) -> Option<&'static str> {
    if dialogs.top_id() != Some(PAGE.dialog) {
        return None;
    }
    if dialogs.gui().popup().is_some() {
        return Some("VERA:ProfileInspectHelp");
    }
    if family_list_hovered(dialogs, PAGE.dialog) {
        return Some(match item {
            Some(ProfileRow::Group(_)) => "VERA:ProfileGroupHelp",
            Some(ProfileRow::Value(_) | ProfileRow::Section(_)) => "VERA:ProfileValueHelp",
            Some(ProfileRow::Control(_, None)) => "VERA:ProfileMenuCellHelp",
            _ => "VERA:ProfilesPrompt",
        });
    }
    let hovered = menu_page::hovered_id(dialogs, PAGE.dialog)?;
    if hovered == play_profiles_shell::PICKER {
        return Some("VERA:ProfileInspectHelp");
    }
    if hovered == play_profiles_shell::EDIT_ID {
        return Some("VERA:ProfileSearchHint");
    }
    if let Some(button) = buttons.iter().find(|b| b.id == hovered && b.visible) {
        return Some(button.help_key);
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

    let Some(profile) = play_profiles.editing() else {
        return Ok(false);
    };
    let list_rect = layout.list;
    let buttons = button_states(play_profiles, settings);
    let enabled = buttons.map(|b| (b.id, b.enabled));
    let show_button = |id| buttons.iter().any(|b| b.id == id && b.visible);
    let items = play_profiles.rows();
    let rect_of = |id| layout.rect_of(id, items.len(), show_button);
    let tree = page_tree(
        dialogs,
        dialog,
        play_profiles_shell::nodes,
        rect_of,
        &enabled,
    );
    sync_editor(play_profiles, dialogs, &layout);

    let (cx, cy) = input.cursor_px();
    let hover = hovered_list_row(dialogs, cx, cy);
    let selected = family_list_selected(dialogs, dialog);
    let item = hover.or(selected).and_then(|i| items.get(i).copied());
    let detail = detail_lines(
        play_profiles,
        profile,
        item,
        strings,
        play_profiles.is_active(settings),
    );
    sync_dynamic_controls(dialogs, &buttons, &detail);
    let status = status_help_key(dialogs, &buttons, item);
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
    frame.wide =
        main_menu::wide_still_draws(renderer, shell_art, None, &layout.page, WidePage::Options);

    let controller = &*dialogs;
    let gui = controller.gui();
    if !leaving
        && let Some(node) = find_family_list(controller, dialog)
        && let (Some(geometry), Some(view)) = (gui.list_geometry(node), gui.list_view(node))
    {
        let shown = view.top..view.top + geometry.visible_rows;
        let row0 = geometry.row(0);

        let visible = items.iter().skip(view.top).take(geometry.visible_rows);
        let values: Vec<_> = visible
            .clone()
            .map(|item| {
                item.setting()
                    .map(|spec| play_profiles.setting_value(spec, settings, skirmish_session))
            })
            .collect();
        let [label, menu, value] = play_profiles_shell::columns(row0);
        let preview = profile_menu_plan(profile);
        let shown_tag = tr("VERA:ProfileShown");
        let hidden_tag = tr("VERA:ProfileHidden");
        let cells_of = |id: i32| {
            if id != play_profiles_shell::LIST_ID {
                return None;
            }
            Some(
                items
                    .iter()
                    .enumerate()
                    .map(|(index, &item)| {
                        let mut row = CellRow {
                            window: true,
                            ..Default::default()
                        };
                        if !shown.contains(&index) {
                            return row;
                        }
                        let heading = item.is_heading();
                        let indent = ROW_TEXT_INSET
                            + if heading {
                                0
                            } else {
                                (10.0 * scale.factor()).round() as i32
                            };
                        let name = menu_row_display_name(item, strings);
                        let name_rgb = if heading {
                            [1.0, 0.72, 0.30]
                        } else {
                            SHELL_TEXT_RGB_ENABLED
                        };
                        row.text(
                            indent,
                            label.w - indent - ROW_TEXT_INSET,
                            &name,
                            ShellAlign::NONE,
                            name_rgb,
                        );
                        let cell = |row: &mut CellRow, at: RectPx, text: &str, align, rgb| {
                            let hot = hover == Some(index) && cx >= at.x && cx < at.x + at.w;
                            row.text(
                                at.x - row0.x,
                                at.w,
                                text,
                                align,
                                if hot { [1.0; 3] } else { rgb },
                            );
                        };
                        match item {
                            ProfileRow::Group(groups) => {
                                let elements = groups.iter().flat_map(|group| group.elements());
                                let count = elements.clone().filter(|&&e| preview.shows(e)).count();
                                let total = elements.count();
                                cell(
                                    &mut row,
                                    menu,
                                    &format!("{count}/{total}"),
                                    ShellAlign::H_CENTER,
                                    if count == total { ACCENT_RGB } else { HINT_RGB },
                                );
                            }
                            ProfileRow::Control(element, _) => {
                                let (text, rgb) = if preview.shows(element) {
                                    (&shown_tag, ACCENT_RGB)
                                } else {
                                    (&hidden_tag, MUTED_RGB)
                                };
                                cell(&mut row, checkbox_cell(menu).1, text, ShellAlign::NONE, rgb);
                            }
                            _ => {}
                        }
                        if let (Some(spec), Some(current)) =
                            (item.setting(), &values[index - view.top])
                        {
                            let (mut text, rgb) = format_setting_value(spec, current);
                            if profile.settings.contains_key(spec.key) {
                                text.push_str(" *");
                            }
                            if current.as_bool().is_some() {
                                cell(
                                    &mut row,
                                    checkbox_cell(value).1,
                                    &text,
                                    ShellAlign::NONE,
                                    rgb,
                                );
                            } else {
                                let [previous, field, next] = play_profiles_shell::steps(value);
                                cell(&mut row, previous, "<", ShellAlign::H_CENTER, HINT_RGB);
                                cell(&mut row, field, &text, ShellAlign::H_CENTER, rgb);
                                cell(&mut row, next, ">", ShellAlign::H_CENTER, HINT_RGB);
                            }
                        }
                        row
                    })
                    .collect(),
            )
        };
        let empty = |id| (id == play_profiles_shell::LIST_ID).then(|| tr("VERA:ProfileNoResults"));
        let list_style = GuiStyle {
            cells_of: Some(&cells_of),
            empty_of: Some(&empty),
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
            frame.over.draw(Material::Controls, |out, _| {
                use crate::app::frontend::skirmish_shell_render::{SHELL_CONTROL_DEPTH, chrome};
                let controls = atlas.control_chrome();
                for (i, (item, value)) in visible.zip(&values).enumerate() {
                    let rect = geometry.row(i);
                    if item.is_heading() && selected != Some(view.top + i) {
                        chrome::push_solid_rect(
                            out,
                            atlas,
                            rect,
                            [0.19, 0.035, 0.02],
                            SHELL_CONTROL_DEPTH - 0.00001,
                        );
                    }
                    let mut check = |cell, checked| {
                        let entry = if checked {
                            controls.checkbox_checked_cce_i
                        } else {
                            controls.checkbox_unchecked_cue_i
                        };
                        if let Some(entry) = entry {
                            chrome::push_entry(
                                out,
                                entry,
                                checkbox_cell(cell).0,
                                SHELL_CONTROL_DEPTH - 0.00002,
                            );
                        }
                    };
                    let [_, menu, field] = play_profiles_shell::columns(rect);
                    if let ProfileRow::Control(element, _) = *item {
                        check(menu, preview.shows(element));
                    }
                    if let Some(on) = value.as_ref().and_then(SettingValue::as_bool) {
                        check(field, on);
                    }
                }
            });
        }

        if is_wide {
            let grounds = [layout.edit, list_rect, layout.details];
            frame
                .under
                .extend(main_menu::wide_grounds(shell_art, &grounds));
        } else {
            frame.list_boxes.push((layout.edit, None));
            frame.list_boxes.push((list_rect, geometry.scrollbar));
            frame.list_boxes.push((layout.details, None));
        }
        if let Some(atlas) = atlas {
            frame.over.draw(Material::Controls, |controls, _| {
                for rect in [layout.details, layout.edit] {
                    crate::app::frontend::skirmish_shell_render::paint_list_frame(
                        controls, atlas, rect,
                    );
                }
            });
        }
        if let (Some((gui, root)), Some(atlas)) = (frame.buttons, atlas) {
            let edit_empty = play_profiles.edit_text().is_empty();
            let edit_hint = if play_profiles.rename_draft().is_some() {
                tr("VERA:ProfileRenameHint")
            } else {
                tr("VERA:ProfileSearchHint")
            };
            let hint_of = |id: i32| {
                (id == i32::from(play_profiles_shell::EDIT_ID) && edit_empty)
                    .then(|| (edit_hint.clone(), play_profiles_shell::EDIT_INSET_X))
            };
            let edit_face_of = |id: i32| {
                (id == i32::from(play_profiles_shell::EDIT_ID)).then_some(EditFace::SearchLine)
            };
            #[cfg(not(any(target_os = "android", target_os = "horizon")))]
            let ime_target = Some(crate::app::types::ImeTarget::PlayProfiles);
            #[cfg(any(target_os = "android", target_os = "horizon"))]
            let ime_target = Some(crate::app::types::ImeTarget::Gui);
            let overlay_style = GuiStyle {
                slice_face: true,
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
