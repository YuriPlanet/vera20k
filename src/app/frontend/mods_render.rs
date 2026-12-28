//! Render glue for VERA's Mods page (`ui::mods_shell`) and Get Mods
//! (`ui::get_mods_shell`): the movie list's parts (`movies_credits_render`)
//! and a second box under the list for what the selected mod says of itself.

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
use crate::app::mod_library::Standing;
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
use crate::ui::get_mods_shell;
use crate::ui::mods_shell::{self, MULTI_PAGE, ModsLayout, PAGE};
use crate::ui::movies_credits_shell::{family_list_selected, find_family_list};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::menu_page::{self, MenuPageSpec};
use crate::ui::shell::slide::ShellFrameWave;
use crate::util::mod_library::{LibraryMod, PackageKind};
use vera20k_gui::{NodeId, NodeSpec, Prop, Value};

/// Row text inset from the row's left edge, as in the movie list, and from
/// its right edge for the mark of the mod in use.
const ROW_TEXT_INSET: i32 = 2;

/// Bright warning amber-orange for the non-blocking Multi-Mod conversion
/// conflict banner at the top of the Mods page.
const MULTI_MOD_WARNING_RGB: [f32; 3] = [1.0, 0.55, 0.2];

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

fn library_title(offered: &LibraryMod) -> String {
    let key = match offered.kind {
        PackageKind::Mod => return offered.title(),
        PackageKind::Bot => "VERA:BotChoice",
        PackageKind::Copilot => "VERA:CopilotMenuCaption",
    };
    crate::i18n::tr_fill(key, &[("name", &offered.title())])
}

/// A download's size in MB: whole ones from 10 on, and never nothing.
fn megabytes(bytes: u64) -> String {
    let size = (bytes as f64 / (1024.0 * 1024.0)).max(0.1);
    format!("{size:.*}", usize::from(size < 10.0))
}

/// [`detail_lines`] for a mod of the library.
fn library_lines(offered: &LibraryMod, standing: Standing) -> [Option<String>; 5] {
    let size = megabytes(offered.byte_length);
    let state = match standing {
        Standing::Available | Standing::Newer => {
            crate::i18n::tr_fill("VERA:GetModsSize", &[("size", &size)])
        }
        Standing::Installed => crate::i18n::tr("VERA:GetModsInstalled"),
        Standing::Unplayable => {
            let needs = offered.needs.as_deref().unwrap_or_default();
            crate::i18n::tr_fill("VERA:ModNeeds", &[("needs", &needs)])
        }
    };
    let filled = |key: &str, name: &str, text: &Option<String>| {
        let text = text.as_ref()?;
        Some(crate::i18n::tr_fill(key, &[(name, text)]))
    };
    [
        Some(library_title(offered)),
        Some(state),
        filled("VERA:ModAuthor", "author", &offered.author),
        offered.about.clone(),
        filled("VERA:ModTerms", "terms", &offered.terms),
    ]
}

fn multi_nodes() -> NodeSpec {
    mods_shell::nodes_for(true)
}

/// One of the two pages: the Mods page lists what is installed, Get Mods what
/// the library offers.
#[derive(Clone, Copy)]
struct ModsPage<'a> {
    mods: &'a Mods,
    library: bool,
    multi_mod: bool,
}

impl ModsPage<'_> {
    fn spec(self) -> &'static MenuPageSpec {
        if self.library {
            &get_mods_shell::PAGE
        } else if self.multi_mod {
            &MULTI_PAGE
        } else {
            &PAGE
        }
    }

    fn nodes(self) -> fn() -> NodeSpec {
        if self.library {
            get_mods_shell::nodes
        } else if self.multi_mod {
            multi_nodes
        } else {
            mods_shell::nodes
        }
    }

    fn layout(self, gpu: &crate::render::gpu::GpuContext, wide: bool) -> ModsLayout {
        use crate::app::frontend::shell_layout::{get_mods_layout, mods_layout_for};
        if self.library {
            get_mods_layout(gpu, wide)
        } else {
            mods_layout_for(gpu, wide, self.multi_mod)
        }
    }

    /// The buttons that are dark while they have nothing to do: Use This Mod
    /// for a selection that is nothing to change to, Check Files for the
    /// original game, Download for a mod that is here or cannot be played.
    fn enabled(self, dialogs: &DialogController, selected: Option<usize>) -> Vec<(u16, bool)> {
        let mods = self.mods;
        if self.library {
            let can = crate::app::shell_get_mods::can_download(mods, dialogs);
            return vec![(get_mods_shell::DOWNLOAD, can)];
        }
        if self.multi_mod {
            let picked_row = selected.and_then(|idx| mods.page().and_then(|rows| rows.get(idx)));
            let multi_pos = picked_row
                .and_then(|r| r.folder.as_deref())
                .and_then(|f| mods.multi_order_of(f));
            let multi_len = mods.multi_draft().map_or(0, <[String]>::len);
            return vec![
                (mods_shell::USE, mods.multi_has_changes()),
                (mods_shell::CHECK, mods.picked_is_mod(selected)),
                (
                    mods_shell::MULTI_TOGGLE,
                    picked_row.is_some_and(|r| {
                        r.folder.is_some() && (multi_pos.is_some() || r.needs.is_none())
                    }),
                ),
                (mods_shell::MULTI_UP, multi_pos.is_some_and(|pos| pos > 0)),
                (
                    mods_shell::MULTI_DOWN,
                    multi_pos.is_some_and(|pos| pos + 1 < multi_len),
                ),
            ];
        }
        vec![
            (mods_shell::USE, mods.switch_to(selected).is_some()),
            (mods_shell::CHECK, mods.picked_is_mod(selected)),
        ]
    }

    /// Whether the currently selected row in Multi-Mod Mode is enabled.
    fn selected_multi_enabled(self, selected: Option<usize>) -> bool {
        if !self.multi_mod {
            return false;
        }
        self.mods
            .page()
            .and_then(|rows| selected.and_then(|idx| rows.get(idx)))
            .and_then(|row| row.folder.as_deref())
            .and_then(|folder| self.mods.multi_order_of(folder))
            .is_some()
    }

    /// Warning banner text when two or more enabled mods in Multi-Mod Mode
    /// ship conflicting full-conversion rulesets.
    fn conflict_warning(self) -> Option<String> {
        if !self.multi_mod {
            return None;
        }
        let slots = self.mods.multi_full_conversion_conflict_slots();
        if slots.len() < 2 {
            return None;
        }
        let slots_text = slots
            .iter()
            .map(|slot| format!("[{slot}]"))
            .collect::<Vec<_>>()
            .join(", ");
        Some(crate::i18n::tr_fill(
            "VERA:MultiModConversionWarning",
            &[("slots", &slots_text)],
        ))
    }

    /// What stands in an empty list, and the lines about the selected row.
    fn texts(
        self,
        selected: Option<usize>,
    ) -> (Option<String>, [Option<String>; 5], Option<&'static str>) {
        let installed = self.mods.page().unwrap_or_default();
        if self.library {
            let library = self.mods.library();
            let offered = selected.and_then(|row| library.mods().get(row));
            let lines = offered.map(|offered| {
                library_lines(offered, self.mods.library().standing(offered, installed))
            });
            let update =
                offered.is_some_and(|item| library.standing(item, installed) == Standing::Newer);
            let button = if update {
                "VERA:Update"
            } else {
                "VERA:Download"
            };
            return (
                library.empty_hint(),
                lines.unwrap_or_default(),
                Some(button),
            );
        }
        let row = selected.and_then(|row| installed.get(row));
        let order = if self.multi_mod {
            row.and_then(|r| r.folder.as_deref())
                .and_then(|f| self.mods.multi_order_of(f))
        } else {
            None
        };
        let toggle_label_key = self.multi_mod.then_some(if order.is_some() {
            "VERA:ModDisable"
        } else {
            "VERA:ModEnable"
        });
        let lines = row.map(|row| detail_lines(row, self.mods.in_use(row), order, self.multi_mod));
        (
            crate::app::mods::none_installed_hint(installed),
            lines.unwrap_or_default(),
            toggle_label_key,
        )
    }

    /// How many rows the list has, once the page is open.
    fn rows(self) -> Option<usize> {
        let installed = self.mods.page()?.len();
        Some(if self.library {
            self.mods.library().mods().len()
        } else {
            installed
        })
    }

    /// Row `index`: the mod's name, and the mark at the row's right.
    fn row(self, index: usize) -> Option<(String, Option<String>)> {
        let installed = self.mods.page()?;
        if self.library {
            let offered = self.mods.library().mods().get(index)?;
            let mark = match self.mods.library().standing(offered, installed) {
                Standing::Installed => crate::i18n::tr("VERA:GetModsInstalled"),
                Standing::Newer => crate::i18n::tr("VERA:GetModsNewer"),
                Standing::Available | Standing::Unplayable => crate::i18n::tr_fill(
                    "VERA:GetModsRowSize",
                    &[("size", &megabytes(offered.byte_length))],
                ),
            };
            return Some((library_title(offered), Some(mark)));
        }
        let listed = installed.get(index)?;
        if self.multi_mod {
            let order = listed
                .folder
                .as_deref()
                .and_then(|f| self.mods.multi_order_of(f));
            if let Some(pos) = order {
                let label = crate::i18n::tr_fill(
                    "VERA:ModOrderBadge",
                    &[
                        ("order", &(pos + 1).to_string()),
                        ("title", &listed.title()),
                    ],
                );
                let active_here = listed.folder.as_deref().is_some_and(|f| {
                    self.mods
                        .active_multi()
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case(f))
                });
                let mark = active_here.then(|| crate::i18n::tr("VERA:ModInUse"));
                return Some((label, mark));
            }
            return Some((
                listed.title().into_owned(),
                Some(crate::i18n::tr("VERA:ModDisabledState")),
            ));
        }
        let in_use = self.mods.in_use(listed);
        Some((
            listed.title().into_owned(),
            in_use.then(|| crate::i18n::tr("VERA:ModInUse")),
        ))
    }
}

/// The page's statics take their texts, written only on a change: the
/// empty list's hint and the selected row's lines, or none.
fn sync_texts(page: ModsPage, dialogs: &mut DialogController, selected: Option<usize>) {
    let Some(root) = dialogs.root_in(page.spec().dialog) else {
        return;
    };
    let (mut hint, mut lines, mut toggle_label_key) = page.texts(selected);
    let mut warning = page.conflict_warning();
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
        if (id == Some(mods_shell::MULTI_TOGGLE) || id == Some(get_mods_shell::DOWNLOAD))
            && let Some(key) = toggle_label_key.take()
        {
            // Buttons render `Prop::Label` ahead of `Prop::Text`, so update
            // `Prop::Label` with the string key to flip Enable/Disable cleanly.
            crate::ui::shell::page::set_if_changed(
                gui,
                child,
                Prop::Label,
                Value::Text(key.to_owned()),
            );
            continue;
        }
        let text = match id {
            Some(mods_shell::HINT_TEXT) => hint.take(),
            Some(mods_shell::WARNING_TEXT) => warning.take(),
            Some(id) => match mods_shell::DETAIL_TEXTS.iter().position(|text| *text == id) {
                Some(line) => lines[line].take(),
                None => continue,
            },
            None => continue,
        };
        let text = Value::Text(text.unwrap_or_default());
        crate::ui::shell::page::set_if_changed(gui, child, Prop::Text, text);
    }
}

/// Hover help for the page's status line.
fn mods_status_key(
    page: ModsPage,
    controller: &DialogController,
    selected: Option<usize>,
) -> Option<&'static str> {
    let spec = page.spec();
    if controller.top_id() != Some(spec.dialog) {
        return None;
    }
    if family_list_hovered(controller, spec.dialog) {
        return Some(if page.library {
            get_mods_shell::PROMPT_KEY
        } else {
            mods_shell::PROMPT_KEY
        });
    }
    let hovered = menu_page::hovered_id(controller, spec.dialog)?;
    if page.multi_mod && hovered == mods_shell::MULTI_TOGGLE {
        return Some(if page.selected_multi_enabled(selected) {
            "VERA:ModDisableHelp"
        } else {
            "VERA:ModEnableHelp"
        });
    }
    spec.button(hovered).map(|button| button.tooltip_key)
}

/// Paint the Mods page, or Get Mods when that is `kind`. Returns `false` when
/// the shell chrome is missing.
pub fn render_mods_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    mods: &Mods,
    kind: ShellSlideKind,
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
    let library = kind == ShellSlideKind::GetMods;
    let page = ModsPage {
        mods,
        library,
        multi_mod: !library && mods.multi_draft().is_some(),
    };
    let spec = page.spec();
    let layout = page.layout(&renderer.gpu, shell_layout.wide());
    let (scale, dialog) = (layout.page.scale, spec.dialog);
    let selected = family_list_selected(dialogs, dialog);
    let enabled = page.enabled(dialogs, selected);
    let rect_of = |id| layout.rect_of(id);
    let tree = page_tree(dialogs, dialog, page.nodes(), rect_of, &enabled);
    // Android: the name dialog's widgets; the dialog itself is drawn after
    // the page, in `shell_mods::draw_name_dialog_over`.
    #[cfg(target_os = "android")]
    crate::app::shell_mods::sync_name_dialog(&renderer.gpu, shell_art, mods, dialogs);
    sync_texts(page, dialogs, selected);
    let status = mods_status_key(page, dialogs, selected);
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
    let mut frame = FamilyFrame::new("Mods Shell", &layout.page, panel, spec.title_key)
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
    if let Some(rows) = page.rows().filter(|_| !leaving)
        && let Some(node) = find_family_list(controller, dialog)
        && let (Some(geometry), Some(view)) = (gui.list_geometry(node), gui.list_view(node))
    {
        // The list over its widget, its rows the mods' names with a mark at
        // the row's right: only the rows it shows are named. The row's text
        // keeps two pixels from either end.
        let shown = view.top..view.top + geometry.visible_rows;
        let text_w = geometry.row(0).w - 2 * ROW_TEXT_INSET;
        let cells_of = |id: i32| {
            (id == mods_shell::LIST_ID).then(|| {
                (0..rows)
                    .map(|index| {
                        let mut row = CellRow {
                            window: true,
                            ..CellRow::default()
                        };
                        if !shown.contains(&index) {
                            return row;
                        }
                        let (x, rgb) = (ROW_TEXT_INSET, SHELL_TEXT_RGB_ENABLED);
                        let (name, mark) = page.row(index).unwrap_or_default();
                        if let Some(mark) = mark {
                            // The name keeps the row's left three quarters.
                            let name_w = text_w * 3 / 4;
                            row.text(x, name_w, &name, ShellAlign::NONE, rgb);
                            let rest = text_w - name_w;
                            row.text(x + name_w, rest, &mark, ShellAlign::H_RIGHT, rgb);
                        } else {
                            row.text(x, text_w, &name, ShellAlign::NONE, rgb);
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
        let warning_banner = page
            .conflict_warning()
            .map(|_| layout.warning_banner_rect());
        if is_wide {
            let mut grounds = vec![layout.list, layout.details];
            if let Some(banner) = warning_banner {
                grounds.push(banner);
            }
            let draw = main_menu::wide_grounds(shell_art, &grounds);
            frame.under.extend(draw);
        } else {
            frame.list_boxes.push((layout.list, geometry.scrollbar));
            frame.list_boxes.push((layout.details, None));
            if let Some(banner) = warning_banner {
                frame.list_boxes.push((banner, None));
            }
        }
        if let Some(atlas) = atlas {
            frame.over.draw(Material::Controls, |details, _| {
                crate::app::frontend::skirmish_shell_render::paint_list_frame(
                    details,
                    atlas,
                    layout.details,
                );
                if let Some(banner) = warning_banner {
                    crate::app::frontend::skirmish_shell_render::paint_list_frame(
                        details, atlas, banner,
                    );
                }
            });
        }
        // The hint, the selected mod's lines, the caption and any conversion
        // conflict warning, from their statics.
        if let (Some((gui, root)), Some(atlas)) = (frame.buttons, atlas) {
            let rgb_of = |id: i32| {
                (id == i32::from(mods_shell::WARNING_TEXT)).then_some(MULTI_MOD_WARNING_RGB)
            };
            let style = GuiStyle {
                rgb_of: Some(&rgb_of),
                ..Default::default()
            };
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
