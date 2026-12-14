//! What every shell screen does with its `vera20k-gui` widgets, done once:
//! keep their rects on the layout, turn the GUI's node events into the
//! shell's cues and into control-id events the screen acts on, and read the
//! status-line help of the hovered control. A screen describes its widgets
//! as a [`NodeSpec`] (each control carries its resource id in `Prop::Id`)
//! and matches [`PageEvent`]s by id.

use vera20k_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, UiEvent, Value};

use super::geom::RectPx;

/// The sounds the shell's owner-draw controls make; the app plays them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageCue {
    /// A press on an owner-draw button (`GUIMainButtonSound`).
    Button,
    /// A checkbox toggled (`GUICheckboxSound`).
    Checkbox,
    /// A press on a combo's face (`GUIComboOpenSound`, 0x006184A2).
    ComboOpen,
    /// A pick or dismissal in an open combo list (`GUIComboCloseSound`,
    /// 0x0060E4E9).
    ComboClose,
    /// A row picked in a list (`GenericClick`).
    ListClick,
}

/// One user action on a control, by resource id.
#[derive(Debug, Clone, PartialEq)]
pub enum PageEvent {
    Cue(PageCue),
    Activated(u16),
    Toggled(u16, bool),
    /// A combo's new selection.
    Picked(u16, i32),
    /// A trackbar's position; `final_` once the pointer lets go.
    Slid {
        id: u16,
        value: i32,
        final_: bool,
    },
    Selected(u16, u32),
    DoubleClicked(u16, u32),
    Scrolled(u16),
    TextChanged(u16, String),
    Submitted(u16, String),
    Cancelled(u16),
    /// A `Draggable` control was carried off its press.
    DragStarted(u16),
    /// A carried control was dropped, over the `DropTarget` control given.
    Dropped(u16, Option<u16>),
}

/// Builds `spec`'s children under the dialog root once; true when it built.
/// Buttons a box fed into the dialog carry no id and do not count.
pub fn ensure_built(gui: &mut Gui, root: NodeId, spec: impl FnOnce() -> NodeSpec) -> bool {
    let built = gui
        .tree()
        .children(root)
        .is_ok_and(|c| c.iter().any(|n| gui.id_of(*n).is_some()));
    if built {
        return false;
    }
    for child in spec().children {
        // A screen's own table: a refusal here is a programming error the
        // screen's tests catch, and the page then shows without that part.
        let _ = gui.create_tree(&child, Some(root));
    }
    true
}

/// Puts every control under `root` on its layout rect; a control without
/// one is hidden. It allocates nothing, so a renderer may run it every
/// frame (the app's `input::dialog_page::sync_dialog`).
pub fn sync_rects(gui: &mut Gui, root: NodeId, rect_of: impl Fn(u16) -> Option<RectPx>) {
    sync_rects_from(gui, root, &rect_of);
}

fn sync_rects_from(gui: &mut Gui, node: NodeId, rect_of: &dyn Fn(u16) -> Option<RectPx>) {
    if let Some(id) = gui.id_of(node).and_then(|id| u16::try_from(id).ok()) {
        // Written only on a change, so a steady frame writes nothing.
        let rect = rect_of(id);
        set_if_changed(gui, node, Prop::Rect, Value::Rect(rect.unwrap_or_default()));
        set_if_changed(gui, node, Prop::Visible, Value::Bool(rect.is_some()));
    }
    let count = gui.tree().children(node).map_or(0, <[NodeId]>::len);
    for index in 0..count {
        let child = gui
            .tree()
            .children(node)
            .ok()
            .and_then(|c| c.get(index).copied());
        let Some(child) = child else { break };
        sync_rects_from(gui, child, rect_of);
    }
}

/// Sets `prop` on `node` unless it already holds `value`.
pub fn set_if_changed(gui: &mut Gui, node: NodeId, prop: Prop, value: Value) {
    if gui.get(node, prop).ok().flatten() != Some(&value) {
        let _ = gui.set(node, prop, value);
    }
}

/// Sets `prop` on control `id` under `root`.
pub fn set(gui: &mut Gui, root: NodeId, id: u16, prop: Prop, value: Value) {
    if let Some(node) = gui.find_id(root, i32::from(id)) {
        let _ = gui.set(node, prop, value);
    }
}

/// Sets the text `prop` (`Text`, `Label`, `Art`) on control `id` under
/// `root` only when it differs: a per-frame sync allocates only on a change.
pub fn set_text(gui: &mut Gui, root: NodeId, id: u16, prop: Prop, text: &str) {
    if let Some(node) = gui.find_id(root, i32::from(id)) {
        set_node_text(gui, node, prop, text);
    }
}

/// [`set_text`] on `node` itself, for a host that keeps its nodes.
pub fn set_node_text(gui: &mut Gui, node: NodeId, prop: Prop, text: &str) {
    if !matches!(gui.get(node, prop), Ok(Some(Value::Text(old))) if old == text) {
        let _ = gui.set(node, prop, Value::Text(text.to_owned()));
    }
}

/// Control `id`'s value of `prop` under `root`.
pub fn get(gui: &Gui, root: NodeId, id: u16, prop: Prop) -> Option<&Value> {
    gui.get(gui.find_id(root, i32::from(id))?, prop)
        .ok()
        .flatten()
}

/// Whether checkbox `id` under `root` is checked.
pub fn checked(gui: &Gui, root: NodeId, id: u16) -> bool {
    get(gui, root, id, Prop::Checked) == Some(&Value::Bool(true))
}

/// Control `id`'s integer `prop` (a trackbar's `Pos`, a list's `Selected`).
pub fn int(gui: &Gui, root: NodeId, id: u16, prop: Prop) -> Option<i32> {
    match get(gui, root, id, prop)? {
        Value::Int(value) => Some(*value),
        _ => None,
    }
}

/// A key, or typed text one character at a time, into the top dialog's
/// focused edit, for a screen that runs the edit's notifications itself:
/// `changed` runs after each change (an admitted character's `EN_CHANGE`).
pub fn edit_input(
    c: &mut super::controller::DialogController,
    event: vera20k_gui::InputEvent,
    mut changed: impl FnMut(&mut super::controller::DialogController),
) {
    for event in super::controller::per_char(event) {
        c.on_input(event);
        if c.drain_events()
            .iter()
            .any(|event| matches!(event, UiEvent::TextChanged { .. }))
        {
            changed(c);
        }
    }
}

/// [`hovered_help`] of the tree's hovered control, borrowed from the tree.
pub fn hovered_key(gui: &Gui) -> Option<&str> {
    help_key(gui, gui.hovered()?)
}

/// `node`'s status help key, borrowed from the tree.
pub fn help_key(gui: &Gui, node: NodeId) -> Option<&str> {
    match gui.get(node, Prop::Tooltip).ok().flatten()? {
        Value::Text(key) => Some(key),
        _ => None,
    }
}

/// The status-line help of the hovered control (enable-unfiltered: a
/// disabled control still writes its help).
pub fn hovered_help(gui: &Gui, hovered: Option<NodeId>) -> Option<String> {
    match gui.get(hovered?, Prop::Tooltip).ok().flatten() {
        Some(Value::Text(key)) => Some(key.clone()),
        _ => None,
    }
}

/// A family page's right-panel buttons as nodes, each with its status help.
pub fn menu_buttons(spec: &super::menu_page::MenuPageSpec) -> impl Iterator<Item = NodeSpec> + '_ {
    spec.buttons().map(|b| {
        NodeSpec::new(NodeKind::Button)
            .id(i32::from(b.id))
            .tooltip(b.tooltip_key)
    })
}

/// The dialog rooted at `root`.
fn dialog_of(gui: &Gui, root: NodeId) -> Option<vera20k_gui::DialogId> {
    gui.dialogs().find(|d| gui.dialog_root(*d) == Some(root))
}

/// The node of the dialog rooted at `root` that shows pushed: captured and
/// still under the pointer (612B70), under another dialog too.
pub fn held_in(gui: &Gui, root: NodeId) -> Option<NodeId> {
    let dialog = dialog_of(gui, root)?;
    gui.pressed_in(dialog)
        .filter(|n| gui.hovered_in(dialog) == Some(*n))
}

/// The node a press captured in the dialog rooted at `root`, under the
/// pointer or not (the Skirmish family's buttons keep their pushed look).
pub fn captured_in(gui: &Gui, root: NodeId) -> Option<NodeId> {
    gui.pressed_in(dialog_of(gui, root)?)
}

/// The status help of the control hovered in the dialog rooted at `root`,
/// which may lie under another.
pub fn hovered_key_in(gui: &Gui, root: NodeId) -> Option<&str> {
    match gui
        .get(gui.hovered_in(dialog_of(gui, root)?)?, Prop::Tooltip)
        .ok()
        .flatten()?
    {
        Value::Text(key) => Some(key),
        _ => None,
    }
}

/// The GUI's events as cues and control-id events, in order: a control's
/// cue comes before what it did.
pub fn page_events(gui: &Gui, events: Vec<UiEvent>) -> Vec<PageEvent> {
    let mut out = Vec::with_capacity(events.len());
    let id = |node: NodeId| gui.id_of(node).and_then(|id| u16::try_from(id).ok());
    for event in events {
        match event {
            UiEvent::Pressed { node } => match gui.tree().kind(node) {
                Ok(NodeKind::Button) => out.push(PageEvent::Cue(PageCue::Button)),
                Ok(NodeKind::Combo) => out.push(PageEvent::Cue(PageCue::ComboOpen)),
                _ => {}
            },
            UiEvent::ComboOpened { .. } => out.push(PageEvent::Cue(PageCue::ComboOpen)),
            UiEvent::ComboClosed { .. } => out.push(PageEvent::Cue(PageCue::ComboClose)),
            UiEvent::Activated { node, .. } => out.extend(id(node).map(PageEvent::Activated)),
            UiEvent::Changed {
                node,
                value,
                final_,
            } => {
                let Some(id) = id(node) else { continue };
                match (gui.tree().kind(node), value) {
                    (Ok(NodeKind::Checkbox), Value::Bool(on)) => {
                        out.push(PageEvent::Cue(PageCue::Checkbox));
                        out.push(PageEvent::Toggled(id, on));
                    }
                    (Ok(NodeKind::Combo), Value::Int(row)) => out.push(PageEvent::Picked(id, row)),
                    (Ok(NodeKind::Trackbar | NodeKind::ScrollBar), Value::Int(value)) => {
                        out.push(PageEvent::Slid { id, value, final_ })
                    }
                    _ => {}
                }
            }
            UiEvent::ListSelected { node, row } => {
                out.push(PageEvent::Cue(PageCue::ListClick));
                out.extend(id(node).map(|id| PageEvent::Selected(id, row)));
            }
            UiEvent::ListDoubleClicked { node, row } => {
                out.extend(id(node).map(|id| PageEvent::DoubleClicked(id, row)))
            }
            UiEvent::Scrolled { node, .. } => out.extend(id(node).map(PageEvent::Scrolled)),
            UiEvent::TextChanged { node, text } => {
                out.extend(id(node).map(|id| PageEvent::TextChanged(id, text)))
            }
            UiEvent::Submitted { node, text } => {
                out.extend(id(node).map(|id| PageEvent::Submitted(id, text)))
            }
            UiEvent::Cancelled { node } => out.extend(id(node).map(PageEvent::Cancelled)),
            UiEvent::DragStarted { node } => out.extend(id(node).map(PageEvent::DragStarted)),
            UiEvent::Dropped { node, target } => {
                out.extend(id(node).map(|dragged| PageEvent::Dropped(dragged, target.and_then(id))))
            }
            _ => {}
        }
    }
    out
}

/// Rows the wheel moves a shell list, `lines` up positive: three a notch,
/// at least one for any movement (trackpads send fractions), at most 30.
pub fn wheel_rows(lines: f32) -> i32 {
    if !lines.is_finite() || lines == 0.0 {
        return 0;
    }
    match ((lines * 3.0).round() as i32).clamp(-30, 30) {
        0 => lines.signum() as i32,
        rows => rows,
    }
}

/// The wheel for the top dialog's open drop-down list: it scrolls
/// [`wheel_rows`] rows when the pointer at `x`, `y` is over it. True when a
/// list is open, which then owns the wheel even off the list or at its
/// ends, so the page under it does not move; a closed combo takes none.
pub fn wheel_popup(gui: &mut Gui, lines: f32, x: i32, y: i32, now: u64) -> bool {
    gui.wheel_popup(-wheel_rows(lines), x, y, now)
}

/// The wheel for the top dialog's list under the pointer, for a page with
/// no wheel route of its own whose lists keep their first row in the
/// widget: [`wheel_rows`] rows, kept to its rows. Whether it scrolled.
pub fn wheel_hovered_list(gui: &mut Gui, lines: f32, now: u64) -> bool {
    let rows = wheel_rows(lines);
    if rows == 0 || gui.pressed().is_some() {
        return false;
    }
    let Some(node) = gui.hovered() else {
        return false;
    };
    // Only a list takes it (`Gui::wheel_list`), one row a step.
    let _ = gui.set(node, Prop::WheelStep, Value::Int(1));
    let scrolled = gui.wheel_list(node, rows, now);
    gui.drain_events();
    scrolled
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use vera20k_gui::{DialogKind, InputEvent, MouseButton};

    #[test]
    fn wheel_rows_are_three_a_notch_at_least_one_and_at_most_thirty() {
        assert_eq!(wheel_rows(1.0), 3);
        assert_eq!(wheel_rows(-2.0), -6);
        assert_eq!(wheel_rows(0.1), 1, "a trackpad fraction still moves");
        assert_eq!(wheel_rows(-0.1), -1);
        assert_eq!(wheel_rows(0.5), 2);
        assert_eq!(wheel_rows(100.0), 30);
        assert_eq!(wheel_rows(-100.0), -30);
        assert_eq!(wheel_rows(0.0), 0);
        assert_eq!(wheel_rows(f32::NAN), 0);
    }

    /// A page with one combo of `rows` rows at the top left, eight shown.
    fn combo_page(rows: i32) -> (Gui, NodeId) {
        let mut gui = Gui::new(16);
        let root = gui.create(NodeKind::Dialog, None).unwrap();
        gui.push_dialog(root, DialogKind::Page).unwrap();
        ensure_built(&mut gui, root, || {
            NodeSpec::new(NodeKind::Dialog).child(NodeSpec::new(NodeKind::Combo).id(7))
        });
        sync_rects(&mut gui, root, |_| Some(RectPx::new(0, 0, 100, 20)));
        let combo = gui.find_id(root, 7).unwrap();
        gui.set(combo, Prop::RowCount, Value::Int(rows)).unwrap();
        gui.set(combo, Prop::Selected, Value::Int(0)).unwrap();
        gui.set(combo, Prop::VisibleRows, Value::Int(8)).unwrap();
        (gui, combo)
    }

    fn first_row(gui: &Gui, combo: NodeId) -> usize {
        gui.combo_drop_down(combo).map_or(0, |d| d.popup.first)
    }

    /// The colour, side, start and team lists: the wheel over the open list
    /// scrolls it three rows a notch within its rows and never picks; off
    /// it, the open list still owns the wheel; a closed combo takes none.
    #[test]
    fn the_wheel_scrolls_an_open_drop_down_and_leaves_a_closed_one_alone() {
        let (mut gui, combo) = combo_page(20);
        assert!(!wheel_popup(&mut gui, -1.0, 5, 5, 0), "closed: not taken");
        assert_eq!(
            gui.get(combo, Prop::Selected).unwrap(),
            Some(&Value::Int(0))
        );
        gui.open_popup(combo, 0).unwrap();
        let list = gui.combo_drop_down(combo).unwrap().popup.rect;
        let (x, y) = (list.x + 5, list.y + 5);
        assert!(wheel_popup(&mut gui, -1.0, x, y, 0));
        assert_eq!(first_row(&gui, combo), 3);
        assert!(wheel_popup(&mut gui, -10.0, x, y, 0));
        assert_eq!(first_row(&gui, combo), 12, "kept to the last eight rows");
        assert!(wheel_popup(&mut gui, 0.2, x, y, 0));
        assert_eq!(first_row(&gui, combo), 11);
        assert!(
            wheel_popup(&mut gui, 1.0, -50, -50, 0),
            "owned off the list"
        );
        assert_eq!(first_row(&gui, combo), 11, "but it does not move");
        assert!(wheel_popup(&mut gui, 10.0, x, y, 0));
        assert_eq!(first_row(&gui, combo), 0);
        assert!(gui.popup().is_some(), "the list stays open");
        assert_eq!(
            gui.get(combo, Prop::Selected).unwrap(),
            Some(&Value::Int(0))
        );
    }

    /// The LAN lobby's lists: the wheel scrolls the list under the pointer
    /// three rows a notch, a fraction one row, within its rows; elsewhere
    /// nothing moves.
    #[test]
    fn the_wheel_scrolls_the_hovered_list_only() {
        let mut gui = Gui::new(16);
        let root = gui.create(NodeKind::Dialog, None).unwrap();
        gui.push_dialog(root, DialogKind::Page).unwrap();
        ensure_built(&mut gui, root, || {
            NodeSpec::new(NodeKind::Dialog)
                .child(NodeSpec::new(NodeKind::List).id(1))
                .child(NodeSpec::new(NodeKind::Button).id(2))
        });
        sync_rects(&mut gui, root, |id| match id {
            1 => Some(RectPx::new(0, 0, 200, 100)),
            _ => Some(RectPx::new(0, 200, 50, 20)),
        });
        let list = gui.find_id(root, 1).unwrap();
        gui.set(list, Prop::RowCount, Value::Int(40)).unwrap();
        let top = |gui: &Gui| int(gui, root, 1, Prop::Top).unwrap_or(0);
        gui.input(InputEvent::PointerMove { x: 5, y: 205 }, 0);
        assert!(!wheel_hovered_list(&mut gui, -1.0, 0), "over the button");
        assert_eq!(top(&gui), 0);
        gui.input(InputEvent::PointerMove { x: 5, y: 5 }, 0);
        assert!(wheel_hovered_list(&mut gui, -1.0, 0));
        assert_eq!(top(&gui), 3);
        assert!(
            wheel_hovered_list(&mut gui, -0.1, 0),
            "a trackpad fraction moves a row"
        );
        assert_eq!(top(&gui), 4);
        assert!(wheel_hovered_list(&mut gui, 0.4, 0));
        assert_eq!(top(&gui), 3);
        assert!(!wheel_hovered_list(&mut gui, 0.0, 0));
        assert_eq!(top(&gui), 3);
        assert!(wheel_hovered_list(&mut gui, -100.0, 0));
        let far = top(&gui);
        while wheel_hovered_list(&mut gui, -100.0, 0) {}
        let max = top(&gui);
        assert!(max > 4 && max < 40, "kept to the rows");
        assert_eq!(far, max.min(33), "at most 30 rows at once");
        assert!(!wheel_hovered_list(&mut gui, -1.0, 0), "already at the end");
        assert!(!wheel_hovered_list(&mut gui, f32::NAN, 0));
        assert!(gui.drain_events().is_empty(), "wheel_hovered_list drains scroll events");
        // Pressing the scrollbar holds a capture; wheeling mid-drag does nothing.
        gui.input(InputEvent::PointerMove { x: 195, y: 50 }, 0);
        gui.input(
            InputEvent::PointerDown {
                x: 195,
                y: 50,
                button: MouseButton::Left,
            },
            0,
        );
        assert!(gui.pressed().is_some(), "scrollbar press holds capture");
        let held_top = top(&gui);
        assert!(
            !wheel_hovered_list(&mut gui, 1.0, 0),
            "no wheel scroll while a press is held"
        );
        assert_eq!(top(&gui), held_top);
    }

    #[test]
    fn a_checkbox_click_cues_before_it_reports_and_rects_follow_the_layout() {
        let mut gui = Gui::new(16);
        let root = gui.create(NodeKind::Dialog, None).unwrap();
        gui.push_dialog(root, DialogKind::Page).unwrap();
        ensure_built(&mut gui, root, || {
            NodeSpec::new(NodeKind::Dialog)
                .child(
                    NodeSpec::new(NodeKind::Checkbox)
                        .id(0x5F5)
                        .tooltip("STT:WOLOptionsPage"),
                )
                .child(NodeSpec::new(NodeKind::Button).id(1))
        });
        sync_rects(&mut gui, root, |id| {
            (id == 0x5F5).then_some(RectPx::new(0, 0, 18, 18))
        });
        let hidden = gui.find_id(root, 1).unwrap();
        assert_eq!(
            gui.get(hidden, Prop::Visible).unwrap(),
            Some(&Value::Bool(false))
        );
        for event in [
            InputEvent::PointerMove { x: 5, y: 5 },
            InputEvent::PointerDown {
                x: 5,
                y: 5,
                button: MouseButton::Left,
            },
            InputEvent::PointerUp {
                x: 5,
                y: 5,
                button: MouseButton::Left,
            },
        ] {
            gui.input(event, 0);
        }
        assert_eq!(
            hovered_help(&gui, gui.hovered()).as_deref(),
            Some("STT:WOLOptionsPage")
        );
        let events = gui.drain_events();
        assert_eq!(
            page_events(&gui, events),
            [
                PageEvent::Cue(PageCue::Checkbox),
                PageEvent::Toggled(0x5F5, true)
            ]
        );
        // The tree owns the value the screen reads back.
        assert!(checked(&gui, root, 0x5F5) && !checked(&gui, root, 1));
        assert_eq!(hovered_key(&gui), Some("STT:WOLOptionsPage"));
    }
}
