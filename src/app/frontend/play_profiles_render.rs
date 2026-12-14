//! Renderer for VERA's Play Profiles family page (`ui::play_profiles_shell`).
//!
//! Draws both the Profiles List view and the searchable Customize checklist
//! using the shared `FamilyFrame` and `CellRow` list painting used by `Mods`.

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
use crate::app::play_profiles::{PlayProfiles, PlayProfilesMode};
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_play_profiles::{
    active_profile_id_in, button_states, filtered_specs_with_strings, resolve_text,
};
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::i18n::{tr, tr_fill};
use crate::render::hud_paint::Material;
use crate::render::movie_backdrop::WidePage;
use crate::render::shell_paint::SHELL_TEXT_RGB_ENABLED;
use crate::ui::movies_credits_shell::{family_list_node, family_list_selected, find_family_list};
use crate::ui::play_profiles_shell::{self, PAGE, PlayProfilesLayout, ROW_TEXT_INSET};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::menu_page;
use crate::ui::shell::slide::ShellFrameWave;
use crate::util::play_profiles::{
    DEFAULT_PROFILE_ID, PlayProfile, SettingKind, SettingScope, SettingSpec, SettingValue,
};
use vera20k_gui::{Prop, Value};

const HINT_RGB: [f32; 3] = [0.76, 0.68, 0.24];
const ACCENT_RGB: [f32; 3] = [0.55, 0.92, 0.58];
const MUTED_RGB: [f32; 3] = [0.72, 0.72, 0.72];

fn format_setting_value(spec: &SettingSpec, value: &SettingValue) -> String {
    match (spec.kind, value) {
        (SettingKind::Bool, SettingValue::Bool(true)) => tr("VERA:ProfileValueOn"),
        (SettingKind::Bool, SettingValue::Bool(false)) => tr("VERA:ProfileValueOff"),
        (SettingKind::OffOrRange { .. }, SettingValue::Int(0)) => tr("VERA:SuperweaponLimitOff"),
        (SettingKind::Pow2OrOff { .. }, SettingValue::Int(0 | 1)) => tr("VERA:UpgradeCrateLimitOff"),
        (_, SettingValue::Int(n)) => n.to_string(),
        (_, SettingValue::Choice(choice)) => match (spec.key, choice.as_str()) {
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
        },
        _ => String::new(),
    }
}

fn list_detail_lines(
    profile: &PlayProfile,
    active: bool,
    notice: Option<&str>,
) -> [String; 5] {
    let status = if active {
        tr("VERA:ProfileStatusActive")
    } else if profile.built_in_preset {
        tr("VERA:ProfileStatusPreset")
    } else if profile.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        tr("VERA:ProfileStatusDefault")
    } else {
        tr("VERA:ProfileStatusCustom")
    };
    let hud_state = if profile.hud_layout.is_some() {
        tr("VERA:ProfileHudIncluded")
    } else {
        tr("VERA:ProfileHudNone")
    };
    let summary = tr_fill(
        "VERA:ProfileSummary",
        &[
            ("overrides", &profile.settings.len().to_string()),
            (
                "pinned",
                &profile
                    .visible
                    .effective_skirmish_game_options()
                    .len()
                    .to_string(),
            ),
            ("hud", &hud_state),
        ],
    );
    let footer = if let Some(notice) = notice {
        notice.to_owned()
    } else if !profile.author.is_empty() {
        tr_fill("VERA:ProfileAuthor", &[("author", &profile.author)])
    } else {
        String::new()
    };
    [
        profile.name.clone(),
        status,
        summary,
        profile.description.clone(),
        footer,
    ]
}

fn customize_detail_lines(
    play_profiles: &PlayProfiles,
    spec: Option<&SettingSpec>,
    strings: &Strings,
) -> [String; 5] {
    let profile_name = play_profiles
        .editing()
        .map(|p| p.name.as_str())
        .unwrap_or("Default");
    let category_name = tr(play_profiles.category().label_key());
    let header = format!("{profile_name} — {category_name}");
    let Some(spec) = spec else {
        return [
            header,
            String::new(),
            String::new(),
            String::new(),
            play_profiles.status_notice().unwrap_or_default().to_owned(),
        ];
    };
    let scope = match spec.scope {
        SettingScope::Local => tr("VERA:ProfileScopeLocal"),
        SettingScope::Skirmish => tr("VERA:ProfileScopeSkirmish"),
    };
    let title = format!("{}  [{scope}]", resolve_text(strings, spec.label_key));
    let value_str = play_profiles
        .editing()
        .map(|p| format_setting_value(spec, &p.effective_value(spec)))
        .unwrap_or_default();
    let pin_suffix = if let Some(control) = spec.skirmish_control
        && play_profiles
            .editing()
            .is_some_and(|p| p.visible.shows_skirmish_control(control))
    {
        format!("  ·  [{}]", tr("VERA:ProfilePinnedTag"))
    } else {
        String::new()
    };
    let value_line = format!("{value_str}{pin_suffix}");
    let help = resolve_text(strings, spec.help_key);
    let notice = play_profiles.status_notice().unwrap_or_default().to_owned();
    [header, title, value_line, help, notice]
}

fn sync_dynamic_controls(
    play_profiles: &PlayProfiles,
    dialogs: &mut DialogController,
    buttons: &[(u16, &'static str, &'static str, bool); 8],
    detail: &[String; 5],
) {
    let Some(root) = dialogs.root_in(PAGE.dialog) else {
        return;
    };
    let gui = dialogs.gui_mut();
    for &(id, label_key, _, enabled) in buttons {
        if let Some(node) = gui.find_id(root, i32::from(id)) {
            crate::ui::shell::page::set_if_changed(
                gui,
                node,
                Prop::Label,
                Value::Text(label_key.to_owned()),
            );
            crate::ui::shell::page::set_if_changed(
                gui,
                node,
                Prop::Enabled,
                Value::Bool(enabled),
            );
        }
    }
    let prompt_key = match play_profiles.mode() {
        PlayProfilesMode::List => play_profiles_shell::LIST_PROMPT_KEY,
        PlayProfilesMode::Customize => play_profiles_shell::CUSTOMIZE_PROMPT_KEY,
    };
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
    buttons: &[(u16, &'static str, &'static str, bool); 8],
) -> Option<&'static str> {
    if dialogs.top_id() != Some(PAGE.dialog) {
        return None;
    }
    if family_list_hovered(dialogs, PAGE.dialog) {
        return Some(match play_profiles.mode() {
            PlayProfilesMode::List => play_profiles_shell::LIST_PROMPT_KEY,
            PlayProfilesMode::Customize => play_profiles_shell::CUSTOMIZE_PROMPT_KEY,
        });
    }
    let hovered = menu_page::hovered_id(dialogs, PAGE.dialog)?;
    if let Some(&(_, _, help_key, _)) = buttons.iter().find(|&&(id, _, _, _)| id == hovered) {
        return (!help_key.is_empty()).then_some(help_key);
    }
    PAGE.button(hovered).map(|b| b.tooltip_key)
}

/// Paint the Play Profiles page. Returns `false` when shell chrome is unavailable.
pub fn render_play_profiles_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    play_profiles: &PlayProfiles,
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
    let buttons = button_states(play_profiles, settings, strings, selected);
    let enabled: [(u16, bool); 8] = buttons.map(|(id, _, _, on)| (id, on));
    let customize = play_profiles.mode() == PlayProfilesMode::Customize;
    let rect_of = |id| layout.rect_of(id, with_edit, customize);
    let tree = page_tree(dialogs, dialog, play_profiles_shell::nodes, rect_of, &enabled);

    let specs = if play_profiles.mode() == PlayProfilesMode::Customize {
        filtered_specs_with_strings(play_profiles, strings)
    } else {
        Vec::new()
    };
    let row_count = match play_profiles.mode() {
        PlayProfilesMode::List => play_profiles.profiles().len(),
        PlayProfilesMode::Customize => specs.len(),
    };
    // Always keep the List widget rect and Edit visibility in sync with the
    // current layout (handles window resize, WideMainMenu toggle, and leaving
    // Customize / Rename before the next pointer event).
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
        PlayProfilesMode::Customize => {
            let picked = selected.and_then(|i| specs.get(i).copied());
            customize_detail_lines(play_profiles, picked, strings)
        }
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
        let (cust_name_w, cust_val_w, cust_pin_w, _) = PlayProfilesLayout::customize_columns(row0);
        let active_tag = tr("VERA:ProfileActiveTag");
        let preset_tag = tr("VERA:ProfilePresetTag");
        let pinned_tag = tr("VERA:ProfilePinnedTag");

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
                            &profile.name,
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
                            &profile.name,
                            ShellAlign::NONE,
                            SHELL_TEXT_RGB_ENABLED,
                        );
                    }
                    row
                })
                .collect(),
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
                    let value_text = play_profiles
                        .editing()
                        .map(|p| format_setting_value(spec, &p.effective_value(spec)))
                        .unwrap_or_default();
                    let (name_w, val_w, pin_w) = (cust_name_w, cust_val_w, cust_pin_w);
                    row.text(
                        ROW_TEXT_INSET,
                        name_w,
                        &name,
                        ShellAlign::NONE,
                        SHELL_TEXT_RGB_ENABLED,
                    );
                    row.text(
                        ROW_TEXT_INSET + name_w,
                        val_w,
                        &value_text,
                        ShellAlign::H_RIGHT,
                        SHELL_TEXT_RGB_ENABLED,
                    );
                    if let Some(control) = spec.skirmish_control {
                        let pinned = play_profiles
                            .editing()
                            .is_some_and(|p| p.visible.shows_skirmish_control(control));
                        let (pin_text, pin_rgb) = if pinned {
                            (format!("[{pinned_tag}]"), ACCENT_RGB)
                        } else {
                            (String::from("[ ]"), MUTED_RGB)
                        };
                        row.text(
                            ROW_TEXT_INSET + name_w + val_w,
                            pin_w,
                            &pin_text,
                            ShellAlign::H_RIGHT,
                            pin_rgb,
                        );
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
