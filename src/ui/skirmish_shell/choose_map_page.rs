//! Choose Map `0x6B`'s controls as `vera20k-gui` widgets: the game-type list
//! `0x6EB` and the map list `0x553` (the shell list subclass `0x00618D40`,
//! each a list window on its paint surface), the right column's buttons and
//! the statics whose hover writes the status line. The widgets own the
//! scrollbar capture and repeat, the double-click pairing and the button
//! capture; [`ChooseMapModalState`] keeps what the lists show and each sync
//! shows it.

use vera20k_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::ui::shell::geom::{ShellAlign, ShellScale};

use super::layout::{COMBO_ARROW_RESERVE_W, ChooseMapModalButton, ChooseMapModalLayout, RectPx};
use super::map_browser::{CAPACITIES, SIZES};
use super::page::Pointer;
use super::state::{
    ChooseMapHoverTarget, ChooseMapModalState, status_help_key_for_choose_map_hover,
};
use crate::map::skirmish_scenarios::SkirmishScenarioRecord;
use crate::skirmish_modes::SkirmishGameMode;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::page::{self, PageCue, PageEvent};
use vera20k_gui::shell::list::ListScrollPart;

/// The chooser's dialog in the shell controller.
pub const DIALOG: DialogResourceId = DialogResourceId(0x006B);

const SIZE_FILTER: u16 = 0x7122;
const PLAYER_FILTER: u16 = 0x7123;
pub const MODE_LIST: u16 = 0x6EB;
pub const MAP_LIST: u16 = 0x553;
const PREVIEW: u16 = 0x468;
const STATUS_HELP: u16 = 0x695;
/// The `SS_CENTER` headings: Select Engagement, Browse, Game Map.
const HEADINGS: [(u16, &str, &str); 3] = [
    (0x7130, "GUI:SelectEngagement", "Select Engagement"),
    (0x7131, "VERA:MapBrowse", "Browse"),
    (0x7132, "GUI:GameMap", "Game Map"),
];
/// VERA: the search line below the lists. Clicking it focuses the edit and
/// places the caret, clicking outside blurs it, and typing anywhere on the
/// chooser focuses and fills it. Holds [`ChooseMapModalState::search`].
pub const MAP_SEARCH: u16 = 0x7121;
/// The search line's text inset, in 800x600 pixels: clears the 2 px bevel
/// with comfortable left/right breathing room.
pub const MAP_SEARCH_INSET: RectPx = RectPx::new(6, 2, 6, 2);
/// Horizontal padding inside both list rows so long titles stay clear of the
/// left frame and the right scrollbar.
const LIST_TEXT_INSET: RectPx = RectPx::new(5, 0, 5, 0);
/// Padding inside the size and player filter combos, clear of the 2 px bevel
/// and the right dropdown arrow.
const FILTER_TEXT_INSET: RectPx = RectPx::new(5, 0, COMBO_ARROW_RESERVE_W, 0);
/// VERA: the selected map's author under the preview.
const AUTHOR: u16 = super::CHOOSE_MAP_AUTHOR;
const BUTTONS: [(u16, ChooseMapModalButton); 4] = [
    (0x6C5, ChooseMapModalButton::UseMap0x6c5),
    (0x5C0, ChooseMapModalButton::Cancel0x5c0),
    (0x583, ChooseMapModalButton::CreateRandomMap0x583),
    // VERA's own button takes an id gamemd's dialog has none of.
    (0x7120, ChooseMapModalButton::Favorite),
];

fn button_of(id: u16) -> Option<ChooseMapModalButton> {
    BUTTONS
        .iter()
        .find(|(b, _)| *b == id)
        .map(|(_, button)| *button)
}

/// A list's paint surface: one pixel wider and taller than its window, like
/// every family list. The window is what the pointer hits.
fn surface(window: RectPx) -> RectPx {
    RectPx::new(window.x, window.y, window.w + 1, window.h + 1)
}

fn spec() -> NodeSpec {
    // Centre each row vertically in its band and keep long titles on one
    // line with clean left/right padding so they never collide with the
    // scrollbar or lose trailing words to an invisible second line.
    let list_align = (ShellAlign::V_CENTER | ShellAlign::SINGLE_LINE).0.into();
    let list = |id: u16| {
        NodeSpec::new(NodeKind::List)
            .id(id.into())
            .with(Prop::Align, Value::Int(list_align))
            .with(Prop::TextInset, Value::Rect(LIST_TEXT_INSET))
    };
    let help = |target| status_help_key_for_choose_map_hover(target).unwrap_or_default();
    let align = |align: ShellAlign| Value::Int(align.0.into());
    let centred = align(ShellAlign::H_CENTER | ShellAlign::V_CENTER);
    let text = |id: u16, align| {
        NodeSpec::new(NodeKind::Text)
            .id(id.into())
            .with(Prop::Align, align)
    };
    let search = NodeSpec::new(NodeKind::Edit)
        .id(MAP_SEARCH.into())
        .with(Prop::TextInset, Value::Rect(MAP_SEARCH_INSET))
        .with(Prop::BlurOnPress, Value::Bool(true));
    NodeSpec::new(NodeKind::Dialog)
        .child(search)
        .child(list(MODE_LIST))
        .child(list(MAP_LIST))
        .children([SIZE_FILTER, PLAYER_FILTER].map(|id| {
            NodeSpec::new(NodeKind::Combo)
                .id(id.into())
                .with(Prop::OpenAnywhere, Value::Bool(true))
                .with(Prop::TextInset, Value::Rect(FILTER_TEXT_INSET))
        }))
        // The column's captions sit centred in the buttons.
        .children(BUTTONS.map(|(id, _)| {
            NodeSpec::new(NodeKind::Button)
                .id(id.into())
                .with(Prop::Align, centred.clone())
        }))
        .child(
            NodeSpec::new(NodeKind::Text)
                .id(PREVIEW.into())
                .tooltip(help(ChooseMapHoverTarget::Preview0x468)),
        )
        // The status line writes its own (empty) help.
        .child(
            NodeSpec::new(NodeKind::Text)
                .id(STATUS_HELP.into())
                .tooltip(""),
        )
        .children(HEADINGS.map(|(id, ..)| text(id, centred.clone())))
        // Keep dimensions on the first visible line even if a long author
        // wraps beyond the two lines available under the preview.
        .child(text(AUTHOR, align(ShellAlign::H_CENTER)))
}

/// Puts the chooser's dialog on top of the controller (dropping whatever a
/// dialog it hid left above it), builds it once and shows `modal`; its root.
pub fn sync_page(
    controller: &mut DialogController,
    modal: &ChooseMapModalState,
    layout: &ChooseMapModalLayout,
) -> Option<NodeId> {
    while controller.root_in(DIALOG).is_some() && controller.top_id() != Some(DIALOG) {
        controller.pop();
    }
    if controller.top_id() != Some(DIALOG) {
        controller.push(DIALOG);
    }
    controller.set_scale(layout.scale);
    let root = controller.root_in(DIALOG)?;
    let gui = controller.gui_mut();
    page::ensure_built(gui, root, spec);
    page::sync_rects(gui, root, |id| match id {
        SIZE_FILTER | PLAYER_FILTER | 0x7120 if modal.campaigns_selected() => None,
        SIZE_FILTER => Some(layout.map_filters[0]),
        PLAYER_FILTER => Some(layout.map_filters[1]),
        MODE_LIST => Some(surface(layout.mode_list)),
        MAP_LIST => Some(surface(layout.map_list)),
        MAP_SEARCH => Some(layout.map_search),
        _ => layout.rects.get(id),
    });
    // Sync external search changes (e.g., mode switch clearing the query).
    let search = Value::Text(modal.search.clone());
    let end = Value::Int(modal.search.chars().count() as i32);
    if page::get(gui, root, MAP_SEARCH, Prop::Text) != Some(&search) {
        page::set(gui, root, MAP_SEARCH, Prop::Text, search);
        page::set(gui, root, MAP_SEARCH, Prop::Caret, end.clone());
        page::set(gui, root, MAP_SEARCH, Prop::Top, Value::Int(0));
        page::set(gui, root, MAP_SEARCH, Prop::AllSelected, Value::Bool(false));
    }
    page::set(
        gui,
        root,
        MODE_LIST,
        Prop::RowHeight,
        Value::Int(modal.mode_geometry(layout).metrics.row_h),
    );
    let maps = modal.map_geometry(layout);
    page::set(
        gui,
        root,
        MAP_LIST,
        Prop::RowHeight,
        Value::Int(maps.metrics.row_h),
    );
    page::set(
        gui,
        root,
        MAP_LIST,
        Prop::VisibleRows,
        Value::Int(maps.visible_rows as i32),
    );
    let selected = |row: Option<usize>| Value::Int(row.map_or(-1, |row| row as i32));
    for (id, window, rows, top, chosen) in [
        (
            MODE_LIST,
            layout.mode_list,
            modal.mode_rows().len(),
            modal.mode_top_index,
            modal.selected_mode_row(),
        ),
        (
            MAP_LIST,
            layout.map_list,
            modal.map_row_count(),
            modal.map_top_index,
            modal.highlighted_filtered_index,
        ),
    ] {
        page::set(gui, root, id, Prop::HitRect, Value::Rect(window));
        page::set(gui, root, id, Prop::RowCount, Value::Int(rows as i32));
        page::set(gui, root, id, Prop::Top, Value::Int(top as i32));
        page::set(gui, root, id, Prop::Selected, selected(chosen));
    }
    for (id, button) in BUTTONS {
        page::set(
            gui,
            root,
            id,
            Prop::Enabled,
            Value::Bool(modal.button_enabled(button)),
        );
    }
    for (id, index, items) in [
        (
            SIZE_FILTER,
            modal.filters.size,
            SIZES
                .iter()
                .map(|key| crate::i18n::tr(key))
                .collect::<Vec<_>>(),
        ),
        (
            PLAYER_FILTER,
            modal.filters.players,
            CAPACITIES
                .iter()
                .map(|&n| match n {
                    0 => crate::i18n::tr("VERA:BrowsePlayers"),
                    9..=60 => format!("{n}+"),
                    _ => n.to_string(),
                })
                .collect(),
        ),
    ] {
        page::set(
            gui,
            root,
            id,
            Prop::Enabled,
            Value::Bool(modal.row_labels.is_none()),
        );
        page::set(
            gui,
            root,
            id,
            Prop::PopupFlipBelow,
            Value::Int(layout.status_help.y),
        );
        page::set(gui, root, id, Prop::Text, Value::Text(items[index].clone()));
        page::set(gui, root, id, Prop::Items, Value::Items(items));
        page::set(gui, root, id, Prop::Selected, Value::Int(index as i32));
    }
    // Keep blurred state canonical: caret at the end and no stale selection, so
    // unfocused IME preedit and direct typing/Delete always operate at the end.
    if controller.focused_control(DIALOG) != Some(MAP_SEARCH) {
        let gui = controller.gui_mut();
        page::set(gui, root, MAP_SEARCH, Prop::Caret, end);
        page::set(gui, root, MAP_SEARCH, Prop::AllSelected, Value::Bool(false));
    }
    Some(root)
}

/// Whether the chooser's search box currently holds keyboard focus.
pub fn search_focused(controller: &DialogController) -> bool {
    controller.top_id() == Some(DIALOG) && controller.focused_control(DIALOG) == Some(MAP_SEARCH)
}

/// Keeps the search box's caret scrolled inside its visible field.
pub fn keep_search_caret_in_view(
    controller: &mut DialogController,
    measure: impl Fn(&str) -> u32,
) {
    if let Some(node) = controller.control(DIALOG, MAP_SEARCH) {
        let _ = controller.gui_mut().keep_caret_in_view(node, &measure);
    }
}

/// Focuses `node` and restarts its caret blink phase so the caret appears
/// immediately on clicks and keystrokes.
fn focus_search_fresh(controller: &mut DialogController, node: NodeId) {
    if controller.gui().focus() == Some(node) {
        controller.focus_edit(None);
    }
    controller.focus_edit(Some(node));
}

/// Places the search caret at the character boundary closest to window
/// coordinate `x`, clears any whole-text selection, and scrolls the caret into
/// view.
fn place_search_caret(
    controller: &mut DialogController,
    layout: &ChooseMapModalLayout,
    x: i32,
    measure: &dyn Fn(&str) -> u32,
) {
    let factor = layout.scale.factor();
    if factor <= 0.0 {
        return;
    }
    let Some(node) = controller.control(DIALOG, MAP_SEARCH) else {
        return;
    };
    let Some(mut edit) = controller.gui().edit_state(node) else {
        return;
    };
    let offset =
        ((x - layout.map_search.x) as f32 / factor).round() as i32 - MAP_SEARCH_INSET.x;
    let target_x = offset.max(0) as u32;
    let first = edit.first_visible_unit.min(edit.units.len());
    let visible = edit.painted_range(first, edit.units.len());
    let mut best_units = first;
    let mut prev_w = 0u32;
    let mut prefix = String::new();
    let mut units_so_far = first;
    for ch in visible.chars() {
        prefix.push(ch);
        let w = measure(&prefix);
        if target_x < prev_w + w.saturating_sub(prev_w) / 2 {
            break;
        }
        units_so_far += ch.len_utf16();
        best_units = units_so_far;
        prev_w = w;
    }
    edit.caret = best_units.min(edit.units.len());
    let _ = controller.gui_mut().set_edit_state(node, &edit);
    let _ = controller
        .gui_mut()
        .set(node, Prop::AllSelected, Value::Bool(false));
    let _ = controller.gui_mut().keep_caret_in_view(node, measure);
}

/// Focuses the search line and selects all of its current text, if any.
pub fn select_all_search(
    controller: &mut DialogController,
    modal: &ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    measure: &dyn Fn(&str) -> u32,
) {
    let Some(root) = sync_page(controller, modal, layout) else {
        return;
    };
    if controller.gui().popup().is_some() {
        controller.gui_mut().close_popup();
    }
    let Some(search) = controller.gui().find_id(root, MAP_SEARCH.into()) else {
        return;
    };
    focus_search_fresh(controller, search);
    let len = modal.search.chars().count();
    let gui = controller.gui_mut();
    let _ = gui.set(search, Prop::Caret, Value::Int(len as i32));
    let _ = gui.set(search, Prop::AllSelected, Value::Bool(len > 0));
    let _ = gui.keep_caret_in_view(search, measure);
}

/// VERA: typed text or edit keys for the search line; every list then shows
/// only maps whose name holds the search ([`ChooseMapModalState::set_search`],
/// which keeps its first [`super::SEARCH_MAX_CHARS`] characters).
pub fn search_input(
    controller: &mut DialogController,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    (modes, records): (&[SkirmishGameMode], &[SkirmishScenarioRecord]),
    event: vera20k_gui::InputEvent,
    measure: &dyn Fn(&str) -> u32,
) {
    let Some(root) = sync_page(controller, modal, layout) else {
        return;
    };
    if controller.gui().popup().is_some() {
        controller.gui_mut().close_popup();
    }
    let Some(search) = controller.gui().find_id(root, MAP_SEARCH.into()) else {
        return;
    };
    let was_focused = controller.gui().focus() == Some(search);
    // Leaving the box drops any earlier selection and returns the caret to the
    // end so direct typing or edit keys never act on a stale hidden position.
    if !was_focused {
        let end = Value::Int(modal.search.chars().count() as i32);
        let gui = controller.gui_mut();
        let _ = gui.set(search, Prop::AllSelected, Value::Bool(false));
        let _ = gui.set(search, Prop::Caret, end);
    }
    focus_search_fresh(controller, search);
    // Clip inserted text to the remaining character budget before editing so
    // mid-string typing or pasting never pushes tail characters past the cap.
    let event = match event {
        vera20k_gui::InputEvent::Text(text) => {
            let all_selected = controller.flag(DIALOG, MAP_SEARCH, Prop::AllSelected, false);
            let existing_chars = if all_selected {
                0
            } else {
                modal.search.chars().count()
            };
            let budget = super::SEARCH_MAX_CHARS.saturating_sub(existing_chars);
            let clipped: String = text
                .chars()
                .filter(|ch| !ch.is_control())
                .take(budget)
                .collect();
            if clipped.is_empty() {
                let _ = controller.gui_mut().keep_caret_in_view(search, measure);
                return;
            }
            vera20k_gui::InputEvent::Text(clipped)
        }
        other => other,
    };
    controller.on_input(event);
    controller.drain_events();
    let text = controller.text(DIALOG, MAP_SEARCH);
    modal.set_search(text.clone(), modes, records, layout);
    if modal.search != text {
        let max_chars = modal.search.chars().count() as i32;
        let caret = match controller.prop(DIALOG, MAP_SEARCH, Prop::Caret) {
            Some(Value::Int(pos)) => (*pos).clamp(0, max_chars),
            _ => max_chars,
        };
        controller.set_prop(
            DIALOG,
            MAP_SEARCH,
            Prop::Text,
            Value::Text(modal.search.clone()),
        );
        controller.set_prop(DIALOG, MAP_SEARCH, Prop::Caret, Value::Int(caret));
    }
    let _ = controller.gui_mut().keep_caret_in_view(search, measure);
}

/// Puts the chooser's words on its widgets, each string key and fallback
/// through `label`: the headings, the buttons' captions and the selected
/// map's author. While a slide runs (`sliding`) the column art covers the
/// buttons and the preview's credit.
pub fn show_texts(
    controller: &mut DialogController,
    modal: &ChooseMapModalState,
    records: &[SkirmishScenarioRecord],
    sliding: bool,
    label: &dyn Fn(&str, &str) -> String,
) {
    let Some(root) = controller.root_in(DIALOG) else {
        return;
    };
    // VERA: Favorite stars the highlighted map, or takes its star away.
    let favorite = match modal.favorite_button(records) {
        Some(true) => "VERA:RemoveFavorite",
        _ => "VERA:AddFavorite",
    };
    // VERA: a map's `[Basic]` `Author`, when it names one.
    let author = modal
        .selected_record_index()
        .and_then(|index| records.get(index)?.author.as_deref())
        .map(str::trim)
        .filter(|author| !author.is_empty())
        .map(|author| crate::i18n::tr_fill("VERA:MapAuthor", &[("author", &author)]));
    let dimensions = modal
        .selected_record_index()
        .and_then(|index| modal.dimensions(records.get(index)?))
        .or_else(|| modal.selected_saved_seed()?.dimensions);
    let credit = match (dimensions, author) {
        (Some([w, h]), Some(author)) => format!("{w}x{h} - {author}"),
        (Some([w, h]), None) => format!("{w}x{h}"),
        (None, author) => author.unwrap_or_default(),
    };
    let missions = modal.campaigns_selected();
    let (accept, second) = if missions {
        (
            label("VERA:UseMission", "Use Mission"),
            label("VERA:BackToMaps", "Back to Maps"),
        )
    } else {
        (
            label("GUI:UseMap", "Use Map"),
            label("GUI:CreateRandomMap", "Create Random Map"),
        )
    };
    let column = [
        (0x6C5, accept),
        (0x5C0, label("GUI:Cancel", "Cancel")),
        (0x583, second),
        (0x7120, label(favorite, "")),
        (AUTHOR, credit),
    ];
    let headings = HEADINGS.map(|(id, key, fallback)| {
        let caption = if id == 0x7132 && modal.shows_map_pictures() {
            // The two columns have separate, aligned headings.
            String::new()
        } else if missions && id == 0x7132 {
            label("VERA:OnlineMapMissions", "Missions")
        } else {
            label(key, fallback)
        };
        (id, caption)
    });
    let gui = controller.gui_mut();
    for (id, text) in headings
        .into_iter()
        .chain(column.map(|(id, text)| (id, if sliding { String::new() } else { text })))
    {
        page::set(gui, root, id, Prop::Text, Value::Text(text));
    }
}

/// VERA: the headings and the author's name with their words
/// ([`show_texts`]) and rects, and whether each is centred down its rect:
/// what the wide page shades the picture behind.
pub fn shown_texts<'a>(
    controller: &'a DialogController,
    layout: &ChooseMapModalLayout,
) -> Vec<(&'a str, RectPx, bool)> {
    let Some(root) = controller.root_in(DIALOG) else {
        return Vec::new();
    };
    let gui = controller.gui();
    HEADINGS
        .map(|(id, ..)| (id, true))
        .into_iter()
        .chain([(AUTHOR, false)])
        .filter_map(|(id, centred)| match page::get(gui, root, id, Prop::Text) {
            Some(Value::Text(text)) if !text.is_empty() => {
                Some((text.as_str(), layout.rect(id), centred))
            }
            _ => None,
        })
        .collect()
}

/// VERA: the ground behind a text `w` by `h` pixels, centred across `rect`
/// and down it when `centred`, else at its top: a little larger than the
/// text, which `rect` cuts to its own size.
pub fn text_shade(rect: RectPx, (w, h): (i32, i32), centred: bool, scale: ShellScale) -> RectPx {
    let pad = |authored: f32| (authored * scale.factor()).round() as i32;
    let (pad_x, pad_y) = (pad(8.0), pad(3.0));
    let (w, h) = (w.min(rect.w), h.min(rect.h));
    let x = rect.x + (rect.w - w) / 2;
    let y = rect.y + if centred { (rect.h - h) / 2 } else { 0 };
    RectPx::new(x - pad_x, y - pad_y, w + 2 * pad_x, h + 2 * pad_y)
}

/// Drops the chooser's dialog and any left above it.
pub fn close(controller: &mut DialogController) {
    while controller.root_in(DIALOG).is_some() {
        controller.pop();
    }
}

/// What one pointer input on the chooser asks of the app.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChooserInput {
    /// The cues to play: a press on an enabled button's GUIMainButtonSound
    /// (`0x00612B70`), a row press's GenericClick (`0x0061AA5A`).
    pub cues: Vec<PageCue>,
    /// A game-type row rebuilt the map list.
    pub rebuilt: bool,
    /// The second press of a double-click on a row, which `0x6B` ignores.
    pub double_click: bool,
    /// A button released over its own press.
    pub activated: Option<ChooseMapModalButton>,
}

/// Takes the widgets' events into `modal`: a row press selects, a scroll
/// keeps the list's first row.
fn take_events(
    controller: &DialogController,
    events: Vec<PageEvent>,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    (modes, records): (&[SkirmishGameMode], &[SkirmishScenarioRecord]),
    last_mode_row: &mut Option<usize>,
) -> ChooserInput {
    let mut out = ChooserInput::default();
    let Some(root) = controller.root_in(DIALOG) else {
        return out;
    };
    let gui = controller.gui();
    let top = |id| page::int(gui, root, id, Prop::Top).unwrap_or(0).max(0) as usize;
    for event in events {
        match event {
            PageEvent::Cue(cue) => out.cues.push(cue),
            PageEvent::Picked(id @ (SIZE_FILTER | PLAYER_FILTER), row) => {
                let mut filters = modal.filters;
                match id {
                    SIZE_FILTER if (row as usize) < SIZES.len() => filters.size = row as usize,
                    PLAYER_FILTER if (row as usize) < CAPACITIES.len() => {
                        filters.players = row as usize
                    }
                    _ => continue,
                }
                modal.set_filters(filters, modes, records, layout);
            }
            PageEvent::Selected(MODE_LIST, row) => {
                out.rebuilt |=
                    modal.click_mode_row(row as usize, layout, modes, records, last_mode_row);
            }
            PageEvent::Selected(MAP_LIST, row) if modal.selectable_row(row as usize) => {
                // A spare pixel below the last painted row is not the next map.
                let visible = (row as usize).checked_sub(modal.map_top_index);
                if visible.is_some_and(|i| i < modal.map_geometry(layout).visible_rows) {
                    modal.highlighted_filtered_index = Some(row as usize);
                }
            }
            PageEvent::Scrolled(MODE_LIST) => modal.mode_top_index = top(MODE_LIST),
            PageEvent::Scrolled(MAP_LIST) => modal.map_top_index = top(MAP_LIST),
            PageEvent::Activated(id) => out.activated = button_of(id),
            PageEvent::DoubleClicked(..) => out.double_click = true,
            _ => {}
        }
    }
    out
}

/// The pointer at `x`, `y` on the chooser. A second press of a double-click
/// on a row only reports it, which `0x6B` ignores (`0x0061A904..0x0061A945`).
pub fn pointer(
    controller: &mut DialogController,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    lists: (&[SkirmishGameMode], &[SkirmishScenarioRecord]),
    last_mode_row: &mut Option<usize>,
    at: Pointer,
    x: i32,
    y: i32,
    measure: &dyn Fn(&str) -> u32,
) -> ChooserInput {
    if sync_page(controller, modal, layout).is_none() {
        return ChooserInput::default();
    }
    let popup_open = controller.gui().popup().is_some();
    let events = super::page::route(controller, at, x, y);
    if matches!(at, Pointer::Down) && !popup_open {
        if layout.map_search.contains(x, y) {
            if let Some(search) = controller.control(DIALOG, MAP_SEARCH) {
                focus_search_fresh(controller, search);
            }
            place_search_caret(controller, layout, x, measure);
        } else if let Some(search) = controller.control(DIALOG, MAP_SEARCH)
            && controller.focused_control(DIALOG) != Some(MAP_SEARCH)
        {
            let end = Value::Int(modal.search.chars().count() as i32);
            let gui = controller.gui_mut();
            let _ = gui.set(search, Prop::Caret, end);
            let _ = gui.set(search, Prop::AllSelected, Value::Bool(false));
            let _ = gui.keep_caret_in_view(search, measure);
        }
    }
    take_events(controller, events, modal, layout, lists, last_mode_row)
}

/// Move the highlight through the filtered maps without accepting a map or
/// moving focus from the search box. A list with no selection starts at the
/// first visible row so the first Down press never skips a result.
pub fn move_highlight(
    controller: &DialogController,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    step: isize,
) -> bool {
    if controller.top_id() != Some(DIALOG)
        || controller.gui().popup().is_some()
        || controller.gui().pressed().is_some()
        || modal.is_hidden()
        || modal.message_box.is_some()
        || modal.use_selection.is_some()
    {
        return false;
    }
    let Some(last) = modal.map_row_count().checked_sub(1) else {
        return false;
    };
    let mut row = modal
        .highlighted_filtered_index
        .map_or(modal.map_top_index, |row| row.saturating_add_signed(step))
        .min(last);
    // A series heading separates groups but cannot become a selection.
    if !modal.selectable_row(row) {
        let next = row.saturating_add_signed(if step < 0 { -1 } else { 1 });
        if next > last || !modal.selectable_row(next) {
            return false;
        }
        row = next;
    }
    modal.highlighted_filtered_index = Some(row);
    modal.keep_highlight_in_view(layout);
    true
}

/// The wheel over the chooser: three rows a notch on the list under the
/// pointer, the map list when it is over neither (gamemd's list has no wheel
/// case, `0x00618D40`; the chooser's lists take it as the other VERA lists
/// do). Whether a list moved.
pub fn wheel(
    controller: &mut DialogController,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    lines: f32,
    (x, y): (i32, i32),
) -> bool {
    if modal.is_hidden() || modal.message_box.is_some() || !lines.is_finite() {
        return false;
    }
    if sync_page(controller, modal, layout).is_none() {
        return false;
    }
    let gui = controller.gui();
    if gui.popup().is_some() || super::page::pointer_held(gui) {
        return false;
    }
    let (id, remainder) = if layout.mode_list.contains(x, y) {
        (MODE_LIST, &mut modal.mode_wheel)
    } else {
        (MAP_LIST, &mut modal.map_wheel)
    };
    let Some(node) = controller.control(DIALOG, id) else {
        return false;
    };
    // Trackpads can send less than one notch per event.
    let total = *remainder + lines;
    *remainder = total.fract();
    let notches = total as i32;
    if notches == 0 {
        return false;
    }
    let tops = (modal.mode_top_index, modal.map_top_index);
    let now = controller.now();
    controller.gui_mut().wheel_list(node, notches, now);
    let raw = controller.gui_mut().drain_events();
    let events = page::page_events(controller.gui(), raw);
    take_events(controller, events, modal, layout, (&[], &[]), &mut None);
    tops != (modal.mode_top_index, modal.map_top_index)
}

/// A held scrollbar arrow's repeat; whether a list moved, and the next poll.
pub fn poll(
    controller: &mut DialogController,
    modal: &mut ChooseMapModalState,
    layout: &ChooseMapModalLayout,
) -> (bool, Option<crate::util::time::Instant>) {
    if controller.top_id() != Some(DIALOG) {
        return (false, None);
    }
    let next = controller.poll();
    let tops = (modal.mode_top_index, modal.map_top_index);
    let raw = controller.drain_events();
    let events = page::page_events(controller.gui(), raw);
    take_events(controller, events, modal, layout, (&[], &[]), &mut None);
    (tops != (modal.mode_top_index, modal.map_top_index), next)
}

/// The control under the pointer at `x`, `y`: a game-type row names its
/// mode, whose description the status line shows.
pub fn hover_target(
    gui: &Gui,
    modal: &ChooseMapModalState,
    x: i32,
    y: i32,
) -> Option<ChooseMapHoverTarget> {
    let node = gui.hovered()?;
    let id = u16::try_from(gui.id_of(node)?).ok()?;
    Some(match id {
        STATUS_HELP => ChooseMapHoverTarget::StatusHelp0x695,
        PREVIEW => ChooseMapHoverTarget::Preview0x468,
        MAP_LIST => ChooseMapHoverTarget::MapList0x553,
        MODE_LIST => {
            // The game-type row the list has under the pointer.
            match gui
                .list_row_at(node, x, y)
                .and_then(|row| modal.mode_rows().get(row))
            {
                Some(mode) => ChooseMapHoverTarget::ModeListRow0x6eb { mode: *mode },
                None => ChooseMapHoverTarget::ModeList0x6eb,
            }
        }
        _ => ChooseMapHoverTarget::Button(button_of(id)?),
    })
}

/// What the chooser paints of its widgets: each list's arrow drawn pushed
/// and the button that shows pushed.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChooserLook {
    pub mode_arrow: Option<ListScrollPart>,
    pub map_arrow: Option<ListScrollPart>,
    pub pressed: Option<ChooseMapModalButton>,
}

pub fn look(controller: &DialogController) -> ChooserLook {
    let Some(root) = controller.root_in(DIALOG) else {
        return ChooserLook::default();
    };
    let gui = controller.gui();
    let arrow = |id: u16| gui.list_view(gui.find_id(root, id.into())?)?.pressed;
    ChooserLook {
        mode_arrow: arrow(MODE_LIST),
        map_arrow: arrow(MAP_LIST),
        // A captured button keeps its pushed look off the pointer too.
        pressed: controller
            .pressed_node_in(DIALOG)
            .and_then(|node| button_of(u16::try_from(gui.id_of(node)?).ok()?)),
    }
}
