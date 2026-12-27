//! Render glue for VERA's Mods page (`ui::mods_shell`): the movie list's
//! parts (`movies_credits_render`) and a second box under the list for what
//! the selected mod says of itself.

use std::borrow::Cow;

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
use crate::app::frontend::skirmish_shell_render::gui_paint::{CellRow, GuiStyle, paint_gui_into};
use crate::app::input::state::MatchInputState;
use crate::app::mods::{Listed, Mods};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::render::hud_paint::Material;
use crate::render::movie_backdrop::WidePage;
use crate::render::shell_paint::SHELL_TEXT_RGB_ENABLED;
use crate::ui::mods_shell::{self, MULTI_PAGE, PAGE};
use crate::ui::movies_credits_shell::{family_list_selected, find_family_list};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::menu_page;
use crate::ui::shell::slide::ShellFrameWave;
use vera20k_gui::{NodeId, Prop, Value};

/// Row text inset from the row's left edge, as in the movie list, and from
/// its right edge for the mark of the mod in use.
const ROW_TEXT_INSET: i32 = 2;

/// What the box under the list says about `row`, a line each: its name,
/// whether it is in use / enabled / disabled or what it needs, who made it,
/// what it is, and its terms ([`mods_shell::DETAIL_TEXTS`]).
fn detail_lines(row: &Listed, in_use: bool, multi_order: Option<usize>, multi_mod: bool) -> [Option<String>; 5] {
    let state: Option<String> = if multi_mod {
        if let Some(order) = multi_order {
            Some(crate::i18n::tr_fill(
                "VERA:ModEnabledAt",
                &[("order", &(order + 1).to_string())],
            ))
        } else if let Some(needs) = row.needs.as_ref() {
            Some(crate::i18n::tr_fill("VERA:ModNeeds", &[("needs", needs)]))
        } else {
            Some(crate::i18n::tr("VERA:ModDisabledState"))
        }
    } else if in_use {
        Some(crate::i18n::tr("VERA:ModInUse"))
    } else {
        row.needs
            .as_ref()
            .map(|needs| crate::i18n::tr_fill("VERA:ModNeeds", &[("needs", needs)]))
    };
    let author = row
        .author
        .as_ref()
        .map(|author| crate::i18n::tr_fill("VERA:ModAuthor", &[("author", author)]));
    let terms = row
        .terms
        .as_ref()
        .map(|terms| crate::i18n::tr_fill("VERA:ModTerms", &[("terms", terms)]));
    [
        Some(row.title().into_owned()),
        state,
        author,
        row.about().map(Cow::into_owned),
        terms,
    ]
}

/// The page's statics take their texts, written only on a change: the
/// empty folder's hint and the selected row's lines, or none.
fn sync_texts(mods: &Mods, dialogs: &mut DialogController, selected: Option<usize>, multi_mod: bool) {
    let dialog = PAGE.dialog;
    let Some(root) = dialogs.root_in(dialog) else {
        return;
    };
    // The hint, then the five lines.
    let mut texts: [Option<String>; 6] = Default::default();
    let mut toggle_label: Option<String> = None;
    if let Some(page) = mods.page() {
        texts[0] = crate::app::mods::none_installed_hint(page);
        if let Some(row) = selected.and_then(|selected| page.get(selected)) {
            let order = row.folder.as_deref().and_then(|f| mods.multi_order_of(f));
            if multi_mod {
                toggle_label = Some(crate::i18n::tr(if order.is_some() {
                    "VERA:ModDisable"
                } else {
                    "VERA:ModEnable"
                }));
            }
            let lines = detail_lines(row, mods.in_use(row), order, multi_mod);
            for (text, line) in texts[1..].iter_mut().zip(lines) {
                *text = line;
            }
        } else if multi_mod {
            toggle_label = Some(crate::i18n::tr("VERA:ModEnable"));
        }
    }
    let gui = dialogs.gui_mut();
    let count = gui.tree().children(root).map_or(0, <[NodeId]>::len);
    for index in 0..count {
        let Some(child) = gui
            .tree()
            .children(root)
            .ok()
            .and_then(|c| c.get(index).copied())
        else {
            break;
        };
        let id = gui.id_of(child).and_then(|id| u16::try_from(id).ok());
        if id == Some(mods_shell::MULTI_TOGGLE)
            && let Some(label) = toggle_label.take()
        {
            crate::ui::shell::page::set_if_changed(gui, child, Prop::Text, Value::Text(label));
            continue;
        }
        let slot = match id {
            Some(mods_shell::HINT_TEXT) => 0,
            Some(id) => match mods_shell::DETAIL_TEXTS.iter().position(|text| *text == id) {
                Some(line) => line + 1,
                None => continue,
            },
            None => continue,
        };
        let text = Value::Text(texts[slot].take().unwrap_or_default());
        crate::ui::shell::page::set_if_changed(gui, child, Prop::Text, text);
    }
}

/// Hover help for the page's status line.
fn mods_status_key(
    shell_controller: &DialogController,
    page: &menu_page::MenuPageSpec,
) -> Option<&'static str> {
    let controller = shell_controller;
    if controller.top_id() != Some(page.dialog) {
        return None;
    }
    if family_list_hovered(shell_controller, page.dialog) {
        return Some(mods_shell::PROMPT_KEY);
    }
    page.button(menu_page::hovered_id(controller, page.dialog)?)
        .map(|button| button.tooltip_key)
}

/// Paint the Mods page. Returns `false` when the shell chrome is missing.
pub fn render_mods_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    mods: &Mods,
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
    let multi_mod = mods.multi_draft().is_some();
    let page_spec = if multi_mod { &MULTI_PAGE } else { &PAGE };
    let layout = crate::app::frontend::shell_layout::mods_layout_for(
        &renderer.gpu,
        shell_layout.wide(),
        multi_mod,
    );
    let (scale, dialog) = (layout.page.scale, page_spec.dialog);
    // Use This Mod is dark while the selection is nothing to change to, Check
    // Files while it is the original game.
    let selected = family_list_selected(dialogs, dialog);
    let picked_row = selected.and_then(|idx| mods.page().and_then(|rows| rows.get(idx)));
    let multi_pos = picked_row
        .and_then(|r| r.folder.as_deref())
        .and_then(|f| mods.multi_order_of(f));
    let multi_len = mods.multi_draft().map_or(0, <[String]>::len);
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
        (mods_shell::MULTI_CLEAR, multi_mod && multi_len > 0),
    ];
    let rect_of = |id| layout.rect_of(id);
    let tree = page_tree(
        dialogs,
        dialog,
        || mods_shell::nodes_for(multi_mod),
        rect_of,
        &enabled,
    );
    // Android: the name dialog's widgets; the dialog itself is drawn after
    // the page, in `shell_mods::draw_name_dialog_over`.
    #[cfg(target_os = "android")]
    crate::app::shell_mods::sync_name_dialog(&renderer.gpu, shell_art, mods, dialogs);
    sync_texts(mods, dialogs, selected, multi_mod);
    let status = mods_status_key(dialogs, page_spec);
    let kind = ShellSlideKind::Mods;
    let panel = page_panel_state(
        shell_art,
        chrome,
        exit_wave,
        strings,
        kind,
        true,
        status,
        layout.page.status_help,
        None,
        None,
    );
    // As for the movie list: the teardown slide repaints the dialog over its
    // children, and nothing draws them again before it is gone.
    let leaving = panel.leaving;
    let mut frame = FamilyFrame::new("Mods Shell", &layout.page, panel, PAGE.title_key)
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
    // Android: the name dialog is painted over the finished page, so the
    // page's pass must not draw the cursor under the dialog's art; the
    // dialog's own pass draws it last.
    #[cfg(target_os = "android")]
    {
        frame.cursor = mods.name_dialog().is_none();
    }
    let controller = &*dialogs;
    let gui = controller.gui();
    if let Some(page) = mods.page().filter(|_| !leaving)
        && let Some(node) = find_family_list(controller, dialog)
        && let (Some(geometry), Some(view)) = (gui.list_geometry(node), gui.list_view(node))
    {
        // The list over its widget, its rows the mods' names, the one in use
        // marked at the row's right: only the rows it shows are named. The
        // row's text keeps two pixels from either end.
        let shown = view.top..view.top + geometry.visible_rows;
        let text_w = geometry.row(0).w - 2 * ROW_TEXT_INSET;
        let in_use = crate::i18n::tr("VERA:ModInUse");
        let disabled_label = crate::i18n::tr("VERA:ModDisabledState");
        let cells_of = |id: i32| {
            (id == mods_shell::LIST_ID).then(|| {
                let rows = page.iter().enumerate();
                rows.map(|(index, listed)| {
                    let mut row = CellRow {
                        window: true,
                        ..CellRow::default()
                    };
                    if !shown.contains(&index) {
                        return row;
                    }
                    let (x, rgb) = (ROW_TEXT_INSET, SHELL_TEXT_RGB_ENABLED);
                    if multi_mod {
                        let order = listed
                            .folder
                            .as_deref()
                            .and_then(|f| mods.multi_order_of(f));
                        let name_w = text_w * 3 / 4;
                        let rest = text_w - name_w;
                        if let Some(pos) = order {
                            let label = crate::i18n::tr_fill(
                                "VERA:ModOrderBadge",
                                &[
                                    ("order", &(pos + 1).to_string()),
                                    ("title", &listed.title()),
                                ],
                            );
                            row.text(x, name_w, &label, ShellAlign::NONE, rgb);
                            let active_here = listed.folder.as_deref().is_some_and(|f| {
                                mods.active_multi()
                                    .iter()
                                    .any(|a| a.eq_ignore_ascii_case(f))
                            });
                            if active_here {
                                row.text(x + name_w, rest, &in_use, ShellAlign::H_RIGHT, rgb);
                            }
                        } else {
                            row.text(x, name_w, &listed.title(), ShellAlign::NONE, rgb);
                            row.text(x + name_w, rest, &disabled_label, ShellAlign::H_RIGHT, rgb);
                        }
                    } else if mods.in_use(listed) {
                        // The name keeps the row's left three quarters.
                        let name_w = text_w * 3 / 4;
                        row.text(x, name_w, &listed.title(), ShellAlign::NONE, rgb);
                        let rest = text_w - name_w;
                        row.text(x + name_w, rest, &in_use, ShellAlign::H_RIGHT, rgb);
                    } else {
                        row.text(x, text_w, &listed.title(), ShellAlign::NONE, rgb);
                    }
                    row
                })
                .collect()
            })
        };
        let style = GuiStyle {
            cells_of: Some(&cells_of),
            ..Default::default()
        };
        // Without the control art none of it paints.
        let atlas = shell_art.skirmish_chrome();
        if let Some(atlas) = atlas {
            let over = &mut frame.over;
            paint_gui_into(
                over,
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
                style,
            );
        }
        if is_wide {
            let grounds = [layout.list, layout.details];
            let draw = main_menu::wide_grounds(shell_art, &grounds);
            frame.under.extend(draw);
        } else {
            frame.list_boxes.push((layout.list, geometry.scrollbar));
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
        }
        // The hint, the selected mod's lines and the caption, from their
        // statics.
        if let (Some((gui, root)), Some(atlas)) = (frame.buttons, atlas) {
            let (over, style) = (&mut frame.over, GuiStyle::default());
            paint_gui_into(
                over,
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
                style,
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
    // Android: New Mod's dialog goes over the finished page, as a message box
    // would, so the page's own text cannot cover it.
    #[cfg(target_os = "android")]
    crate::app::shell_mods::draw_name_dialog_over(
        platform,
        renderer,
        shell_art,
        chrome.screen(),
        mods,
        dialogs,
        shell_layout,
        input,
        match_presentation,
        cursor_ctx,
        encoder,
        destination,
    );
    Ok(true)
}
