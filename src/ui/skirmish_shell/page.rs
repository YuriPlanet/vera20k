//! Skirmish setup `0x102`'s controls as `vera20k-gui` widgets: the right
//! panel's owner-draw buttons, the player rows' combos, the option boxes and
//! sliders, and the statics whose hover writes the status line. The widgets
//! own the interaction (capture, the open list, its scrollbar, the hot row);
//! the session values the launch reads stay in [`SkirmishShellState`], and
//! each sync shows them. A row slot's combos show the player row
//! [`SkirmishShellState::slot_row`] maps it to.

use vera20k_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Rgba, Value};

use super::layout::{
    COPILOT_MENU, PROFILE_MENU, RectPx, SEAT_MENU, SKIRMISH_LONG_ROW_COUNT, SKIRMISH_ROW_COUNT,
    SkirmishCheckboxId, SkirmishShellLayout, SkirmishTrackbarId, TEAM_MENU, combo_face_rect,
};
use super::state::{
    OwnerDrawButton, SkirmishComboId, SkirmishComboItem, SkirmishCountryChoice,
    SkirmishHoverTarget as Target, SkirmishShellAction, SkirmishShellState, apply_combo_selection,
    combo_dropdown_max_visible_rows, combo_items, combo_open, combo_rect, player_row_visible,
    selected_combo_item, selected_combo_item_index, status_help_key_for_hover,
};
use crate::map::scenario_menu::MapMenuEntry;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::game_speed::SpeedContext;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::page::{self, PageCue, PageEvent};

/// The page's dialog in the shell controller.
pub const DIALOG: DialogResourceId = DialogResourceId(0x0102);

/// The page's fixed controls by resource id, in paint order. VERA's two
/// right-panel buttons take ids gamemd's dialog has none of.
const CONTROLS: [(u16, Target); 19] = [
    (0x54E, Target::Checkbox(SkirmishCheckboxId::ShortGame0x54e)),
    (0x693, Target::Checkbox(SkirmishCheckboxId::McvRepacks0x693)),
    (
        0x696,
        Target::Checkbox(SkirmishCheckboxId::CratesAppear0x696),
    ),
    (
        0x69A,
        Target::Checkbox(SkirmishCheckboxId::SuperWeapons0x69a),
    ),
    (
        0x69D,
        Target::Checkbox(SkirmishCheckboxId::BuildOffAlly0x69d),
    ),
    (0x529, Target::Trackbar(SkirmishTrackbarId::GameSpeed0x529)),
    (0x511, Target::Trackbar(SkirmishTrackbarId::Credits0x511)),
    (0x50C, Target::Trackbar(SkirmishTrackbarId::UnitCount0x50c)),
    (
        0x617,
        Target::OwnerDrawButton(OwnerDrawButton::StartGame0x617),
    ),
    (
        0x5AA,
        Target::OwnerDrawButton(OwnerDrawButton::ChooseMap0x5aa),
    ),
    (
        0x7101,
        Target::OwnerDrawButton(OwnerDrawButton::GameOptions),
    ),
    (0x7102, Target::OwnerDrawButton(OwnerDrawButton::Setups)),
    (
        super::layout::LAYOUT_SWITCH,
        Target::OwnerDrawButton(OwnerDrawButton::SwitchLayout),
    ),
    (0x5C0, Target::OwnerDrawButton(OwnerDrawButton::Back0x5c0)),
    (0x6A0, Target::PlayerName0x6a0),
    (0x468, Target::MapPreview0x468),
    (0x6EC, Target::GameTypeLabel0x6ec),
    (0x5A8, Target::ScenarioLabel0x5a8),
    (0x695, Target::StatusHelp0x695),
];
/// The name box: a dialog's Win32 edit, so a press that focuses it selects
/// the name, and `EM_LIMITTEXT` caps its ANSI bytes.
const PLAYER_NAME: u16 = 0x6A0;
/// VERA's scrollbar beside the computer rows: a List over them that only
/// scrolls (its rect is the scrollbar alone), a row an arrow step and a
/// wheel notch ([`super::state::opponent_scroll_rows`]).
pub const OPPONENT_SCROLL: u16 = 0x7104;
/// The row slots' flag pictures (gamemd's `0x6DA..0x6E1`, then VERA's).
const FLAG: u16 = 0x7300;
/// VERA: the row slots' left-margin numbers, `ROW_NUMBER + slot`. Past the
/// flags (`0x7300..0x730C`) and clear of the combos and headings.
const ROW_NUMBER: u16 = 0x7310;
/// The row slots' flag pictures as they paint, `FLAG_ART + slot`: `Image`
/// nodes on the flags' rects (the flag statics keep their hover help), each
/// its `Art` as [`show_flags`] puts it. Past the row numbers.
pub const FLAG_ART: u16 = 0x7320;
/// VERA: a row number takes the same yellow as the player columns' text when
/// the seat is taken, and the disabled red an empty ("None") row's captions
/// take when it is not — the two colours the row's own combo face uses.
const NUMBER_TAKEN: Value = Value::Rgba(Rgba(0xFF, 0xFF, 0, 0xFF));
const NUMBER_EMPTY: Value = Value::Rgba(Rgba(0x9F, 0, 0, 0xFF));
/// The row slots' combos: `COMBO + kind * 0x20 + slot`, kind 0 the computer
/// type, then Side, Color, Start and Team.
const COMBO: u16 = 0x7200;

/// Whether control `id` is a row slot's Start or Team combo, whose short
/// captions VERA's wide page centres as its game room does.
pub fn is_start_or_team(id: i32) -> bool {
    let first = i32::from(COMBO);
    (first + 3 * 0x20..first + 5 * 0x20).contains(&id)
        && (id - first) % 0x20 < SKIRMISH_LONG_ROW_COUNT as i32
}

fn control(id: u16) -> Option<Target> {
    CONTROLS
        .iter()
        .find(|(c, _)| *c == id)
        .map(|(_, target)| *target)
}

/// The combo control `kind` of row slot `slot` stands for now.
fn combo_id(state: &SkirmishShellState, kind: u16, slot: usize) -> Option<SkirmishComboId> {
    let row = state.slot_row(slot);
    Some(match kind {
        0 => SkirmishComboId::AiType(row.checked_sub(1).filter(|_| slot > 0)?),
        1 => SkirmishComboId::Side(row),
        2 => SkirmishComboId::Color(row),
        3 => SkirmishComboId::Start(row),
        4 => SkirmishComboId::Team(row),
        _ => return None,
    })
}

/// VERA's Quick Team Setup, Bulk Seat Actions, Play Profile switcher, and
/// Co-pilot switcher under the options, combos of their own ids ([`TEAM_MENU`],
/// [`SEAT_MENU`], [`PROFILE_MENU`], [`COPILOT_MENU`]).
const MENUS: [(u16, SkirmishComboId); 4] = [
    (TEAM_MENU, SkirmishComboId::TeamMenu),
    (SEAT_MENU, SkirmishComboId::SeatMenu),
    (PROFILE_MENU, SkirmishComboId::ProfileMenu),
    (COPILOT_MENU, SkirmishComboId::CopilotMenu),
];

/// The width VERA's menus open at, in 800x600 pixels: room for Fill with
/// AI's longest caption.
const MENU_LIST_W: i32 = 250;

fn menu_of(id: u16) -> Option<SkirmishComboId> {
    MENUS
        .iter()
        .find(|(menu, _)| *menu == id)
        .map(|(_, combo)| *combo)
}

/// The combo widget `id` stands for now: a row slot's or one of the menus.
fn any_combo(state: &SkirmishShellState, id: u16) -> Option<SkirmishComboId> {
    menu_of(id).or_else(|| combo_of(state, id).map(|(combo, _)| combo))
}

fn combo_of(state: &SkirmishShellState, id: u16) -> Option<(SkirmishComboId, usize)> {
    let offset = id.checked_sub(COMBO)?;
    let slot = usize::from(offset % 0x20);
    combo_id(state, offset / 0x20, slot)
        .filter(|_| slot < SKIRMISH_LONG_ROW_COUNT)
        .zip(Some(slot))
}

fn flag_slot(id: u16) -> Option<usize> {
    id.checked_sub(FLAG)
        .map(usize::from)
        .filter(|slot| *slot < SKIRMISH_LONG_ROW_COUNT)
}

/// The row slot `ROW_NUMBER + slot` numbers.
fn row_number_slot(id: u16) -> Option<usize> {
    id.checked_sub(ROW_NUMBER)
        .map(usize::from)
        .filter(|slot| *slot < SKIRMISH_LONG_ROW_COUNT)
}

/// The player columns' and the sliders' headings, statics with no control of
/// their own (VERA's ids).
use super::layout::HEADINGS;

/// The words the page's captions take: each combo row's label (the menus'
/// items among them), the Random a country face shows (`GUI:RandomEx`), the
/// menus' captions in [`MENUS`] order, the option boxes' and the right
/// panel's buttons' captions in [`CONTROLS`] order, and the headings.
#[derive(Debug, Clone, Default)]
pub struct SkirmishLabels {
    pub items: Vec<(SkirmishComboItem, String)>,
    pub random_country: String,
    pub menus: [String; 4],
    pub checkboxes: [String; 5],
    pub buttons: [String; 6],
    pub headings: [String; 8],
}

impl SkirmishLabels {
    fn item(&self, item: SkirmishComboItem) -> String {
        let found = self.items.iter().find(|(i, _)| *i == item);
        found.map_or_else(String::new, |(_, label)| label.clone())
    }
}

/// The page's widgets in paint order: the combos row by row, the option
/// boxes, the sliders, the right panel's buttons, then the statics that
/// only carry status help.
fn spec() -> NodeSpec {
    let combos = (0..SKIRMISH_LONG_ROW_COUNT).flat_map(|slot| {
        (u16::from(slot == 0)..5).map(move |kind| {
            NodeSpec::new(NodeKind::Combo).id(i32::from(COMBO + kind * 0x20) + slot as i32)
        })
    });
    let flags = (0..SKIRMISH_LONG_ROW_COUNT).map(|slot| (FLAG + slot as u16, Target::FlagPicture));
    let controls = CONTROLS.into_iter().chain(flags).map(|(id, target)| {
        let spec = match target {
            Target::Checkbox(_) => NodeSpec::new(NodeKind::Checkbox),
            Target::Trackbar(_) => {
                NodeSpec::new(NodeKind::Trackbar).with(Prop::RehoverOnRelease, Value::Bool(true))
            }
            Target::OwnerDrawButton(OwnerDrawButton::Back0x5c0) => {
                NodeSpec::new(NodeKind::Button).with(Prop::TabStop, Value::Bool(true))
            }
            Target::OwnerDrawButton(_) => NodeSpec::new(NodeKind::Button),
            Target::PlayerName0x6a0 => NodeSpec::new(NodeKind::Edit)
                .with(
                    Prop::TextInset,
                    Value::Rect(super::layout::FRAMED_EDIT_TEXT_INSET),
                )
                .with(Prop::SelectOnFocus, Value::Bool(true))
                // A press anywhere else on the page takes the focus.
                .with(Prop::BlurOnPress, Value::Bool(true))
                .with(
                    Prop::MaxBytes,
                    Value::Int(super::state::PLAYER_NAME_EDIT_LIMIT_BYTES as i32),
                ),
            // A static hovers for its status help, none for the status line.
            _ => NodeSpec::new(NodeKind::Text),
        };
        spec.id(id.into())
            .tooltip(status_help_key_for_hover(target).unwrap_or_default())
    });
    let headings = (0..8).map(|index| NodeSpec::new(NodeKind::Text).id((HEADINGS + index).into()));
    // VERA: a number for each visible player row, centred in the margin to
    // the name box's left. They carry no hover help and take no press.
    let centre = Value::Int((ShellAlign::H_CENTER | ShellAlign::V_CENTER).0.into());
    let row_numbers = (0..SKIRMISH_LONG_ROW_COUNT).map(|slot| {
        NodeSpec::new(NodeKind::Text)
            .id((ROW_NUMBER + slot as u16).into())
            .with(Prop::Align, centre.clone())
    });
    // The scrollbar takes a press first, as it did over the page's controls;
    // its list shows no selection.
    let scroll = NodeSpec::new(NodeKind::List)
        .id(OPPONENT_SCROLL.into())
        .with(Prop::WheelStep, Value::Int(1))
        .with(Prop::RehoverOnRelease, Value::Bool(true))
        .with(Prop::NoSelectionFill, Value::Bool(true));
    let flag_art = (0..SKIRMISH_LONG_ROW_COUNT)
        .map(|slot| NodeSpec::new(NodeKind::Image).id((FLAG_ART + slot as u16).into()));
    let menus = MENUS.map(|(id, combo)| {
        NodeSpec::new(NodeKind::Combo)
            .id(id.into())
            .tooltip(status_help_key_for_hover(Target::ComboFace(combo)).unwrap_or_default())
    });
    NodeSpec::new(NodeKind::Dialog)
        .child(scroll)
        .children(combos)
        .children(menus)
        .children(controls)
        .children(row_numbers)
        .children(headings)
        .children(flag_art)
}

/// The row slot `FLAG_ART + slot` pictures.
fn flag_art_slot(id: u16) -> Option<usize> {
    id.checked_sub(FLAG_ART)
        .map(usize::from)
        .filter(|slot| *slot < SKIRMISH_LONG_ROW_COUNT)
}

/// Puts each row slot's flag picture, `flag(slot)` (none for a row that
/// shows none), on its `FLAG_ART` node under `root`. The pictures are the
/// tree's last children, built in slot order, so each is found by its
/// place, not a search; a node's `Art` changes only when its flag does.
pub fn show_flags<'a>(gui: &mut Gui, root: NodeId, flag: impl Fn(usize) -> Option<&'a str>) {
    let Ok(children) = gui.tree().children(root) else {
        return;
    };
    let Some(first) = children.len().checked_sub(SKIRMISH_LONG_ROW_COUNT) else {
        return;
    };
    let nodes: [Option<NodeId>; SKIRMISH_LONG_ROW_COUNT] =
        std::array::from_fn(|slot| children.get(first + slot).copied());
    for (slot, node) in nodes.into_iter().enumerate() {
        let Some(node) = node.filter(|node| {
            gui.id_of(*node) == Some(i32::from(FLAG_ART) + slot as i32)
        }) else {
            continue;
        };
        let art = flag(slot).unwrap_or_default();
        if !matches!(gui.get(node, Prop::Art), Ok(Some(Value::Text(old))) if old == art) {
            let _ = gui.set(node, Prop::Art, Value::Text(art.to_owned()));
        }
    }
}

/// Pack visible optional right-panel buttons (`Game Options`, `Setups`, wide
/// `Switch Layout`) contiguously into their 3 authored tile slots so hiding one
/// never leaves a blank tile gap in the column.
fn optional_rail_button_rect(
    state: &SkirmishShellState,
    layout: &SkirmishShellLayout,
    id: u16,
) -> Option<RectPx> {
    use crate::util::play_profiles::LobbyElement;
    const SLOTS: [u16; 3] = [0x7101, 0x7102, super::layout::LAYOUT_SWITCH];
    let plan = state.menu_plan();
    let visible = [
        (0x7101, state.shows_game_options_button()),
        (0x7102, plan.shows_lobby(LobbyElement::Setups)),
        (
            super::layout::LAYOUT_SWITCH,
            layout.statics.get(super::layout::LAYOUT_SWITCH).is_some()
                && plan.shows_lobby(LobbyElement::LayoutSwitch),
        ),
    ];
    let mut slot = 0usize;
    for (button_id, shown) in visible {
        if !shown {
            continue;
        }
        if button_id == id {
            return SLOTS
                .get(slot)
                .and_then(|&slot_id| layout.statics.get(slot_id));
        }
        slot += 1;
    }
    None
}

/// Control `id`'s rect on `layout`; none while it does not show.
fn rect(
    state: &SkirmishShellState,
    layout: &SkirmishShellLayout,
    maps: &[MapMenuEntry],
    id: u16,
) -> Option<RectPx> {
    let slot_shows = |slot: usize| {
        slot < layout.shown_rows && player_row_visible(state, maps, state.slot_row(slot))
    };
    if let Some((combo, slot)) = combo_of(state, id) {
        return combo_rect(layout, state, combo).filter(|_| slot_shows(slot));
    }
    if let Some(combo) = menu_of(id) {
        return combo_rect(layout, state, combo);
    }
    if let Some(slot) = flag_slot(id).or_else(|| flag_art_slot(id)) {
        return layout.flags.get(slot).copied().filter(|_| slot_shows(slot));
    }
    if let Some(slot) = row_number_slot(id) {
        let scrolling = super::state::opponent_scroll_geometry(layout, state, maps).is_some();
        return layout
            .row_numbers
            .get(slot)
            .copied()
            .filter(|_| scrolling && slot_shows(slot));
    }
    if id == OPPONENT_SCROLL {
        return super::state::opponent_scroll_geometry(layout, state, maps).map(|g| g.outer);
    }
    if matches!(id, 0x7101 | 0x7102 | super::layout::LAYOUT_SWITCH) {
        return optional_rail_button_rect(state, layout, id);
    }
    // The fixed controls and the headings stand in the layout's table.
    layout.statics.get(id)
}

/// Builds the page under the controller's `0x102` (pushing it when another
/// dialog is on top), puts it on `layout` and shows the session; its root.
pub fn sync_page(
    controller: &mut DialogController,
    state: &SkirmishShellState,
    layout: &SkirmishShellLayout,
    maps: &[MapMenuEntry],
    labels: &SkirmishLabels,
) -> Option<NodeId> {
    // VERA's Game Options box may sit over the page.
    if controller.root_in(DIALOG).is_none() {
        controller.ensure_active(DIALOG);
    }
    controller.set_scale(layout.scale);
    let root = controller.root_in(DIALOG)?;
    let gui = controller.gui_mut();
    page::ensure_built(gui, root, spec);
    page::sync_rects(gui, root, |id| rect(state, layout, maps, id));
    let scrollbar_w = vera20k_gui::shell::list::ListMetrics::scaled(layout.scale).scrollbar_w;
    // VERA: on the longer player list a low row's list would run over the
    // status line or off the screen, so it opens upward instead. gamemd's
    // eight rows never reach it.
    let flip = match layout.shown_rows > SKIRMISH_ROW_COUNT {
        true => layout.status_help.y,
        false => i32::MAX,
    };
    for (slot, kind) in (0..SKIRMISH_LONG_ROW_COUNT).flat_map(|slot| (0..5).map(move |k| (slot, k)))
    {
        let Some(id) = combo_id(state, kind, slot) else {
            continue;
        };
        let items = combo_items(state, maps, id);
        let face = match selected_combo_item(state, id) {
            Some(SkirmishComboItem::Country(SkirmishCountryChoice::Random)) => {
                labels.random_country.clone()
            }
            Some(item) => labels.item(item),
            None => String::new(),
        };
        let swatches = items.iter().map(|item| match item {
            SkirmishComboItem::Color(color) => color.to_string(),
            _ => String::new(),
        });
        let selected = selected_combo_item_index(state, maps, id).map_or(-1, |row| row as i32);
        let node = COMBO + kind * 0x20 + slot as u16;
        // The control rect runs down over its list; only the face hits.
        let hit = combo_rect(layout, state, id).map(|rect| combo_face_rect(rect, layout.scale));
        for (prop, value) in [
            (Prop::HitRect, Value::Rect(hit.unwrap_or_default())),
            (
                Prop::Items,
                Value::Items(items.iter().map(|item| labels.item(*item)).collect()),
            ),
            (Prop::Swatches, Value::Items(swatches.collect())),
            (Prop::Selected, Value::Int(selected)),
            (Prop::Text, Value::Text(face)),
            (Prop::Enabled, Value::Bool(combo_open(state, id))),
            (
                Prop::VisibleRows,
                Value::Int(combo_dropdown_max_visible_rows(id)),
            ),
            // A scrolling Start or Team list grows by its scrollbar, so the
            // rows keep the face's width for a caption (gamemd's nine starts
            // and four teams never scroll; ComboDropWin 0x0060D540 narrows
            // the rows instead).
            (
                Prop::PopupWiden,
                Value::Int(if matches!(kind, 3 | 4) {
                    scrollbar_w
                } else {
                    0
                }),
            ),
            (Prop::PopupFlipBelow, Value::Int(flip)),
        ] {
            page::set(gui, root, node, prop, value);
        }
    }
    // The menus show their caption, not a pick. Their list opens at least
    // [`MENU_LIST_W`] wide from the face's left edge and, past the status
    // line, above the face.
    for ((node, combo), caption) in MENUS.into_iter().zip(&labels.menus) {
        let items = combo_items(state, maps, combo);
        let cap = combo_dropdown_max_visible_rows(combo);
        let face = combo_rect(layout, state, combo).map(|rect| combo_face_rect(rect, layout.scale));
        let popup = face.map(|face| {
            let mut popup = vera20k_gui::shell::combobox::ComboPopup::new(
                face,
                layout.scale,
                items.len(),
                cap.max(0) as usize,
                0,
            );
            popup.rect.w = layout
                .scale
                .derive_rect(RectPx::new(0, 0, MENU_LIST_W, 0), |rect| rect)
                .w
                .max(face.w);
            if popup.rect.y + popup.rect.h > layout.status_help.y {
                popup.rect.y = face.y - 1 - popup.rect.h;
            }
            popup.rect
        });
        let selected = match combo {
            SkirmishComboId::ProfileMenu => state
                .profile_choices()
                .iter()
                .position(|choice| choice.active)
                .map_or(-1, |idx| idx as i32),
            SkirmishComboId::CopilotMenu => {
                let current = state.selected_copilot();
                if current.is_empty() {
                    0
                } else {
                    state
                        .copilot_files()
                        .iter()
                        .position(|file| file.eq_ignore_ascii_case(current))
                        .map_or(0, |idx| (idx + 1) as i32)
                }
            }
            _ => -1,
        };
        for (prop, value) in [
            (Prop::HitRect, Value::Rect(face.unwrap_or_default())),
            // Host-counted: the painter takes the rows from [`menu_rows`],
            // a greyed one in its own colour.
            (Prop::RowCount, Value::Int(items.len() as i32)),
            (Prop::VisibleRows, Value::Int(cap)),
            (Prop::Selected, Value::Int(selected)),
            (Prop::Text, Value::Text(caption.clone())),
            (Prop::Enabled, Value::Bool(combo_open(state, combo))),
            (Prop::PopupRect, Value::Rect(popup.unwrap_or_default())),
        ] {
            page::set(gui, root, node, prop, value);
        }
    }
    let (rows, shown) = super::state::opponent_scroll_rows(state, maps).unwrap_or_default();
    for (prop, value) in [
        (Prop::RowCount, rows),
        (Prop::VisibleRows, shown),
        (Prop::Top, state.first_opponent()),
    ] {
        page::set(gui, root, OPPONENT_SCROLL, prop, Value::Int(value as i32));
    }
    let name = Value::Text(state.player_name().to_owned());
    page::set(gui, root, PLAYER_NAME, Prop::Text, name);
    for (index, heading) in (HEADINGS..).zip(&labels.headings) {
        page::set(gui, root, index, Prop::Text, Value::Text(heading.clone()));
    }
    // VERA: number the visible rows by their player position, so a roster
    // scrolled past the eighth still reads 9, 10, 11... not 1, 2, 3... An
    // empty ("None") row's number takes the same disabled colour as the rest
    // of that row's captions; a taken seat stays yellow.
    for slot in 0..SKIRMISH_LONG_ROW_COUNT {
        let row = state.slot_row(slot);
        let taken = row == 0
            || state
                .opponents()
                .get(row - 1)
                .is_some_and(super::state::SkirmishShellOpponent::is_active);
        let node = ROW_NUMBER + slot as u16;
        page::set(
            gui,
            root,
            node,
            Prop::Text,
            Value::Text((row + 1).to_string()),
        );
        page::set(
            gui,
            root,
            node,
            Prop::Color,
            if taken {
                NUMBER_TAKEN.clone()
            } else {
                NUMBER_EMPTY.clone()
            },
        );
    }
    let mut captions = labels.checkboxes.iter().chain(&labels.buttons);
    for (id, target) in CONTROLS {
        if matches!(target, Target::OwnerDrawButton(_)) {
            let caption = captions.next().cloned().unwrap_or_default();
            page::set(gui, root, id, Prop::Text, Value::Text(caption));
        }
        match target {
            Target::Checkbox(checkbox) => {
                let caption = captions.next().cloned().unwrap_or_default();
                page::set(gui, root, id, Prop::Text, Value::Text(caption));
                let checked = state.checkbox(checkbox);
                page::set(gui, root, id, Prop::Checked, Value::Bool(checked));
            }
            Target::Trackbar(trackbar) => {
                let range = state.trackbar_bounds().visual_range(trackbar);
                for (prop, value) in [
                    (Prop::Min, range.min),
                    (Prop::Max, range.max),
                    (Prop::Step, range.step),
                    (Prop::Pos, trackbar_value(state, trackbar).0),
                ] {
                    page::set(gui, root, id, prop, Value::Int(value));
                }
                let shown = trackbar_value(state, trackbar).1;
                page::set(gui, root, id, Prop::Text, Value::Text(shown));
            }
            _ => {}
        }
    }
    Some(root)
}

/// A slider's thumb position and its value text: the speed's name, the
/// credits the dialog reads back ([`SkirmishShellState::credits`]) or the
/// unit count.
fn trackbar_value(state: &SkirmishShellState, id: SkirmishTrackbarId) -> (i32, String) {
    let bounds = state.trackbar_bounds();
    match id {
        SkirmishTrackbarId::GameSpeed0x529 => (
            SpeedContext::Offline.visual_position(state.game_speed()),
            SpeedContext::Offline.value_text(state.game_speed()),
        ),
        SkirmishTrackbarId::Credits0x511 => (
            bounds.credits_visual_position(state.starting_credits()),
            state.credits().to_string(),
        ),
        SkirmishTrackbarId::UnitCount0x50c => (state.unit_count(), state.unit_count().to_string()),
    }
}

/// Stores the slider's new thumb position; whether the value changed.
fn set_trackbar_value(state: &mut SkirmishShellState, id: SkirmishTrackbarId, visual: i32) -> bool {
    state.set_trackbar_visual(id, visual)
}

/// What the page's widget events do to the session, in order: the cues to
/// play and the button the user activated.
fn handle(
    state: &mut SkirmishShellState,
    maps: &[MapMenuEntry],
    events: Vec<PageEvent>,
) -> (Vec<PageCue>, Option<SkirmishShellAction>) {
    let (mut cues, mut action) = (Vec::new(), None);
    for event in events {
        match event {
            PageEvent::Cue(cue) => cues.push(cue),
            PageEvent::TextChanged(PLAYER_NAME, name) => {
                state.set_player_name(crate::util::native_string::acp_round_trip(&name));
            }
            PageEvent::Activated(id) => {
                if let Some(Target::OwnerDrawButton(button)) = control(id) {
                    action = Some(match button {
                        OwnerDrawButton::StartGame0x617 => SkirmishShellAction::StartGame,
                        OwnerDrawButton::ChooseMap0x5aa => SkirmishShellAction::ChooseMap,
                        OwnerDrawButton::GameOptions => SkirmishShellAction::GameOptions,
                        OwnerDrawButton::Setups => SkirmishShellAction::Setups,
                        OwnerDrawButton::SwitchLayout => SkirmishShellAction::SwitchLayout,
                        OwnerDrawButton::Back0x5c0 => SkirmishShellAction::BackOrExit,
                    });
                }
            }
            PageEvent::Toggled(id, on) => {
                if let Some(Target::Checkbox(checkbox)) = control(id) {
                    state.set_checkbox(checkbox, on);
                }
            }
            PageEvent::Picked(id, row) => {
                let combo = any_combo(state, id);
                let item = combo.and_then(|combo| {
                    combo_items(state, maps, combo)
                        .get(usize::try_from(row).ok()?)
                        .copied()
                });
                if let (Some(combo), Some(item)) = (combo, item) {
                    apply_combo_selection(state, combo, item);
                    // VERA: playing again after Observer gives the map's
                    // extra computer row back to its starts.
                    if combo == SkirmishComboId::Side(0) {
                        super::state::fit_rows_to_selected_map(state, maps);
                    }
                }
            }
            // A pointer-driven change clicks (`0x0061E6DD`); the dialog has no
            // `WM_HSCROLL` case for the notification sent before it.
            PageEvent::Slid {
                id,
                value,
                final_: false,
            } => {
                if let Some(Target::Trackbar(trackbar)) = control(id)
                    && set_trackbar_value(state, trackbar, value)
                {
                    cues.push(PageCue::ListClick);
                }
            }
            _ => {}
        }
    }
    (cues, action)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    Down,
    Move,
    Up,
}

/// Whether a slider holds the mouse (`SetCapture` 0x0061E4DF) until the
/// release.
pub fn slider_held(gui: &Gui) -> bool {
    gui.pressed()
        .is_some_and(|node| gui.tree().kind(node) == Ok(NodeKind::Trackbar))
}

/// Whether a slider or the computer rows' scrollbar holds the mouse until
/// the release; the status line keeps its text meanwhile.
pub fn pointer_held(gui: &Gui) -> bool {
    slider_held(gui)
        || gui
            .pressed()
            .is_some_and(|node| gui.tree().kind(node) == Ok(NodeKind::List))
}

/// The computer rows' scrollbar moved: the rows follow its top.
fn take_scroll(
    controller: &DialogController,
    state: &mut SkirmishShellState,
    events: &[PageEvent],
) {
    if events.contains(&PageEvent::Scrolled(OPPONENT_SCROLL))
        && let Some(root) = controller.root_in(DIALOG)
        && let Some(top) = page::int(controller.gui(), root, OPPONENT_SCROLL, Prop::Top)
    {
        state.set_first_opponent(top.max(0) as usize);
    }
}

/// One pointer message on the controller's top dialog of the Skirmish
/// family, as its widgets' events. A release that frees a held slider or
/// the computer rows (`RehoverOnRelease`) lets the dialog's hit test see the
/// pointer where it let go.
pub fn route(controller: &mut DialogController, at: Pointer, x: i32, y: i32) -> Vec<PageEvent> {
    match at {
        Pointer::Down => controller.on_pointer_down(x, y),
        Pointer::Move => controller.on_pointer_move(x, y),
        Pointer::Up => controller.on_pointer_up(x, y),
    }
    let raw = controller.drain_events();
    page::page_events(controller.gui(), raw)
}

/// The pointer at `x`, `y` on the page's widgets, VERA's scrollbar beside
/// the computer rows among them. Returns the cues to play and the button
/// the user activated.
pub fn pointer(
    controller: &mut DialogController,
    state: &mut SkirmishShellState,
    layout: &SkirmishShellLayout,
    maps: &[MapMenuEntry],
    labels: &SkirmishLabels,
    at: Pointer,
    x: i32,
    y: i32,
) -> (Vec<PageCue>, Option<SkirmishShellAction>) {
    if sync_page(controller, state, layout, maps, labels).is_none() {
        return (Vec::new(), None);
    }
    let open_menu = open_menu_top(controller);
    let mut events = route(controller, at, x, y);
    keep_menu_open(controller, state, maps, open_menu, &mut events);
    take_scroll(controller, state, &events);
    handle(state, maps, events)
}

/// Menu widget `id`'s rows as the painter shows them: each item's caption
/// and whether a click picks it (a greyed item or heading does not).
pub fn menu_rows(
    state: &SkirmishShellState,
    maps: &[MapMenuEntry],
    labels: &SkirmishLabels,
    id: u16,
) -> Option<Vec<(String, bool)>> {
    let items = combo_items(state, maps, menu_of(id)?);
    Some(
        items
            .into_iter()
            .map(|item| (labels.item(item), item.pickable()))
            .collect(),
    )
}

/// The menu whose list is open, with its first row.
fn open_menu_top(controller: &DialogController) -> Option<(u16, usize)> {
    let gui = controller.gui();
    let node = gui.popup()?;
    let id = u16::try_from(gui.id_of(node)?).ok()?;
    menu_of(id)?;
    Some((id, gui.combo_drop_down(node)?.popup.first))
}

/// A press on a menu's greyed item or heading picks nothing and keeps the
/// list open, with no close cue.
fn keep_menu_open(
    controller: &mut DialogController,
    state: &SkirmishShellState,
    maps: &[MapMenuEntry],
    open: Option<(u16, usize)>,
    events: &mut Vec<PageEvent>,
) {
    let Some((menu, top)) = open else {
        return;
    };
    let Some(at) = events.iter().position(|event| match *event {
        PageEvent::Picked(id, row) if id == menu => menu_of(id)
            .and_then(|combo| {
                combo_items(state, maps, combo)
                    .get(usize::try_from(row).ok()?)
                    .copied()
            })
            .is_some_and(|item| !item.pickable()),
        _ => false,
    }) else {
        return;
    };
    events.remove(at);
    events.retain(|event| *event != PageEvent::Cue(PageCue::ComboClose));
    if let Some(node) = controller.control(DIALOG, menu) {
        let _ = controller.gui_mut().open_popup(node, top);
    }
}

/// A held scrollbar arrow's repeat on the computer rows; whether anything
/// changed, and the next poll.
pub fn poll(
    controller: &mut DialogController,
    state: &mut SkirmishShellState,
) -> (bool, Option<crate::util::time::Instant>) {
    let gui = controller.gui();
    let held = controller.top_id() == Some(DIALOG)
        && gui
            .pressed()
            .is_some_and(|node| gui.id_of(node) == Some(OPPONENT_SCROLL.into()));
    if !held {
        return (false, None);
    }
    let next = controller.poll();
    let raw = controller.drain_events();
    let events = page::page_events(controller.gui(), raw);
    take_scroll(controller, state, &events);
    (!events.is_empty(), next)
}

/// The wheel: a notch moves the computer rows one row, wheel up toward the
/// first, wherever the pointer is. Not while a combo's list is open, which
/// owns the wheel (`ui::shell::page::wheel_popup`, ahead of the page), nor
/// while the scrollbar holds the mouse. Returns whether the rows moved.
pub fn wheel(
    controller: &mut DialogController,
    state: &mut SkirmishShellState,
    layout: &SkirmishShellLayout,
    maps: &[MapMenuEntry],
    labels: &SkirmishLabels,
    lines: f32,
) -> bool {
    if sync_page(controller, state, layout, maps, labels).is_none() {
        return false;
    }
    let gui = controller.gui();
    if gui.popup().is_some() || pointer_held(gui) {
        return false;
    }
    let Some(node) = controller.control(DIALOG, OPPONENT_SCROLL) else {
        return false;
    };
    let now = controller.now();
    let scrolled = controller.gui_mut().wheel_list(node, lines as i32, now);
    let events = controller.gui_mut().drain_events();
    let events = page::page_events(controller.gui(), events);
    take_scroll(controller, state, &events);
    scrolled
}

/// A key or typed text (none: a key the widgets do not read) for the
/// focused name box, which keeps its caret in view (`measure` the font's
/// text widths); whether the name box has the focus. Tab moves the focus to
/// the next stop, which the page models as Back's, so the box loses it.
pub fn key(
    controller: &mut DialogController,
    state: &mut SkirmishShellState,
    event: Option<vera20k_gui::InputEvent>,
    measure: impl Fn(&str) -> u32,
) -> bool {
    if controller.focused_control(DIALOG) != Some(PLAYER_NAME) {
        return false;
    }
    let Some(event) = event else {
        return true;
    };
    controller.on_input(event);
    let raw = controller.drain_events();
    handle(state, &[], page::page_events(controller.gui(), raw));
    scroll_player_name(controller, measure);
    true
}

/// Whether a press at `x`, `y` lands on the name box, as the page's widgets
/// hit-test it (an open list over it does not count).
pub fn over_name(controller: &DialogController, x: i32, y: i32) -> bool {
    let gui = controller.gui();
    let node = controller
        .root_in(DIALOG)
        .and_then(|root| gui.hit_at(root, x, y, true));
    node.is_some() && node == controller.control(DIALOG, PLAYER_NAME)
}

#[cfg(target_os = "horizon")]
pub fn player_name_focused(controller: &DialogController) -> bool {
    controller.top_id() == Some(DIALOG) && controller.focused_control(DIALOG) == Some(PLAYER_NAME)
}

#[cfg(target_os = "horizon")]
pub fn replace_player_name(
    controller: &mut DialogController,
    state: &mut SkirmishShellState,
    text: &str,
    measure: impl Fn(&str) -> u32,
) {
    let Some(node) = controller.control(DIALOG, PLAYER_NAME) else {
        return;
    };
    let Some(mut edit) = controller.gui().edit_state(node) else {
        return;
    };
    edit.set_units_limited(std::iter::empty(), 0);
    if controller.gui_mut().set_edit_state(node, &edit).is_ok() {
        state.player_name_mut().clear();
        key(
            controller,
            state,
            Some(vera20k_gui::InputEvent::Text(text.to_owned())),
            measure,
        );
    }
}

/// NewEdit keeps the name box's caret in view.
pub fn scroll_player_name(controller: &mut DialogController, measure: impl Fn(&str) -> u32) {
    if let Some(node) = controller.control(DIALOG, PLAYER_NAME) {
        let _ = controller.gui_mut().keep_caret_in_view(node, &measure);
    }
}

/// The control whose status help the pointer at `x`, `y` shows: nothing
/// under a box, the Game Options box's control while it covers the page,
/// else an open list's row, then the hovered control.
pub fn hover_target(
    gui: &Gui,
    root: Option<NodeId>,
    state: &SkirmishShellState,
    maps: &[MapMenuEntry],
    x: i32,
    y: i32,
) -> Option<Target> {
    if state.choose_map_modal().is_some() || state.validation_modal().is_some() {
        return None;
    }
    if state.game_options().is_some() {
        return super::game_options::hovered(gui).map(Target::GameOptions);
    }
    if let Some(open) = open_combo(gui, state)
        && let Some(list) = gui.popup().and_then(|node| gui.combo_drop_down(node))
        && let Some(row) = list.popup.row_at(x, y)
    {
        let item = combo_items(state, maps, open.id).get(row).copied();
        return item.map(|item| Target::ComboItem { id: open.id, item });
    }
    let node = gui
        .hovered()
        .filter(|node| root.is_some() && gui.tree().parent(*node) == Ok(root))?;
    let id = u16::try_from(gui.id_of(node)?).ok()?;
    match (any_combo(state, id), flag_slot(id)) {
        (Some(combo), _) => Some(Target::ComboFace(combo)),
        (_, Some(_)) => Some(Target::FlagPicture),
        _ => control(id),
    }
}

/// The combo the open list belongs to, with its first row and hot row.
pub fn open_combo(
    gui: &Gui,
    state: &SkirmishShellState,
) -> Option<super::state::OpenComboDropdown> {
    let node = gui.popup()?;
    let id = any_combo(state, u16::try_from(gui.id_of(node)?).ok()?)?;
    let list = gui.combo_drop_down(node)?;
    let (top_index, hot_row) = (list.popup.first, list.hot_row);
    Some(super::state::OpenComboDropdown {
        id,
        top_index,
        hot_row,
    })
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::controller::DialogController;

    /// A property of row slot `slot`'s number after the list scrolls by
    /// `first_opponent` on a page showing `rows` player rows, with `edit`
    /// setting the opponent rows before the page is synced.
    fn number_prop(
        slot: usize,
        first_opponent: usize,
        rows: usize,
        edit: impl FnOnce(&mut SkirmishShellState),
        prop: Prop,
    ) -> Option<Value> {
        let mut state = SkirmishShellState::default();
        state.set_first_opponent(first_opponent);
        edit(&mut state);
        let layout = crate::ui::skirmish_shell::layout::compute_layout_for_rows(800, 600, rows);
        let mut controller = DialogController::default();
        let root = sync_page(
            &mut controller,
            &state,
            &layout,
            &[],
            &SkirmishLabels::default(),
        )?;
        page::get(controller.gui(), root, ROW_NUMBER + slot as u16, prop).cloned()
    }

    fn number_text(slot: usize, first_opponent: usize, rows: usize) -> Option<String> {
        match number_prop(slot, first_opponent, rows, |_| {}, Prop::Text)? {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    #[test]
    fn only_the_start_and_team_combos_centre_on_the_wide_page() {
        let state = SkirmishShellState::default();
        for (slot, kind) in (0..SKIRMISH_LONG_ROW_COUNT).flat_map(|s| (0..5).map(move |k| (s, k))) {
            let id = i32::from(COMBO + kind * 0x20) + slot as i32;
            let start_or_team = matches!(
                combo_id(&state, kind, slot),
                Some(SkirmishComboId::Start(_) | SkirmishComboId::Team(_))
            );
            assert_eq!(is_start_or_team(id), start_or_team, "kind {kind} slot {slot}");
        }
        for id in [
            TEAM_MENU,
            SEAT_MENU,
            PROFILE_MENU,
            COPILOT_MENU,
            PLAYER_NAME,
            ROW_NUMBER,
            OPPONENT_SCROLL,
        ] {
            assert!(!is_start_or_team(i32::from(id)), "{id:#x}");
        }
    }

    #[test]
    fn profile_menu_fits_without_overlapping_menus_or_status_bar() {
        const LOWER_STRIP_TOP_800X600: i32 = 600 - 32;
        for rows in [8usize, 13usize] {
            let layout = crate::ui::skirmish_shell::layout::compute_layout_for_rows(800, 600, rows);
            let last_row = layout.rows.side_combos[rows - 1];
            let short_game = layout.statics.get(0x54E).unwrap();
            let team = layout.statics.get(TEAM_MENU).unwrap();
            let seat = layout.statics.get(SEAT_MENU).unwrap();
            let profile = layout.statics.get(PROFILE_MENU).unwrap();
            assert!(
                short_game.y >= last_row.y + crate::ui::skirmish_shell::COMBO_FACE_H,
                "rows={rows}: Short Game {} overlaps row {rows} bottom",
                short_game.y
            );
            assert!(team.y >= profile.y + profile.h, "rows={rows}");
            assert_eq!(team.y, seat.y, "rows={rows}");
            assert!(team.y + team.h <= LOWER_STRIP_TOP_800X600, "rows={rows}");
        }
        let small = crate::ui::skirmish_shell::layout::compute_layout(640, 480);
        let small_profile = small.statics.get(PROFILE_MENU).unwrap();
        assert!(small_profile.y + small_profile.h <= 480 - 32);

        let wide = crate::ui::skirmish_shell::layout::compute_wide_layout(1920, 1080).unwrap();
        let seat = wide.statics.get(SEAT_MENU).unwrap();
        let profile = wide.statics.get(PROFILE_MENU).unwrap();
        assert_eq!(profile.x, seat.x);
        assert!(seat.y >= profile.y + profile.h);
        assert!(seat.y + seat.h <= wide.status_help.y);

        let panel_map =
            crate::ui::skirmish_shell::layout::compute_wide_panel_map_layout(1920, 1080, 13)
                .unwrap();
        let pm_profile = panel_map.statics.get(PROFILE_MENU).unwrap();
        let pm_strip_top = panel_map
            .scale
            .scale_rect(RectPx::new(0, LOWER_STRIP_TOP_800X600, 0, 0))
            .y;
        assert!(pm_profile.y + pm_profile.h <= pm_strip_top);
    }

    #[test]
    fn profile_menu_scrolls_and_emits_menu_pick_for_many_profiles() {
        let mut state = SkirmishShellState::default();
        let choices = (0..12)
            .map(|i| crate::ui::skirmish_shell::SkirmishProfileChoice {
                id: format!("custom-{i}"),
                label: format!("Custom {i}"),
                description: format!("Description for custom {i}"),
                description_key: None,
                active: i == 0,
            })
            .collect();
        state.set_profile_choices(choices);

        let layout = crate::ui::skirmish_shell::layout::compute_layout(800, 600);
        let mut controller = DialogController::default();
        let mut labels = SkirmishLabels::default();
        labels.menus = [
            "Teams".into(),
            "Seats".into(),
            "Profile: Custom 0".into(),
            "Co-pilot: Off".into(),
        ];
        let items = combo_items(&state, &[], SkirmishComboId::ProfileMenu);
        assert_eq!(items.len(), 13);
        labels.items = items
            .iter()
            .map(|&item| (item, format!("{item:?}")))
            .collect();

        sync_page(&mut controller, &state, &layout, &[], &labels).unwrap();
        let face = layout.statics.get(PROFILE_MENU).unwrap();
        // Open dropdown by clicking the face arrow.
        let _ = pointer(
            &mut controller,
            &mut state,
            &layout,
            &[],
            &labels,
            Pointer::Down,
            face.x + face.w - 5,
            face.y + 5,
        );
        let _ = pointer(
            &mut controller,
            &mut state,
            &layout,
            &[],
            &labels,
            Pointer::Up,
            face.x + face.w - 5,
            face.y + 5,
        );
        assert!(controller.gui().popup().is_some());

        // Scroll down to reveal the final CustomizeProfiles entry, then click it.
        let now = controller.now();
        let popup_rect = controller
            .gui()
            .combo_drop_down(controller.gui().popup().unwrap())
            .unwrap()
            .popup
            .rect;
        let root = controller.root_in(DIALOG);
        assert_eq!(
            hover_target(
                controller.gui(),
                root,
                &state,
                &[],
                popup_rect.x + 10,
                popup_rect.y + 5,
            ),
            Some(Target::ComboItem {
                id: SkirmishComboId::ProfileMenu,
                item: SkirmishComboItem::ProfileChoice(0),
            })
        );
        assert!(page::wheel_popup(
            controller.gui_mut(),
            -5.0,
            popup_rect.x + 10,
            popup_rect.y + 10,
            now
        ));
        let pick_x = popup_rect.x + 10;
        let pick_y = popup_rect.y + popup_rect.h - 5;
        let customize_hover = hover_target(controller.gui(), root, &state, &[], pick_x, pick_y);
        assert_eq!(
            customize_hover,
            Some(Target::ComboItem {
                id: SkirmishComboId::ProfileMenu,
                item: SkirmishComboItem::CustomizeProfiles,
            })
        );
        assert_eq!(
            status_help_key_for_hover(customize_hover.unwrap()),
            Some("VERA:ProfilesHelp")
        );
        let _ = pointer(
            &mut controller,
            &mut state,
            &layout,
            &[],
            &labels,
            Pointer::Down,
            pick_x,
            pick_y,
        );
        let _ = pointer(
            &mut controller,
            &mut state,
            &layout,
            &[],
            &labels,
            Pointer::Up,
            pick_x,
            pick_y,
        );
        assert_eq!(
            state.take_menu_pick(),
            Some(crate::ui::skirmish_shell::MenuPick::CustomizeProfiles)
        );
    }

    #[test]
    fn row_numbers_start_at_one_on_the_players_row() {
        assert_eq!(number_text(0, 0, 8).as_deref(), Some("1"));
        assert_eq!(number_text(1, 0, 8).as_deref(), Some("2"));
        assert_eq!(number_text(7, 0, 8).as_deref(), Some("8"));
    }

    #[test]
    fn row_numbers_follow_scrolled_player_positions() {
        // Past the eighth: slot 1 shows the ninth opponent, player 10, not 2.
        assert_eq!(number_text(1, 8, 13).as_deref(), Some("10"));
        assert_eq!(number_text(12, 8, 13).as_deref(), Some("21"));
    }

    #[test]
    fn row_numbers_take_the_empty_seat_color() {
        // Default: the local row and opponent 0 (Easy) are taken; the rest
        // are None. A taken seat's number stays yellow; an empty one's takes
        // the same disabled red as its "None" captions.
        assert_eq!(
            number_prop(0, 0, 8, |_| {}, Prop::Color),
            Some(NUMBER_TAKEN.clone())
        );
        assert_eq!(
            number_prop(1, 0, 8, |_| {}, Prop::Color),
            Some(NUMBER_TAKEN.clone())
        );
        assert_eq!(
            number_prop(2, 0, 8, |_| {}, Prop::Color),
            Some(NUMBER_EMPTY.clone())
        );
        assert_eq!(
            number_prop(7, 0, 8, |_| {}, Prop::Color),
            Some(NUMBER_EMPTY.clone())
        );
    }

    #[test]
    fn filling_an_empty_seat_turns_its_number_yellow() {
        let fill_second = |state: &mut SkirmishShellState| {
            state.opponents_mut()[1].row_type = crate::ui::skirmish_shell::state::SkirmishAiRowType::Hard;
        };
        assert_eq!(
            number_prop(2, 0, 8, fill_second, Prop::Color),
            Some(NUMBER_TAKEN.clone())
        );
    }

    #[test]
    fn row_numbers_sit_left_of_the_name_box() {
        let layout = crate::ui::skirmish_shell::layout::compute_layout(800, 600);
        assert!(
            layout
                .row_numbers
                .iter()
                .all(|number| number.x + number.w <= layout.player_name.x)
        );
    }

    #[test]
    fn simple_menu_plan_hides_extra_skirmish_widgets_and_packs_optional_slots() {
        use crate::util::play_profiles::{LobbyElement, MenuPlan, UiElement};

        let mut state = SkirmishShellState::default();
        state.set_menu_plan(MenuPlan::simple());
        let layout = crate::ui::skirmish_shell::layout::compute_layout(800, 600);
        let wide = crate::ui::skirmish_shell::layout::compute_wide_layout(1920, 1080).unwrap();

        // Basic hides Game Options, Setups, Switch Layout, team and seat menus,
        // and row numbers when the map does not scroll past 8 rows.
        for id in [
            0x7101,
            0x7102,
            super::super::layout::LAYOUT_SWITCH,
            TEAM_MENU,
            SEAT_MENU,
            COPILOT_MENU,
            ROW_NUMBER,
        ] {
            assert_eq!(rect(&state, &layout, &[], id), None, "4:3 id {id:#x}");
            assert_eq!(rect(&state, &wide, &[], id), None, "wide id {id:#x}");
        }
        assert_eq!(state.visible_top_button_count(false), 2);
        assert_eq!(state.visible_top_button_count(true), 2);
        // Retail Start Game, Choose Map, and Back always stay visible.
        assert!(rect(&state, &layout, &[], 0x617).is_some());
        assert!(rect(&state, &layout, &[], 0x5AA).is_some());
        assert!(rect(&state, &layout, &[], 0x5C0).is_some());

        // Pinning only Setups packs it into slot 0 (Game Options' rect) with no blank gap.
        state.set_menu_plan(MenuPlan::simple().with_element(UiElement::Lobby(LobbyElement::Setups)));
        assert_eq!(rect(&state, &layout, &[], 0x7101), None);
        assert_eq!(
            rect(&state, &layout, &[], 0x7102),
            layout.statics.get(0x7101)
        );
        assert_eq!(state.visible_top_button_count(false), 3);

        // Both profiles and custom layouts keep the switcher anchored, including on long maps.
        let small = crate::ui::skirmish_shell::layout::compute_layout(640, 480);
        let long = crate::ui::skirmish_shell::layout::compute_layout_for_rows(800, 600, 13);
        let panel =
            crate::ui::skirmish_shell::layout::compute_wide_panel_map_layout(1920, 1080, 13)
                .unwrap();
        for page in [&small, &layout, &long, &wide, &panel] {
            for plan in [
                MenuPlan::simple(),
                MenuPlan::full(),
                MenuPlan::simple().with_element(UiElement::Lobby(LobbyElement::SeatMenu)),
            ] {
                state.set_menu_plan(plan);
                let profile = rect(&state, page, &[], PROFILE_MENU).expect("profile");
                assert_eq!(Some(profile), page.statics.get(PROFILE_MENU));
                assert!(profile.y + profile.h <= page.status_help.y);
                for id in [TEAM_MENU, SEAT_MENU] {
                    if let Some(tool) = rect(&state, page, &[], id) {
                        assert!(tool.y >= profile.y + profile.h);
                        assert!(tool.y + tool.h <= page.status_help.y);
                    }
                }
            }
        }
        state.set_menu_plan(MenuPlan::simple());

        // Scrolling maps show row numbers even in Basic.
        let big_map = MapMenuEntry {
            file_name: "big16.yrm".to_owned(),
            display_name: "Big 16".to_owned(),
            author: None,
            preview: crate::map::preview::PreviewSection::default(),
            multiplayer_start_waypoints: (0..16)
                .map(|idx| crate::map::waypoints::Waypoint {
                    index: idx,
                    rx: idx as u16,
                    ry: idx as u16,
                })
                .collect(),
            player_capacity: 16,
            preview_source_bounds: None,
        };
        let big_maps = [big_map];
        let long_layout = crate::ui::skirmish_shell::layout::compute_layout_for_rows(800, 600, 13);
        assert!(rect(&state, &long_layout, &big_maps, ROW_NUMBER).is_some());
    }

    #[test]
    fn copilot_menu_fits_shows_in_simple_and_full_when_installed_and_emits_picks() {
        use crate::util::play_profiles::MenuPlan;

        const LOWER_STRIP_TOP_800X600: i32 = 600 - 32;
        for rows in [8usize, 13usize] {
            let layout = crate::ui::skirmish_shell::layout::compute_layout_for_rows(800, 600, rows);
            let seat = layout.statics.get(SEAT_MENU).unwrap();
            let profile = layout.statics.get(PROFILE_MENU).unwrap();
            let copilot = layout.statics.get(COPILOT_MENU).unwrap();
            assert_eq!(copilot.x, seat.x, "rows={rows}");
            assert_eq!(copilot.y, profile.y, "rows={rows}");
            assert!(seat.y >= copilot.y + copilot.h, "rows={rows}");
            assert!(copilot.y + copilot.h <= LOWER_STRIP_TOP_800X600, "rows={rows}");
        }
        let small = crate::ui::skirmish_shell::layout::compute_layout(640, 480);
        let small_copilot = small.statics.get(COPILOT_MENU).unwrap();
        assert!(small_copilot.y + small_copilot.h <= 480 - 32);

        let panel_map =
            crate::ui::skirmish_shell::layout::compute_wide_panel_map_layout(1920, 1080, 13)
                .unwrap();
        let pm_copilot = panel_map.statics.get(COPILOT_MENU).unwrap();
        let pm_strip_top = panel_map
            .scale
            .scale_rect(RectPx::new(0, LOWER_STRIP_TOP_800X600, 0, 0))
            .y;
        assert!(pm_copilot.y + pm_copilot.h <= pm_strip_top);

        let wide = crate::ui::skirmish_shell::layout::compute_wide_layout(1920, 1080).unwrap();
        let wide_profile = wide.statics.get(PROFILE_MENU).unwrap();
        let wide_copilot = wide.statics.get(COPILOT_MENU).unwrap();
        assert_eq!(wide_copilot.x, wide_profile.x);
        assert!(wide_copilot.y >= wide_profile.y + wide_profile.h);
        assert!(wide_copilot.y + wide_copilot.h <= wide.status_help.y);

        let mut state = SkirmishShellState::default();
        let layout = crate::ui::skirmish_shell::layout::compute_layout(800, 600);
        // Both profiles hide the menu if there are no co-pilots.
        assert_eq!(rect(&state, &layout, &[], COPILOT_MENU), None);
        assert_eq!(rect(&state, &wide, &[], COPILOT_MENU), None);

        // Advanced keeps the co-pilot menu at its authored position.
        state.set_copilots(vec!["autoplay_copilot.wasm".into()], String::new());
        assert_eq!(
            rect(&state, &layout, &[], COPILOT_MENU),
            layout.statics.get(COPILOT_MENU)
        );
        assert_eq!(
            rect(&state, &wide, &[], COPILOT_MENU),
            wide.statics.get(COPILOT_MENU)
        );

        // In Basic, Profile and Co-pilot occupy the first two slots.
        state.set_menu_plan(MenuPlan::simple());
        for page in [&layout, &wide] {
            assert_eq!(
                rect(&state, page, &[], PROFILE_MENU),
                page.statics.get(PROFILE_MENU)
            );
        }
        assert_eq!(
            rect(&state, &layout, &[], COPILOT_MENU),
            layout.statics.get(COPILOT_MENU)
        );
        assert_eq!(
            rect(&state, &wide, &[], COPILOT_MENU),
            wide.statics.get(TEAM_MENU)
        );

        // Picking an entry from the dropdown emits MenuPick::Copilot(0).
        state.set_menu_plan(MenuPlan::full());
        let mut controller = DialogController::default();
        let mut labels = SkirmishLabels::default();
        labels.menus = [
            "Teams".into(),
            "Seats".into(),
            "Profile".into(),
            "Co-pilot: Off".into(),
        ];
        let items = combo_items(&state, &[], SkirmishComboId::CopilotMenu);
        assert_eq!(
            items,
            vec![
                SkirmishComboItem::CopilotOff,
                SkirmishComboItem::CopilotChoice(0),
            ]
        );
        labels.items = items
            .iter()
            .map(|&item| (item, format!("{item:?}")))
            .collect();
        sync_page(&mut controller, &state, &layout, &[], &labels).unwrap();
        let face = layout.statics.get(COPILOT_MENU).unwrap();
        let _ = pointer(
            &mut controller,
            &mut state,
            &layout,
            &[],
            &labels,
            Pointer::Down,
            face.x + face.w - 5,
            face.y + 5,
        );
        let _ = pointer(
            &mut controller,
            &mut state,
            &layout,
            &[],
            &labels,
            Pointer::Up,
            face.x + face.w - 5,
            face.y + 5,
        );
        let popup_rect = controller
            .gui()
            .combo_drop_down(controller.gui().popup().unwrap())
            .unwrap()
            .popup
            .rect;
        let pick_x = popup_rect.x + 10;
        let pick_y = popup_rect.y + popup_rect.h - 5;
        let _ = pointer(
            &mut controller,
            &mut state,
            &layout,
            &[],
            &labels,
            Pointer::Down,
            pick_x,
            pick_y,
        );
        let _ = pointer(
            &mut controller,
            &mut state,
            &layout,
            &[],
            &labels,
            Pointer::Up,
            pick_x,
            pick_y,
        );
        assert_eq!(
            state.take_menu_pick(),
            Some(crate::ui::skirmish_shell::MenuPick::Copilot(0))
        );
    }
}
