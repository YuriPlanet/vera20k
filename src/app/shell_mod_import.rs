//! Add Mod collects the parts of one mod, then prepares them off the UI thread.
//! Only the open dialog can make the finished folder visible in Mods. Get Mods
//! downloads a mod of the library and prepares it the same way
//! ([`download_mod`]). Before anything is chosen, its box also offers to make a
//! mod instead ([`is_make_own`]).
//!
//! Its boxes are [`ShellBox`]es in VERA's [`Footer`] arrangement. While the
//! parts are previewed, More, Move Up and Move Down stand over the footer and
//! a `List` node of the box's dialog holds the ordered parts: the gui owns its
//! selection, top and scrollbar; [`Selection`] keeps them while a box is
//! rebuilt.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::{
    MainMenuOwner, ShellMessageBox, ShellMessageBoxPurpose,
};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::input::state::MatchInputState;
use crate::app::mod_import_picker;
use crate::app::mods::Mods;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::i18n::{tr, tr_fill};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, ShellScale};
use crate::ui::shell::modal::{BoxParts, Footer, ShellBox, control};
use crate::util::mod_library::{LibraryMod, PackageKind, PreparedModule};
use crate::util::mod_package::{ModImport, PreparedModAppend, PreparedModImport};
use crate::util::time::{Duration, Instant};
use vera20k_gui::shell::list::ROW_HEIGHT;
use vera20k_gui::{NodeId, NodeKind, Prop, Value};

#[derive(Debug)]
pub enum Dialog {
    Select(Selection),
    Preparing(Preparation),
    Notice,
}

impl Dialog {
    /// How many bytes of the library's mod are here, and of how many, while
    /// it downloads and installs.
    pub fn download_progress(&self) -> Option<(u64, u64)> {
        match self {
            Self::Preparing(preparation) => preparation.download.as_ref().map(Download::progress),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Selection {
    plan: Option<ModImport>,
    // The plan owns the parts. These labels give the scrollable preview their order.
    rows: Vec<String>,
    /// The text width the list's `Items` were last cut to from `rows`;
    /// `None` once the rows change ([`sync`] writes them again).
    listed: Option<u32>,
    /// The list's selected row and top, kept while its box is rebuilt.
    selected: Option<usize>,
    top: usize,
    can_browse: bool,
    choosing_kind: bool,
    /// The selected installed mod when adding parts.
    append: Option<String>,
    /// A mix is saved: a new mod is only added, so that the mix stays.
    keeps_a_mix: bool,
    error: Option<String>,
}

const ADD_MORE: u16 = 0x7E37;
const MOVE_UP: u16 = 0x7E38;
const MOVE_DOWN: u16 = 0x7E39;
/// Make Your Own, the way to start a mod: beside the choice of parts, so the
/// Mods page needs no button for it.
pub const MAKE_OWN: u16 = 0x7E3A;

/// Every Add Mod box: More over OK, the reorder buttons over the third
/// button and Cancel, and Make Your Own over Cancel while they are absent.
const FOOTER: &[(u16, u16)] = &[
    (ADD_MORE, control::OK),
    (MOVE_UP, control::THIRD),
    (MOVE_DOWN, control::CANCEL),
    (MAKE_OWN, control::CANCEL),
];

/// The parts list shows seven rows.
const LIST_ROWS: i32 = 7;
/// The row text's inset on each side, in 800x600 pixels.
const ROW_TEXT_INSET: i32 = 4;

impl Selection {
    fn new() -> Self {
        Self {
            plan: None,
            rows: Vec::new(),
            listed: None,
            selected: None,
            top: 0,
            can_browse: mod_import_picker::available(),
            choosing_kind: false,
            append: None,
            keeps_a_mix: false,
            error: None,
        }
    }

    fn choosing_kind(&self) -> bool {
        !cfg!(target_os = "macos") && self.can_browse && (self.plan.is_none() || self.choosing_kind)
    }

    fn previewing(&self) -> bool {
        self.plan.is_some() && !self.choosing_kind()
    }

    /// Whether the box offers Make Your Own: nothing is chosen to add yet,
    /// and the parts would not go into an installed mod.
    fn offers_new(&self) -> bool {
        self.plan.is_none() && self.append.is_none()
    }

    fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let paths: Vec<_> = paths.into_iter().collect();
        if paths.is_empty() {
            return;
        }
        let selected = self.selected.and_then(|index| {
            self.plan
                .as_ref()?
                .parts()
                .nth(index)
                .map(|part| part.to_owned())
        });
        let changed = match self.plan.as_mut() {
            Some(plan) => plan.add_paths(&paths),
            None => ModImport::plan(&paths).map(|plan| {
                self.plan = Some(plan);
                true
            }),
        };
        match changed {
            Ok(true) => {
                let index = selected.and_then(|selected| {
                    self.plan
                        .as_ref()?
                        .parts()
                        .position(|part| part == selected)
                });
                self.refresh_rows(index.unwrap_or(0));
                self.choosing_kind = false;
                self.error = None;
            }
            Ok(false) => {}
            Err(error) => self.selection_error(error),
        }
    }

    fn refresh_rows(&mut self, selected: usize) {
        let Some(plan) = self.plan.as_ref() else {
            return;
        };
        self.rows = plan
            .parts()
            .filter_map(|path| path.file_name())
            .enumerate()
            .map(|(index, name)| format!("{}. {}", index + 1, name.to_string_lossy()))
            .collect();
        self.listed = None;
        self.selected = (selected < self.rows.len()).then_some(selected);
    }

    fn move_target(&self, id: u16) -> Option<(usize, usize)> {
        let from = self.selected?;
        let to = match id {
            MOVE_UP => from.checked_sub(1)?,
            MOVE_DOWN => from + 1,
            _ => return None,
        };
        (to < self.rows.len()).then_some((from, to))
    }

    fn move_selected(&mut self, id: u16) -> bool {
        let Some((from, to)) = self.move_target(id) else {
            return false;
        };
        let Some(plan) = self.plan.as_mut() else {
            return false;
        };
        if plan.move_part(from, to) {
            self.refresh_rows(to);
            true
        } else {
            false
        }
    }

    fn selection_error(&mut self, error: std::io::Error) {
        log::warn!("Mods: could not add parts: {error}");
        self.error = Some(tr_fill(
            "VERA:ModImportSelectionError",
            &[("error", &error)],
        ));
    }

    /// The box: its question and buttons, before a choice Make Your Own, and
    /// in the preview More and the reorder buttons, each greyed where it has
    /// nothing to do.
    fn shell_box(&self) -> ShellBox {
        let cancel = tr(if self.choosing_kind {
            "VERA:ModImportBack"
        } else {
            "VERA:Cancel"
        });
        let title = self.error.clone().unwrap_or_else(|| {
            if let Some(mod_name) = self.append.as_deref() {
                if self.previewing() {
                    return tr_fill("VERA:ModAppendPrompt", &[("mod", &mod_name)]);
                }
                if self.can_browse {
                    return tr_fill("VERA:ModAppendChoose", &[("mod", &mod_name)]);
                }
            }
            tr(if self.previewing() {
                "VERA:ModImportOrder"
            } else if self.can_browse {
                "VERA:ModImportPrompt"
            } else {
                "VERA:ModImportDrop"
            })
        });
        let (confirm, third, cancel) = if self.choosing_kind() {
            (
                tr("VERA:ModImportZIPs"),
                tr("VERA:ModImportFolders"),
                cancel,
            )
        } else if self.previewing() && self.append.is_some() {
            (tr("VERA:ModAppend"), String::new(), cancel)
        } else if self.previewing() && self.keeps_a_mix {
            (tr("VERA:ModImportOnly"), String::new(), cancel)
        } else if self.previewing() {
            (tr("VERA:ModImportPlay"), tr("VERA:ModImportOnly"), cancel)
        } else if self.can_browse {
            (tr("VERA:ModImportBrowse"), String::new(), cancel)
        } else {
            (tr("VERA:ModsOpenFolder"), String::new(), cancel)
        };
        let mut shell_box = import_box(
            ShellBox::message(title, confirm, cancel, third),
            self.previewing(),
        );
        if self.previewing() {
            if self.can_browse {
                shell_box = shell_box.button(ADD_MORE, tr("VERA:ModImportMore"));
            }
            for (id, label) in [
                (MOVE_UP, "VERA:ModImportMoveUp"),
                (MOVE_DOWN, "VERA:ModImportMoveDown"),
            ] {
                shell_box = shell_box
                    .button(id, tr(label))
                    .disabled(id, self.move_target(id).is_none());
            }
        }
        if self.offers_new() {
            shell_box = shell_box.button(MAKE_OWN, tr("VERA:ModMakeOwn"));
        }
        shell_box
    }
}

/// Add Mod's box arrangement for a box outside the picker (the Mods page's
/// New-or-append question), so both share one layout: three buttons on the
/// footer row, the same body area.
pub(super) fn choice_box(shell_box: ShellBox) -> ShellBox {
    import_box(shell_box, false)
}

/// Add Mod's footer, with room for the parts list when shown.
fn import_box(shell_box: ShellBox, list: bool) -> ShellBox {
    shell_box.footer(Footer {
        list,
        raised: FOOTER,
    })
}

/// Whether `id` is one of the preview's own buttons, which act inside the
/// box ([`App::activate_mod_import_button`]).
pub fn is_preview_button(id: u16) -> bool {
    matches!(id, ADD_MORE | MOVE_UP | MOVE_DOWN)
}

/// Whether `answer` to Add Mod's box is Make Your Own, which the driver
/// carries out (`shell_mods::make_new_mod`).
pub fn is_make_own(dialog: &Dialog, answer: usize) -> bool {
    match dialog {
        Dialog::Select(selection) => selection.shell_box().answer(MAKE_OWN) == Some(answer),
        Dialog::Preparing(_) | Dialog::Notice => false,
    }
}

#[derive(Debug)]
pub struct Preparation {
    /// Install & Play: the game then restarts with the mod.
    play: bool,
    /// Get Mods: the mod it brings, which the player is then asked to play.
    download: Option<Download>,
    stop: Arc<AtomicBool>,
    result: Receiver<anyhow::Result<Prepared>>,
}

/// What the import worker prepares.
enum Work {
    Add(ModImport),
    Append(ModImport, String),
    Download(LibraryMod),
}

/// A mod of the library on its way here.
#[derive(Debug, Clone)]
struct Download {
    kind: PackageKind,
    title: String,
    length: u64,
    received: Arc<AtomicU64>,
}

impl Download {
    fn new(offered: &LibraryMod) -> Self {
        Self {
            kind: offered.kind,
            title: offered.title(),
            length: offered.byte_length,
            received: Arc::default(),
        }
    }

    fn progress(&self) -> (u64, u64) {
        (self.received.load(Ordering::Relaxed), self.length)
    }

    fn text(&self) -> String {
        const MIB: f64 = 1024.0 * 1024.0;
        let (received, length) = self.progress();
        if received >= length {
            return tr_fill("VERA:ModImportWorking", &[("mod", &self.title)]);
        }
        tr_fill(
            "VERA:GetModsDownloading",
            &[
                ("mod", &self.title),
                ("received", &format!("{:.1}", received as f64 / MIB)),
                ("size", &format!("{:.1}", length as f64 / MIB)),
                ("percent", &(received * 100 / length.max(1))),
            ],
        )
    }

    /// Only ZIP downloads keep partial data for another attempt.
    fn failure(&self, error: &anyhow::Error) -> String {
        let kind = error.downcast_ref().map(std::io::Error::kind);
        if self.kind == PackageKind::Mod && kind == Some(std::io::ErrorKind::ConnectionAborted) {
            return tr_fill("VERA:GetModsStopped", &[("mod", &self.title)]);
        }
        tr_fill(
            "VERA:GetModsFailed",
            &[("mod", &self.title), ("error", error)],
        )
    }
}

#[derive(Debug)]
enum Prepared {
    /// The module, its title and its file name.
    Module(PreparedModule, String, String),
    New(PreparedModImport),
    Append {
        folder: String,
        files: PreparedModAppend,
    },
}

impl Drop for Preparation {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn preview(message_box: Option<&ShellMessageBox>) -> Option<&Selection> {
    let ShellMessageBoxPurpose::ModImport(dialog) = &message_box?.purpose else {
        return None;
    };
    match dialog.as_ref() {
        Dialog::Select(selection) if selection.previewing() => Some(selection),
        _ => None,
    }
}

fn preview_mut(message_box: Option<&mut ShellMessageBox>) -> Option<&mut Selection> {
    let ShellMessageBoxPurpose::ModImport(dialog) = &mut message_box?.purpose else {
        return None;
    };
    match dialog.as_mut() {
        Dialog::Select(selection) if selection.previewing() => Some(selection),
        _ => None,
    }
}

/// The parts list under the body, the body's width, seven rows high.
fn list_rect(layout: &BoxParts) -> RectPx {
    let list = layout.scale.derive_rect(layout.body, |body| {
        RectPx::new(
            body.x,
            body.y + body.h + 8,
            body.w - 1,
            LIST_ROWS * ROW_HEIGHT + 1,
        )
    });
    // Android: More/Up/Down stand above the footer buttons; the list stops
    // short of them so its backing cannot cover their captions.
    #[cfg(target_os = "android")]
    let list = {
        let bottom = layout
            .rect_of(ADD_MORE)
            .map(|raised| raised.y - 6)
            .unwrap_or(list.y + list.h);
        RectPx::new(
            list.x,
            list.y,
            list.w,
            (bottom - list.y - 1).max(ROW_HEIGHT),
        )
    };
    RectPx::new(list.x, list.y, list.w + 1, list.h + 1)
}

/// The open preview's box layout and dialog.
fn preview_box<'a>(
    gpu: &GpuContext,
    main_menu: &'a crate::app::frontend::frontend_owners::MainMenuOwner,
) -> Option<(&'a Selection, BoxParts, DialogResourceId)> {
    let selection = preview(main_menu.shell_message_box())?;
    let shell_box = &main_menu.shell_message_box()?.shell_box;
    let layout = crate::app::frontend::shell_layout::shell_box_parts(gpu, shell_box);
    Some((selection, layout, shell_box.dialog))
}

/// The preview box's `List` node, if built.
fn list_node(controller: &DialogController, dialog: DialogResourceId) -> Option<NodeId> {
    let gui = controller.gui();
    let children = gui.tree().children(controller.root_in(dialog)?).ok()?;
    children
        .iter()
        .copied()
        .find(|node| gui.tree().kind(*node) == Ok(NodeKind::List))
}

/// The parts list's host id: past the box's 16-bit control ids, so the
/// box's rect sync leaves its window alone and no press names it (the
/// update offer's list is `0x1_0001`).
pub const LIST_ID: i32 = 0x1_0002;

/// The open preview's parts list node, if built.
pub fn node(
    gpu: &GpuContext,
    main_menu: &crate::app::frontend::frontend_owners::MainMenuOwner,
    dialogs: &DialogController,
) -> Option<NodeId> {
    let (_, _, dialog) = preview_box(gpu, main_menu)?;
    list_node(dialogs, dialog)
}

/// Builds the preview's parts list in its box once, after the box's
/// buttons (its id counts as built), from the selection's rows, selected
/// row and top, the selected row in view; keeps it on its rect and its
/// rows' text cut to the row.
pub fn sync(
    renderer: &RendererState,
    main_menu: &mut crate::app::frontend::frontend_owners::MainMenuOwner,
    dialogs: &mut DialogController,
) -> Option<NodeId> {
    let (selection, layout, dialog) = preview_box(&renderer.gpu, main_menu)?;
    let rect = list_rect(&layout);
    let (rows, selected, top) = (selection.rows.len(), selection.selected, selection.top);
    let scale = layout.scale;
    let built = list_node(dialogs, dialog);
    let shell_box = &main_menu.shell_message_box()?.shell_box;
    let controller = &mut *dialogs;
    // The list's metrics follow the box's scale, as its paint does.
    controller.set_scale_in(dialog, scale);
    let root = controller.root_in(dialog)?;
    let gui = controller.gui_mut();
    let int = |v: usize| Value::Int(i32::try_from(v).unwrap_or(i32::MAX));
    let node = match built {
        Some(node) => node,
        None => {
            crate::ui::shell::page::ensure_built(gui, root, || shell_box.nodes());
            let node = gui.create(NodeKind::List, Some(root)).ok()?;
            let _ = gui.set(node, Prop::Id, Value::Int(LIST_ID));
            // Each row's text inset from both ends.
            let inset = RectPx::new(ROW_TEXT_INSET, 0, ROW_TEXT_INSET, 0);
            let _ = gui.set(node, Prop::TextInset, Value::Rect(inset));
            // Blank rows until [`list_rows`] writes their text below.
            let _ = gui.set(node, Prop::Items, Value::Items(vec![String::new(); rows]));
            let _ = gui.set(node, Prop::Rect, Value::Rect(rect));
            let _ = gui.set(node, Prop::Top, int(top));
            let _ = gui.set(node, Prop::Selected, selected.map_or(Value::Int(-1), int));
            if let Some(row) = selected {
                let _ = gui.ensure_row_visible(node, row);
            }
            node
        }
    };
    let _ = gui.set(node, Prop::Rect, Value::Rect(rect));
    let width = row_text_width(gui, node, scale);
    list_rows(
        &renderer.bit_font,
        main_menu,
        dialogs,
        node,
        width,
        built.is_none(),
    );
    Some(node)
}

/// Every row's text width in 800x600 pixels: the first row's, less the
/// list's text insets.
fn row_text_width(gui: &vera20k_gui::Gui, node: NodeId, scale: ShellScale) -> u32 {
    gui.list_geometry(node).map_or(0, |geometry| {
        let row = geometry.row(0);
        let inset = match gui.get(node, Prop::TextInset) {
            Ok(Some(Value::Rect(inset))) => *inset,
            _ => RectPx::default(),
        };
        let text = scale.derive_rect(row, |row| {
            RectPx::new(row.x + inset.x, row.y, row.w - inset.x - inset.w, row.h)
        });
        scale.base_rect(text).w.max(0) as u32
    })
}

/// The selection's rows into the list's `Items`, each cut to `width`: only
/// when the list is new, the rows changed or the width did, so a steady
/// frame copies no text.
fn list_rows(
    bit_font: &BitFont,
    main_menu: &mut crate::app::frontend::frontend_owners::MainMenuOwner,
    dialogs: &mut DialogController,
    node: NodeId,
    width: u32,
    new: bool,
) {
    let font = bit_font;
    let Some(message) = main_menu.shell_message_box_mut() else {
        return;
    };
    let ShellMessageBoxPurpose::ModImport(dialog) = &mut message.purpose else {
        return;
    };
    let Dialog::Select(selection) = dialog.as_mut() else {
        return;
    };
    if !new && selection.listed == Some(width) {
        return;
    }
    selection.listed = Some(width);
    let items = (selection.rows.iter())
        .map(|name| font.truncate_to_width(name, width).into_owned())
        .collect();
    let gui = dialogs.gui_mut();
    let _ = gui.set(node, Prop::Items, Value::Items(items));
}

/// The selection's own change of its rows or selected row: the list takes
/// them and shows the selected row.
fn push_selection(
    renderer: &RendererState,
    main_menu: &mut crate::app::frontend::frontend_owners::MainMenuOwner,
    dialogs: &mut DialogController,
) {
    let Some(node) = sync(renderer, main_menu, dialogs) else {
        return;
    };
    let Some(selection) = preview(main_menu.shell_message_box()) else {
        return;
    };
    let int = |v: usize| Value::Int(i32::try_from(v).unwrap_or(i32::MAX));
    let selected = selection.selected;
    let gui = dialogs.gui_mut();
    let _ = gui.set(node, Prop::Selected, selected.map_or(Value::Int(-1), int));
    if let Some(row) = selected {
        let _ = gui.ensure_row_visible(node, row);
    }
    follow_list(&renderer.gpu, main_menu, dialogs);
}

/// After an input on the open preview: the selection keeps the list's
/// selected row and top, and the reorder buttons grey where they have
/// nothing to move.
pub fn follow_list(
    gpu: &GpuContext,
    main_menu: &mut crate::app::frontend::frontend_owners::MainMenuOwner,
    dialogs: &DialogController,
) {
    let Some((_, _, dialog)) = preview_box(gpu, main_menu) else {
        return;
    };
    let view = list_node(dialogs, dialog).and_then(|node| dialogs.gui().list_view(node));
    let Some(message) = main_menu.shell_message_box_mut() else {
        return;
    };
    let ShellMessageBoxPurpose::ModImport(dialog) = &mut message.purpose else {
        return;
    };
    let Dialog::Select(selection) = dialog.as_mut() else {
        return;
    };
    if let Some(view) = view {
        selection.selected = view.selected;
        selection.top = view.top;
    }
    for id in [MOVE_UP, MOVE_DOWN] {
        let disabled = selection.move_target(id).is_none();
        if let Some(button) = message.shell_box.buttons.iter_mut().find(|b| b.id == id) {
            button.enabled = !disabled;
        }
    }
}

/// The box's own input reaches the parts list through the gui; this only
/// makes sure the list is there first. Never takes the press itself.
pub fn pointer_button(
    renderer: &RendererState,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    _pressed: bool,
) -> bool {
    sync(renderer, main_menu, dialogs);
    false
}

/// The cursor drags a captured thumb and moves on or off a held arrow.
pub fn cursor_moved(
    renderer: &RendererState,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    input: &MatchInputState,
) {
    let Some(node) = sync(renderer, main_menu, dialogs) else {
        return;
    };
    let controller = &*dialogs;
    if controller
        .top_id()
        .and_then(|top| controller.pressed_node_in(top))
        != Some(node)
    {
        return;
    }
    let (x, y) = input.cursor_px();
    let controller = &mut *dialogs;
    controller.on_pointer_move(x, y);
    controller.drain_events();
    follow_list(&renderer.gpu, main_menu, dialogs);
}

/// Three rows a wheel notch.
pub fn wheel(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    lines: f32,
) {
    let Some(node) = sync(renderer, main_menu, dialogs) else {
        return;
    };
    let controller = &mut *dialogs;
    let now = controller.now();
    let gui = controller.gui_mut();
    let _ = gui.set(node, Prop::WheelStep, Value::Int(1));
    gui.wheel_list(node, (lines * 3.0) as i32, now);
    gui.drain_events();
    follow_list(&renderer.gpu, main_menu, dialogs);
    window.request_redraw();
}

/// A held arrow's repeat; the deadline of the next one.
fn poll_scroll(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
) -> Option<Instant> {
    sync(renderer, main_menu, dialogs)?;
    let next = dialogs.poll_then(|| window.request_redraw());
    follow_list(&renderer.gpu, main_menu, dialogs);
    next
}

/// Keep Enter from cancelling Add Mod or accidentally cancelling a running import.
pub fn enter(message_box: Option<&ShellMessageBox>) -> Option<bool> {
    let ShellMessageBoxPurpose::ModImport(dialog) = &message_box?.purpose else {
        return None;
    };
    Some(match dialog.as_ref() {
        Dialog::Select(_) | Dialog::Notice => true,
        Dialog::Preparing(_) => false,
    })
}

pub fn open_add_mod(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
) {
    show_import_selection(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        Selection {
            keeps_a_mix: mods.keeps_a_mix(),
            ..Selection::new()
        },
    );
}

/// Add parts to an installed mod's folder: the Mods page's Add Mod asks
/// first when a mod is selected, since a file manager cannot extend a mod
/// inside the app's own storage on Android and a desktop mod's folder is
/// the same operation.
pub fn open_append_import(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    folder: String,
) {
    let mut selection = Selection::new();
    selection.append = Some(folder);
    show_import_selection(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        selection,
    );
}

/// Android: a ZIP or folder the system file manager copied in joins the
/// selection, and its box is rebuilt with the preview's buttons. A part
/// that arrives after Add Mod closed is deleted.
#[cfg(target_os = "android")]
fn drain_picked_part(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
) {
    let Some(path) = crate::util::mod_actions::take_picked() else {
        return;
    };
    let Some(shell) = main_menu.take_shell_message_box() else {
        crate::util::mod_actions::clear_picked();
        return;
    };
    let ShellMessageBoxPurpose::ModImport(dialog) = shell.purpose else {
        main_menu.set_shell_message_box(Some(shell));
        crate::util::mod_actions::clear_picked();
        return;
    };
    let Dialog::Select(mut selection) = *dialog else {
        // An import is running from an earlier part: it keeps its box,
        // and its end clears the copies.
        main_menu.set_shell_message_box(Some(ShellMessageBox {
            purpose: ShellMessageBoxPurpose::ModImport(dialog),
            ..shell
        }));
        return;
    };
    selection.add(vec![path]);
    // The old box's tree has no More/Up/Down button nodes: drop its dialog
    // so the box built below makes a fresh one with them.
    super::shell_main_menu::close_shell_message_box_from_controller(main_menu, dialogs);
    show_import_selection(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        selection,
    );
}

fn show_import_selection(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    selection: Selection,
) {
    let shell_box = selection.shell_box();
    show_import_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        shell_box,
        Dialog::Select(selection),
    );
    // A new box's list shows the selected row.
    sync(renderer, main_menu, dialogs);
}

/// `shell_box` for `dialog`, in place of any box already open.
fn show_import_box(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    shell_box: ShellBox,
    dialog: Dialog,
) {
    if main_menu.shell_message_box().is_some() {
        super::shell_main_menu::close_shell_message_box_from_controller(main_menu, dialogs);
    }
    let purpose = ShellMessageBoxPurpose::ModImport(Box::new(dialog));
    super::shell_main_menu::open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        shell_box,
        purpose,
    );
}

pub fn mod_import_drop(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    path: PathBuf,
) {
    follow_list(&renderer.gpu, main_menu, dialogs);
    let Some(message) = main_menu.shell_message_box_mut() else {
        return;
    };
    let ShellMessageBoxPurpose::ModImport(dialog) = &mut message.purpose else {
        return;
    };
    let Dialog::Select(selection) = dialog.as_mut() else {
        return;
    };
    selection.add([path]);
    let shell_box = selection.shell_box();
    let ids = |shell_box: &ShellBox| -> Vec<u16> {
        shell_box.buttons.iter().map(|button| button.id).collect()
    };
    // Other buttons make another box; the same ones keep it, and its list.
    if ids(&shell_box) == ids(&message.shell_box) {
        message.shell_box = shell_box;
        push_selection(renderer, main_menu, dialogs);
    } else if let Some(message) = main_menu.take_shell_message_box() {
        super::shell_main_menu::close_shell_message_box_from_controller(main_menu, dialogs);
        super::shell_main_menu::open_shell_message_box(
            window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            options_profile,
            shell_box,
            message.purpose,
        );
        sync(renderer, main_menu, dialogs);
    }
    window.request_redraw();
}

pub fn activate_mod_import_button(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    id: u16,
) {
    follow_list(&renderer.gpu, main_menu, dialogs);
    let Some(selection) = preview_mut(main_menu.shell_message_box_mut()) else {
        return;
    };
    if id != ADD_MORE {
        if selection.move_selected(id) {
            push_selection(renderer, main_menu, dialogs);
            platform.window.request_redraw();
        }
        return;
    }
    let Some(message) = main_menu.take_shell_message_box() else {
        return;
    };
    let ShellMessageBoxPurpose::ModImport(dialog) = message.purpose else {
        return;
    };
    let Dialog::Select(mut selection) = *dialog else {
        return;
    };
    super::shell_main_menu::close_shell_message_box_from_controller(main_menu, dialogs);
    if cfg!(target_os = "macos") {
        browse_mod_parts(
            platform,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            options_profile,
            selection,
            false,
        );
    } else {
        selection.choosing_kind = true;
        show_import_selection(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            options_profile,
            selection,
        );
    }
}

/// The box's answer: 0 its first button, 1 Cancel (and Enter or
/// Escape), 2 the third.
pub fn answer_mod_import(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    dialog: Dialog,
    answer: usize,
) {
    platform.window.request_redraw();
    // Android: an answer that closes Add Mod without starting an import or
    // a new pick deletes what the pickers copied in.
    #[cfg(target_os = "android")]
    {
        let goes_on = match &dialog {
            Dialog::Select(selection) if selection.previewing() => {
                matches!(answer, 0 | 2) && selection.plan.is_some()
            }
            // The arms below: browse, back to the preview, browse folders.
            Dialog::Select(selection) => match answer {
                0 => selection.can_browse,
                1 => selection.choosing_kind,
                2 => selection.choosing_kind(),
                _ => false,
            },
            Dialog::Preparing(_) | Dialog::Notice => false,
        };
        if !goes_on {
            crate::util::mod_actions::clear_picked();
        }
    }
    let Dialog::Select(mut selection) = dialog else {
        return;
    };
    if selection.previewing() {
        if let action @ (0 | 2) = answer
            && let Some(plan) = selection.plan.take()
        {
            prepare_mod_import(
                platform,
                config,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                strings,
                options_profile,
                match selection.append.take() {
                    Some(folder) => Work::Append(plan, folder),
                    None => Work::Add(plan),
                },
                action == 0,
            );
        }
        return;
    }
    match answer {
        0 if selection.can_browse => browse_mod_parts(
            platform,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            options_profile,
            selection,
            false,
        ),
        0 => super::shell_mods::open_mods_folder(
            platform,
            config,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
        ),
        2 if selection.choosing_kind() => browse_mod_parts(
            platform,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            options_profile,
            selection,
            true,
        ),
        1 if selection.choosing_kind => {
            selection.choosing_kind = false;
            show_import_selection(
                &platform.window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                options_profile,
                selection,
            );
        }
        _ => {}
    }
}

fn browse_mod_parts(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    mut selection: Selection,
    folders: bool,
) {
    crate::app::input::hardware_cursor::give_back_arrow(platform);
    platform.release_cursor_confinement();
    // Android picks through the system file manager, which answers later:
    // the part joins the selection in `drain_picked_part`.
    #[cfg(target_os = "android")]
    {
        let failed = tr("VERA:ModActionFailed");
        let opened = if folders {
            crate::util::mod_actions::pick_folder(&failed)
        } else {
            crate::util::mod_actions::pick_zip(&failed)
        };
        if !opened {
            selection.selection_error(std::io::Error::other("no file manager"));
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let window = &platform.window;
        #[cfg(not(target_os = "macos"))]
        let picked = if folders {
            mod_import_picker::pick_folders(window, &tr("VERA:ModImportFolders"))
        } else {
            mod_import_picker::pick(window, &tr("VERA:ModAdd"))
        };
        #[cfg(target_os = "macos")]
        let picked = {
            let _ = folders;
            mod_import_picker::pick(window, &tr("VERA:ModAdd"))
        };
        match picked {
            Ok(paths) => selection.add(paths),
            Err(error) => selection.selection_error(error),
        }
    }
    selection.choosing_kind = false;
    show_import_selection(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        selection,
    );
}

fn prepare_mod_import(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    work: Work,
    play: bool,
) {
    let Some(config) = config.game_config() else {
        mod_import_failed(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            anyhow::anyhow!("The game settings could not be read"),
        );
        return;
    };
    let mods = config.paths.mods_dir();
    let settings_dir = config.paths.settings_dir().to_path_buf();
    let download = match &work {
        Work::Download(offered) => Some(Download::new(offered)),
        _ => None,
    };
    let title = match (&work, &download) {
        (Work::Append(_, folder), _) => tr_fill("VERA:ModAppendPrompt", &[("mod", folder)]),
        (Work::Add(plan), _) => tr_fill("VERA:ModImportWorking", &[("mod", &plan.name())]),
        (Work::Download(_), download) => download.as_ref().map(Download::text).unwrap_or_default(),
    };
    let received = download
        .as_ref()
        .map(|download| download.received.clone())
        .unwrap_or_default();
    let stop = Arc::new(AtomicBool::new(false));
    let Some(result) = crate::app::worker::spawn("mod-import", stop.clone(), move |stop| {
        Ok(match work {
            Work::Append(plan, folder) => Prepared::Append {
                files: plan.prepare_append(&mods, &folder, stop)?,
                folder,
            },
            Work::Add(plan) => Prepared::New(plan.prepare(&mods, stop)?),
            Work::Download(offered) => {
                let open = |from| crate::app::mod_library::open_file(&offered, from);
                if offered.kind == PackageKind::Mod {
                    Prepared::New(crate::util::mod_library::prepare(
                        &offered, &mods, &received, stop, open,
                    )?)
                } else {
                    let staged = crate::util::mod_library::prepare_module(
                        &offered,
                        &settings_dir,
                        &received,
                        stop,
                        open,
                    )?;
                    vera20k_app_presentation::app::ui_modules::validate_library_guest(
                        offered.kind,
                        &staged.bytes()?,
                    )
                    .map_err(anyhow::Error::msg)?;
                    Prepared::Module(staged, offered.title(), offered.file_name.clone())
                }
            }
        })
    }) else {
        mod_import_failed(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            anyhow::anyhow!("The import worker could not start"),
        );
        return;
    };
    let shell_box = ShellBox::notice(title, tr("VERA:Cancel"));
    // A download's box keeps the room under its body for the bar.
    let shell_box = if download.is_some() {
        shell_box
    } else {
        import_box(shell_box, false)
    };
    show_import_box(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        shell_box,
        Dialog::Preparing(Preparation {
            play,
            download,
            stop,
            result,
        }),
    );
}

/// Get Mods' Download: bring `offered` here, install it, and ask whether to
/// play it.
pub fn download_mod(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    offered: LibraryMod,
) {
    prepare_mod_import(
        platform,
        config,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        Work::Download(offered),
        false,
    );
}

/// Poll a running mod import or list scroll repeat. Returns `(next_deadline, should_confirm_quit)`.
#[must_use]
pub fn poll_mod_import(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    on_mods_page: bool,
    exit: &mut crate::app::process_exit::ProcessExit,
) -> (Option<Instant>, bool) {
    #[cfg(target_os = "android")]
    drain_picked_part(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        settings,
    );
    let Some(message) = main_menu.shell_message_box() else {
        return (None, false);
    };
    let ShellMessageBoxPurpose::ModImport(dialog) = &message.purpose else {
        return (None, false);
    };
    let Dialog::Preparing(preparation) = dialog.as_ref() else {
        let next = poll_scroll(&platform.window, renderer, main_menu, dialogs);
        // Android: the system file manager's copy lands with no event of
        // its own, so the box looks for it a few times a second.
        #[cfg(target_os = "android")]
        let next = next.or_else(|| Some(Instant::now() + Duration::from_millis(250)));
        return (next, false);
    };
    let result = match preparation.result.try_recv() {
        Err(TryRecvError::Empty) => {
            if let Some(text) = preparation.download.as_ref().map(Download::text)
                && let Some(message) = main_menu.shell_message_box_mut()
            {
                message.shell_box.body = text;
                platform.window.request_redraw();
            }
            return (Some(Instant::now() + Duration::from_millis(100)), false);
        }
        Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("The import worker stopped")),
        Ok(result) => result,
    };
    let (play, download) = (preparation.play, preparation.download.clone());
    super::shell_main_menu::close_shell_message_box_from_controller(main_menu, dialogs);
    // Android: the picked copies are installed or failed; either way they
    // are done with.
    #[cfg(target_os = "android")]
    crate::util::mod_actions::clear_picked();
    let kind = download.as_ref().map_or(PackageKind::Mod, |d| d.kind);
    let mut module_file = String::new();
    let should_quit = match result.and_then(|prepared| match prepared {
        Prepared::Module(files, title, file) => {
            files.install()?;
            module_file = file;
            Ok((title, None))
        }
        Prepared::New(files) => Ok((files.install()?, None)),
        Prepared::Append { folder, files } => Ok((folder, Some(files.publish()?))),
    }) {
        Ok((folder, Some(count))) => {
            super::shell_mods::select_installed_mod(
                config.game_config(),
                on_mods_page,
                mods,
                dialogs,
                &folder,
            );
            mod_import_notice(
                &platform.window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                strings,
                settings,
                tr_fill(
                    "VERA:ModAppended",
                    &[("mod", &folder), ("count", &count.to_string())],
                ),
            );
            false
        }
        Ok((title, None)) if kind != PackageKind::Mod => {
            super::shell_get_mods::refresh_get_mods_page(config.game_config(), mods);
            if kind == PackageKind::Copilot {
                super::shell_mods::open_mods_box(
                    &platform.window,
                    renderer,
                    shell_art,
                    main_menu,
                    dialogs,
                    process_assets,
                    settings,
                    tr_fill("VERA:GetCopilotAdded", &[("name", &title)]),
                    strings.label("TXT_YES", "Yes"),
                    strings.label("TXT_NO", "No"),
                    ShellMessageBoxPurpose::UseCopilot(module_file),
                );
                return (None, false);
            }
            mod_import_notice(
                &platform.window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                strings,
                settings,
                tr_fill("VERA:GetBotAdded", &[("name", &title)]),
            );
            false
        }
        Ok((folder, None)) if download.is_some() => {
            mod_downloaded(
                platform,
                config,
                renderer,
                shell_art,
                main_menu,
                mods,
                dialogs,
                process_assets,
                strings,
                settings,
                folder,
            );
            false
        }
        Ok((folder, None)) => mod_imported(
            platform,
            config,
            renderer,
            shell_art,
            chrome,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            settings,
            on_mods_page,
            exit,
            folder,
            play,
        ),
        Err(error) => {
            log::warn!("Mods: import failed: {error:#}");
            let text = match download {
                Some(download) => download.failure(&error),
                None => tr_fill("VERA:ModImportFailed", &[("error", &error)]),
            };
            mod_import_notice(
                &platform.window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                strings,
                settings,
                text,
            );
            false
        }
    };
    (None, should_quit)
}

/// The library's mod is in `Mods`, as `folder`: ask whether to play it, or
/// while a mix is saved say where it can join the mix.
fn mod_downloaded(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    folder: String,
) {
    super::shell_get_mods::refresh_get_mods_page(config.game_config(), mods);
    let mut rows = mods.page().unwrap_or_default().iter();
    let title = rows
        .find(|row| row.folder.as_ref() == Some(&folder))
        .map_or_else(|| folder.clone(), |row| row.title().into_owned());
    mods.library_mut().set_added(folder.clone());
    if mods.keeps_a_mix() {
        mod_import_notice(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            tr_fill("VERA:ModImportedMix", &[("mod", &title)]),
        );
        return;
    }
    super::shell_mods::open_mods_box(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        tr_fill("VERA:GetModsAdded", &[("mod", &title)]),
        tr("VERA:ModRestart"),
        tr("VERA:Later"),
        ShellMessageBoxPurpose::ModRestart(vec![folder]),
    );
}

fn mod_imported(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    on_mods_page: bool,
    exit: &mut crate::app::process_exit::ProcessExit,
    folder: String,
    play: bool,
) -> bool {
    // Android: the folder gets the id a pinned shortcut finds it by.
    #[cfg(target_os = "android")]
    if let Some(config) = config.game_config() {
        let _ = crate::app::mods::ensure_mod_id(&config.paths.mods_dir().join(&folder));
    }
    super::shell_mods::select_installed_mod(
        config.game_config(),
        on_mods_page,
        mods,
        dialogs,
        &folder,
    );
    let selected = super::shell_mods::mods_selected(dialogs);
    let row = mods
        .page()
        .and_then(|rows| selected.and_then(|row| rows.get(row)));
    if play && !mods.keeps_a_mix() && row.is_some_and(|row| mods.can_switch_to(row)) {
        return super::shell_mods::answer_mod_restart(
            platform,
            config,
            renderer,
            shell_art,
            chrome,
            main_menu,
            mods,
            dialogs,
            process_assets,
            strings,
            settings,
            exit,
            vec![folder],
            true,
        );
    }
    let row = mods
        .page()
        .and_then(|rows| selected.and_then(|row| rows.get(row)));
    let name = row.map_or_else(|| folder.clone(), |row| row.title().into_owned());
    let can_join = mods.keeps_a_mix()
        && !mods.kept().contains(&folder)
        && row.is_some_and(|row| row.needs.is_none());
    let added = if can_join {
        tr_fill("VERA:ModImportedMix", &[("mod", &name)])
    } else {
        tr_fill("VERA:ModImported", &[("mod", &name)])
    };
    let title = if let Some(needs) = row.and_then(|row| row.needs.as_ref()) {
        format!(
            "{added}\n\n{}",
            tr_fill("VERA:ModNeeds", &[("needs", needs)])
        )
    } else {
        added
    };
    mod_import_notice(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        settings,
        title,
    );
    false
}

fn mod_import_failed(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    error: anyhow::Error,
) {
    log::warn!("Mods: import failed: {error:#}");
    mod_import_notice(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        tr_fill("VERA:ModImportFailed", &[("error", &error)]),
    );
}

fn mod_import_notice(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    title: String,
) {
    let ok = strings.label("TXT_OK", "OK");
    show_import_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        import_box(ShellBox::notice(title, ok), false),
        Dialog::Notice,
    );
}

#[cfg(all(test, tests_app_frontend_pages))]
mod tests {
    use super::*;

    /// Make Your Own stands clear of the other buttons in Add Mod's box until
    /// something is chosen, and only its own button answers it. A box whose
    /// parts go into an installed mod never has it.
    #[test]
    fn make_your_own_is_offered_until_something_is_chosen() {
        for can_browse in [true, false] {
            let start = Selection {
                can_browse,
                ..Selection::new()
            };
            let shell_box = start.shell_box();
            let own = shell_box.answer(MAKE_OWN).unwrap();
            let scale = crate::ui::shell::geom::shell_scale_for_window(800, 600);
            let parts = shell_box.parts(800, 600, scale);
            let place = parts.rect_of(MAKE_OWN).unwrap();
            for button in shell_box.buttons.iter().filter(|b| b.id != MAKE_OWN) {
                let shared = place.intersect(parts.rect_of(button.id).unwrap());
                assert!(shared.w <= 0 || shared.h <= 0, "{button:?}");
            }
            let dialog = Dialog::Select(start);
            let makes = |answer: &usize| is_make_own(&dialog, *answer);
            let answers: Vec<_> = (0..shell_box.buttons.len()).filter(makes).collect();
            assert_eq!(answers, [own]);
        }

        let append = Selection {
            append: Some("Snow Rhino".into()),
            ..Selection::new()
        };
        assert_eq!(append.shell_box().answer(MAKE_OWN), None);

        let root = std::env::temp_dir().join(format!("vera-add-mod-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Part")).unwrap();
        std::fs::write(root.join("Part/rulesmd.ini"), b"[General]\n").unwrap();
        let mut chosen = Selection::new();
        chosen.add([root.join("Part")]);
        assert!(chosen.previewing(), "{:?}", chosen.error);
        assert_eq!(chosen.shell_box().answer(MAKE_OWN), None);
        // Install & Play would end a saved mix, so then there is only Install.
        let installs = |box_: ShellBox| {
            let labels = box_.buttons.iter().map(|button| button.label.clone());
            labels
                .filter(|label| {
                    [tr("VERA:ModImportPlay"), tr("VERA:ModImportOnly")].contains(label)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(installs(chosen.shell_box()).len(), 2);
        chosen.keeps_a_mix = true;
        assert_eq!(installs(chosen.shell_box()), [tr("VERA:ModImportOnly")]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
