//! Render glue for VERA's Mods page (`ui::mods_shell`), Mix Mods
//! (`ui::mix_mods_shell`) and Get Mods (`ui::get_mods_shell`): the movie list's parts (`movies_credits_render`)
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
use crate::app::mod_library::{Standing, package_title};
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
use crate::ui::mix_mods_shell;
use crate::ui::mods_shell::{self, ModsLayout, PAGE};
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

/// Bright warning amber-orange for the non-blocking conversion conflict
/// banner at the top of Mix Mods.
const WARNING_RGB: [f32; 3] = [1.0, 0.55, 0.2];

/// What the box under the list says about `row`, a line each: its name,
/// `state`, who made it, what it is, and its terms
/// ([`mods_shell::DETAIL_TEXTS`]).
fn detail_lines(row: &Listed, state: Option<String>) -> [Option<String>; 5] {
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

/// A download's size in MB: whole ones from 10 on, and never nothing.
fn megabytes(bytes: u64) -> String {
    let size = (bytes as f64 / (1024.0 * 1024.0)).max(0.1);
    format!("{size:.*}", usize::from(size < 10.0))
}

fn library_description(offered: &LibraryMod) -> Option<String> {
    let about = offered.about.as_deref()?;
    if offered.kind == PackageKind::Copilot
        && offered.name == "Auto Commander"
        && let Some(text) = crate::i18n::translate_if_unchanged("VERA:AutoCommanderAbout", about)
    {
        return Some(text);
    }
    Some(about.to_owned())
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
        Some(package_title(offered.kind, offered.title())),
        Some(state),
        filled("VERA:ModAuthor", "author", &offered.author),
        library_description(offered),
        filled("VERA:ModTerms", "terms", &offered.terms),
    ]
}

/// What a mix's row is marked with.
fn mix_kind(row: &Listed) -> String {
    crate::i18n::tr_fill("VERA:MixOf", &[("count", &row.mix.len().to_string())])
}

/// Mix Mods' first button, for a mod that is in the mix or not.
fn add_button(in_mix: bool) -> (&'static str, &'static str) {
    if in_mix {
        ("VERA:MixRemove", "VERA:MixRemoveHelp")
    } else {
        ("VERA:MixAdd", "VERA:MixAddHelp")
    }
}

/// Get Mods' one button for a mod that stands so.
fn library_button(standing: Option<Standing>) -> (&'static str, &'static str) {
    match standing {
        Some(Standing::Installed) => ("VERA:ModUninstall", "VERA:ModUninstallHelp"),
        Some(Standing::Newer) => ("VERA:Update", "VERA:GetModsDownloadHelp"),
        _ => ("VERA:Download", "VERA:GetModsDownloadHelp"),
    }
}

/// Which of the three pages: the Mods page lists what is installed, Mix Mods
/// the mods to put together, Get Mods what the library offers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Installed,
    Mix,
    Library,
}

#[derive(Clone, Copy)]
struct ModsPage<'a> {
    mods: &'a Mods,
    shown: Shown,
}

impl ModsPage<'_> {
    fn spec(self) -> &'static MenuPageSpec {
        match self.shown {
            Shown::Installed => &PAGE,
            Shown::Mix => &mix_mods_shell::PAGE,
            Shown::Library => &get_mods_shell::PAGE,
        }
    }

    fn nodes(self) -> fn() -> NodeSpec {
        match self.shown {
            Shown::Installed => mods_shell::nodes,
            Shown::Mix => mix_mods_shell::nodes,
            Shown::Library => get_mods_shell::nodes,
        }
    }

    fn prompt(self) -> &'static str {
        match self.shown {
            Shown::Installed => mods_shell::PROMPT_KEY,
            Shown::Mix if self.mods.editing_mix() => "VERA:MixSaveHelp",
            Shown::Mix => mix_mods_shell::PROMPT_KEY,
            Shown::Library => get_mods_shell::PROMPT_KEY,
        }
    }

    fn layout(self, gpu: &crate::render::gpu::GpuContext, wide: bool) -> ModsLayout {
        use crate::app::frontend::shell_layout::{get_mods_layout, mix_mods_layout, mods_layout};
        match self.shown {
            Shown::Installed => mods_layout(gpu, wide),
            Shown::Mix => mix_mods_layout(gpu, wide),
            Shown::Library => get_mods_layout(gpu, wide),
        }
    }

    /// The buttons that are dark while they have nothing to do: Play for what is
    /// played already, Mix Mods without two mods, Delete for the original game,
    /// Create Mix without two mods in the mix, Download for a mod that cannot be
    /// played.
    fn enabled(self, dialogs: &DialogController, selected: Option<usize>) -> Vec<(u16, bool)> {
        let mods = self.mods;
        let row = selected.and_then(|idx| mods.page().and_then(|rows| rows.get(idx)));
        match self.shown {
            Shown::Installed => vec![
                (mods_shell::USE, row.is_some_and(|row| mods.can_switch_to(row))),
                (
                    mods_shell::MIX,
                    row.is_some_and(|row| !row.mix.is_empty()) || mods.can_mix(),
                ),
                (mods_shell::DELETE, row.is_some_and(|row| !row.is_original())),
            ],
            Shown::Mix => crate::app::shell_mix_mods::enabled(mods, row).to_vec(),
            Shown::Library => {
                let can = crate::app::shell_get_mods::can_act(mods, dialogs);
                vec![(get_mods_shell::DOWNLOAD, can)]
            }
        }
    }

    /// `row`'s place in the mix, from 0.
    fn position(self, row: Option<&Listed>) -> Option<usize> {
        self.mods.position_of(row?.folder.as_deref()?)
    }

    /// The line under `row`'s name.
    fn state(self, row: &Listed) -> Option<String> {
        if let Some(position) = self.position(Some(row)).filter(|_| self.shown == Shown::Mix) {
            let order = (position + 1).to_string();
            return Some(crate::i18n::tr_fill("VERA:MixNumber", &[("order", &order)]));
        }
        if let Some(missing) = &row.missing {
            return Some(crate::i18n::tr_fill("VERA:MixMissing", &[("mods", missing)]));
        }
        if let Some(needs) = &row.needs {
            return Some(crate::i18n::tr_fill("VERA:ModNeeds", &[("needs", needs)]));
        }
        let key = match self.shown {
            Shown::Mix => "VERA:MixOut",
            _ if self.mods.in_use(row) => "VERA:ModInUse",
            _ if !row.mix.is_empty() => return Some(mix_kind(row)),
            _ => row.folder.is_some().then_some("VERA:GetModsInstalled")?,
        };
        Some(crate::i18n::tr(key))
    }

    /// Mix Mods' warning when two or more mods of the mix ship conflicting
    /// full-conversion rulesets.
    fn conflict_warning(self) -> Option<String> {
        if self.shown != Shown::Mix {
            return None;
        }
        let slots = self.mods.full_conversion_conflict_slots();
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

    /// What stands in an empty list, the lines about the selected row, and the
    /// buttons whose captions change with it.
    fn texts(
        self,
        selected: Option<usize>,
    ) -> (
        Option<String>,
        [Option<String>; 5],
        [Option<(u16, &'static str)>; 2],
    ) {
        let installed = self.mods.page().unwrap_or_default();
        if self.shown == Shown::Library {
            let library = self.mods.library();
            let offered = selected.and_then(|row| library.mods().get(row));
            let lines = offered.map(|offered| {
                library_lines(offered, self.mods.library().standing(offered, installed))
            });
            let (button, _) = library_button(
                offered.map(|offered| library.standing(offered, installed)),
            );
            return (
                library.empty_hint(),
                lines.unwrap_or_default(),
                [Some((get_mods_shell::DOWNLOAD, button)), None],
            );
        }
        let row = selected.and_then(|row| installed.get(row));
        let lines = row.map(|row| detail_lines(row, self.state(row)));
        let mix = self.shown == Shown::Mix;
        let edit_mix = row.is_some_and(|row| !row.mix.is_empty());
        let labels = if mix {
            let create = if self.mods.editing_mix() {
                "VERA:MixSave"
            } else {
                "VERA:MixCreate"
            };
            [
                Some((
                    mix_mods_shell::ADD,
                    add_button(self.position(row).is_some()).0,
                )),
                Some((mix_mods_shell::CREATE, create)),
            ]
        } else if self.shown == Shown::Installed {
            let key = if edit_mix {
                "VERA:MixEdit"
            } else {
                "VERA:MixMods"
            };
            [Some((mods_shell::MIX, key)), None]
        } else {
            [None, None]
        };
        (
            (!mix)
                .then(|| crate::app::mods::none_installed_hint(installed))
                .flatten(),
            lines.unwrap_or_default(),
            labels,
        )
    }

    /// How many rows the list has, once the page is open.
    fn rows(self) -> Option<usize> {
        let installed = self.mods.page()?.len();
        Some(if self.shown == Shown::Library {
            self.mods.library().mods().len()
        } else {
            installed
        })
    }

    /// Row `index`: the mod's name, and the mark at the row's right.
    fn row(self, index: usize) -> Option<(String, Option<String>)> {
        let installed = self.mods.page()?;
        if self.shown == Shown::Library {
            let offered = self.mods.library().mods().get(index)?;
            let mark = match self.mods.library().standing(offered, installed) {
                Standing::Installed => crate::i18n::tr("VERA:GetModsInstalled"),
                Standing::Newer => crate::i18n::tr("VERA:GetModsNewer"),
                Standing::Available | Standing::Unplayable => crate::i18n::tr_fill(
                    "VERA:GetModsRowSize",
                    &[("size", &megabytes(offered.byte_length))],
                ),
            };
            return Some((package_title(offered.kind, offered.title()), Some(mark)));
        }
        let listed = installed.get(index)?;
        let title = listed.title().into_owned();
        if self.shown == Shown::Installed {
            let mark = if self.mods.in_use(listed) {
                Some(crate::i18n::tr("VERA:ModInUse"))
            } else {
                (!listed.mix.is_empty()).then(|| mix_kind(listed))
            };
            return Some((title, mark));
        }
        let Some(position) = self.position(Some(listed)) else {
            return Some((title, None));
        };
        let label = crate::i18n::tr_fill(
            "VERA:ModOrderBadge",
            &[("order", &(position + 1).to_string()), ("title", &title)],
        );
        Some((label, Some(crate::i18n::tr("VERA:MixIn"))))
    }
}

/// The page's statics take their texts, written only on a change: the
/// empty list's hint and the selected row's lines, or none.
fn sync_texts(page: ModsPage, dialogs: &mut DialogController, selected: Option<usize>) {
    let Some(root) = dialogs.root_in(page.spec().dialog) else {
        return;
    };
    let (mut hint, mut lines, labels) = page.texts(selected);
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
        let label = match id {
            Some(mods_shell::PROMPT_TEXT) if page.shown == Shown::Mix => Some(page.prompt()),
            _ => labels
                .iter()
                .flatten()
                .find_map(|&(button, key)| (id == Some(button)).then_some(key)),
        };
        if let Some(key) = label {
            // Buttons render `Prop::Label` ahead of `Prop::Text`, so update
            // `Prop::Label` with the string key to flip it cleanly.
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
        return Some(page.prompt());
    }
    let hovered = menu_page::hovered_id(controller, spec.dialog)?;
    let rows = page.mods.page().unwrap_or_default();
    match hovered {
        mix_mods_shell::ADD => {
            let row = selected.and_then(|row| rows.get(row));
            return Some(add_button(page.position(row).is_some()).1);
        }
        mods_shell::MIX => {
            let row = selected.and_then(|row| rows.get(row));
            let key = if row.is_some_and(|row| !row.mix.is_empty()) {
                "VERA:MixEditHelp"
            } else {
                "VERA:MixModsHelp"
            };
            return Some(key);
        }
        mix_mods_shell::CREATE => {
            let key = if page.mods.editing_mix() {
                "VERA:MixSaveHelp"
            } else {
                "VERA:MixCreateHelp"
            };
            return Some(key);
        }
        get_mods_shell::DOWNLOAD => {
            let library = page.mods.library();
            let offered = selected.and_then(|row| library.mods().get(row));
            let standing = offered.map(|offered| library.standing(offered, rows));
            return Some(library_button(standing).1);
        }
        _ => {}
    }
    spec.button(hovered).map(|button| button.tooltip_key)
}

/// Paint the Mods page, or Mix Mods or Get Mods when that is `kind`. Returns `false` when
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
    let shown = match kind {
        ShellSlideKind::MixMods => Shown::Mix,
        ShellSlideKind::GetMods => Shown::Library,
        _ => Shown::Installed,
    };
    let page = ModsPage { mods, shown };
    let spec = page.spec();
    let layout = page.layout(&renderer.gpu, shell_layout.wide());
    let (scale, dialog) = (layout.page.scale, spec.dialog);
    let selected = family_list_selected(dialogs, dialog);
    let enabled = page.enabled(dialogs, selected);
    let rect_of = |id| layout.rect_of(id);
    let tree = page_tree(dialogs, dialog, page.nodes(), rect_of, &enabled);
    // The name dialog's widgets; the dialog itself is drawn after the page, in
    // `shell_mods::draw_name_dialog_over`.
    crate::app::shell_mods::sync_name_dialog(renderer, shell_art, mods, dialogs, dialog, scale);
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
    // The name dialog is painted over the finished page, so the page's pass
    // must not draw the cursor under the dialog's art; the dialog's own pass
    // draws it last.
    frame.cursor = mods.name_dialog().is_none();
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
                (id == i32::from(mods_shell::WARNING_TEXT)).then_some(WARNING_RGB)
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
    // The name dialog goes over the finished page, as a message box would, so
    // the page's own text cannot cover it.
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

#[cfg(all(test, tests_app_frontend_render))]
mod tests {
    use super::*;
    use crate::app::mods::Mods;

    #[test]
    fn auto_commander_keeps_revised_or_absent_catalog_instructions() {
        let mut offered = LibraryMod {
            kind: PackageKind::Copilot,
            name: "Auto Commander".into(),
            version: "0.1.0".into(),
            about: None,
            author: None,
            terms: None,
            needs: None,
            file_name: "Auto Commander 0.1.0.wasm".into(),
            sha256: "a".repeat(64),
            byte_length: 8,
            installed_length: 8,
        };
        assert_eq!(library_description(&offered), None);
        offered.about = Some("The controls have changed.".into());
        assert_eq!(library_description(&offered), offered.about);
        offered.about = Some(
            concat!(
                "Offline Skirmish. Choose Yes if prompted. On 0.5.4, pick Auto Commander in ",
                "Co-pilot, then reopen that menu and enable Allow Automation. Click Auto ",
                "Commander at bottom left to start or stop. Pick tasks in Settings. Leave ",
                "the MCV unselected and ungrouped to let it deploy.",
            )
            .into(),
        );
        assert_eq!(
            library_description(&offered),
            Some(crate::i18n::tr("VERA:AutoCommanderAbout"))
        );
    }

    #[test]
    fn the_mix_caption_tracks_the_list_hint_when_reusing_the_dialog() {
        let mut mods = Mods::default();
        let mut dialogs = DialogController::default();
        let dialog = mix_mods_shell::DIALOG;
        dialogs.ensure_active(dialog);
        let root = dialogs.root_in(dialog).unwrap();
        crate::ui::shell::page::ensure_built(dialogs.gui_mut(), root, mix_mods_shell::nodes);
        mods.edit_mix(&["Gamma".into(), "Alpha".into()]);
        for expected in ["VERA:MixSaveHelp", mix_mods_shell::PROMPT_KEY] {
            let page = ModsPage {
                mods: &mods,
                shown: Shown::Mix,
            };
            sync_texts(page, &mut dialogs, None);
            assert_eq!(page.prompt(), expected);
            assert_eq!(
                dialogs.prop(dialog, mods_shell::PROMPT_TEXT, Prop::Label),
                Some(&Value::Text(expected.to_owned()))
            );
            mods.clear_draft();
        }
    }

    #[test]
    fn the_mods_page_names_its_button_edit_mix_for_a_selected_mix() {
        let mut mix_row = Listed::for_test("Favourites", "1.0");
        mix_row.folder = None;
        mix_row.mix = vec!["Gamma".into(), "Alpha".into()];
        let mod_row = Listed::for_test("Alpha", "1.0");
        let mut mods = Mods::default();
        mods.set_page(Some(vec![mix_row, mod_row]));
        let page = ModsPage {
            mods: &mods,
            shown: Shown::Installed,
        };
        assert_eq!(
            page.texts(Some(0)).2,
            [Some((mods_shell::MIX, "VERA:MixEdit")), None]
        );
        assert_eq!(
            page.texts(Some(1)).2,
            [Some((mods_shell::MIX, "VERA:MixMods")), None]
        );
        assert_eq!(
            page.texts(None).2,
            [Some((mods_shell::MIX, "VERA:MixMods")), None]
        );
        let mix_page = ModsPage {
            mods: &mods,
            shown: Shown::Mix,
        };
        assert_eq!(mix_page.prompt(), mix_mods_shell::PROMPT_KEY);
        assert_eq!(
            mix_page.texts(Some(1)).2,
            [
                Some((mix_mods_shell::ADD, "VERA:MixAdd")),
                Some((mix_mods_shell::CREATE, "VERA:MixCreate")),
            ]
        );
        mods.edit_mix(&["Gamma".into(), "Alpha".into()]);
        let editing = ModsPage {
            mods: &mods,
            shown: Shown::Mix,
        };
        assert_eq!(editing.prompt(), "VERA:MixSaveHelp");
        assert_eq!(
            editing.texts(Some(1)).2,
            [
                Some((mix_mods_shell::ADD, "VERA:MixRemove")),
                Some((mix_mods_shell::CREATE, "VERA:MixSave")),
            ]
        );
    }
}
