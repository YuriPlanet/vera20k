//! VERA's Superweapons page: the second level under the skirmish Game
//! Options, where each superweapon the rules carry takes its own build limit,
//! 0 keeping it out of the game.
//!
//! The rows are the superweapon names the rules read
//! (`SuperWeapon=`/`SuperWeapon2=` on a building), so a mod's own supers show
//! up without a table here. A value the page admits is 0 to
//! [`SUPERWEAPON_LIMIT_MAX`]; a superweapon without a row value follows the
//! Game Options' Superweapon Limit.

use std::collections::BTreeMap;

use vera20k_gui::{NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::rules::personal_rules::SUPERWEAPON_LIMIT_MAX;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, SHELL_BASE_H, SHELL_BASE_W, ShellScale};
use crate::ui::shell::page::{self, PageCue, PageEvent};

use super::SkirmishShellLayout;

/// The label of the box's title line.
pub const TITLE_LABEL: &str = "VERA:Superweapons";

/// The box's status help.
pub const HELP: &str = "VERA:SuperweaponsHelp";

/// The button that returns to Game Options, keeping what the page set.
pub const BACK_LABEL: &str = "VERA:SuperweaponsBack";

/// The button that takes every superweapon back to the global limit.
pub const RESET_LABEL: &str = "VERA:SuperweaponsReset";

/// What a row at 0 reads, as the Game Options' slider reads its own left end.
pub const OFF_LABEL: &str = "VERA:SuperweaponLimitOff";

/// One superweapon the rules carry and the most of it the page allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuperweaponRow {
    /// The name the rules read, as `SuperWeapon=` writes it.
    pub name: String,
    /// 0 keeps it out of the game; otherwise it is the most of it a house
    /// may hold.
    pub limit: u8,
}

/// The page's rows, in rules order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuperweaponPage {
    rows: Vec<SuperweaponRow>,
}

impl SuperweaponPage {
    /// The page over `names`, showing each superweapon's saved limit and 1
    /// for one the page has never seen: retail's superweapon buildings are
    /// limited to one each, so a row starts where the rules leave it.
    pub fn new(names: &[String], saved: &BTreeMap<String, u8>) -> Self {
        let rows = names
            .iter()
            .map(|name| SuperweaponRow {
                name: name.clone(),
                limit: saved.get(name).copied().unwrap_or(1),
            })
            .collect();
        Self { rows }
    }

    pub fn rows(&self) -> &[SuperweaponRow] {
        &self.rows
    }

    /// What the page would save: each row's value, by name.
    pub fn values(&self) -> BTreeMap<String, u8> {
        self.rows
            .iter()
            .map(|row| (row.name.clone(), row.limit))
            .collect()
    }

    /// Sets row `index` to `limit` as the page admits it, and reports whether
    /// that changed the page.
    pub fn set(&mut self, index: usize, limit: i32) -> bool {
        let limit = limit.clamp(0, i32::from(SUPERWEAPON_LIMIT_MAX)) as u8;
        let Some(row) = self.rows.get_mut(index) else {
            return false;
        };
        std::mem::replace(&mut row.limit, limit) != limit
    }

    /// Moves row `index` by `delta` within 0 to [`SUPERWEAPON_LIMIT_MAX`].
    pub fn step(&mut self, index: usize, delta: i32) -> bool {
        let Some(row) = self.rows.get(index) else {
            return false;
        };
        self.set(index, i32::from(row.limit) + delta)
    }

    /// Takes every row back to the global limit, which the page shows as no
    /// entry at all.
    pub fn reset(&mut self) -> bool {
        let had_rows = !self.rows.is_empty();
        self.rows.clear();
        had_rows
    }

    /// What row `index`'s value reads: the number, or Off at 0.
    pub fn value_text(&self, index: usize) -> String {
        match self.rows.get(index) {
            Some(row) if row.limit == 0 => crate::i18n::tr(OFF_LABEL),
            Some(row) => row.limit.to_string(),
            None => String::new(),
        }
    }
}

/// The box's dialog resource, next to Game Options' own.
pub const DIALOG: DialogResourceId = DialogResourceId(0x7104);

/// The rows the box builds; a rules set with more superweapons shows the
/// first this many.
pub const MAX_ROWS: usize = 10;

const TITLE_ID: i32 = 1;
const BACK_ID: i32 = 2;
const RESET_ID: i32 = 3;

/// A row's name static.
const fn row_label_id(index: usize) -> i32 {
    10 + (index as i32) * 2
}

/// A row's slider.
const fn row_slider_id(index: usize) -> i32 {
    11 + (index as i32) * 2
}

/// Which row `id` belongs to, when it is a row's slider.
fn row_of_slider(id: i32) -> Option<usize> {
    let index = (id - row_slider_id(0)) / 2;
    (0..MAX_ROWS as i32)
        .contains(&index)
        .then_some(index as usize)
        .filter(|index| row_slider_id(*index) == id)
}

/// The open box: the page it edits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuperweaponBox {
    pub page: SuperweaponPage,
}

impl SuperweaponBox {
    pub fn new(page: SuperweaponPage) -> Self {
        Self { page }
    }
}

/// The box's rects on screen, in the page's mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuperweaponLayout {
    pub dialog: RectPx,
    pub title: RectPx,
    pub labels: [RectPx; MAX_ROWS],
    pub sliders: [RectPx; MAX_ROWS],
    pub back: RectPx,
    pub reset: RectPx,
    pub scale: ShellScale,
}

impl SuperweaponLayout {
    pub fn over(page: &SkirmishShellLayout) -> Self {
        let scale = page.content_scale();
        let menu = if scale.is_unscaled() {
            crate::ui::shell::modal::menu_box(page.screen.w, page.screen.h)
                .translate(page.screen.x, page.screen.y)
        } else {
            crate::ui::shell::modal::menu_box(SHELL_BASE_W, SHELL_BASE_H)
        };
        let popup =
            |x: i32, y: i32, w: i32, h: i32| scale.scale_rect(RectPx::new(menu.x + x, menu.y + y, w, h));
        let mut labels = [popup(0, 0, 0, 0); MAX_ROWS];
        let mut sliders = [popup(0, 0, 0, 0); MAX_ROWS];
        for index in 0..MAX_ROWS {
            let y = 46 + 20 * index as i32;
            labels[index] = popup(24, y, 200, 17);
            sliders[index] = popup(230, y - 2, 129, 21);
        }
        Self {
            dialog: popup(0, 0, menu.w, menu.h),
            title: popup(24, 16, 300, 20),
            labels,
            sliders,
            back: popup(150, 300, 124, 24),
            reset: popup(24, 300, 110, 24),
            scale,
        }
    }
}

/// The box's widgets, pushed over the page when they are not on top, on
/// `layout` and showing `open`; their root.
pub fn sync(
    controller: &mut DialogController,
    open: &SuperweaponBox,
    layout: &SuperweaponLayout,
) -> Option<NodeId> {
    if controller.top_id() != Some(DIALOG) {
        controller.push(DIALOG);
    }
    controller.set_scale(layout.scale);
    let root = controller.root_in(DIALOG)?;
    let gui = controller.gui_mut();
    page::ensure_built(gui, root, || {
        let title = NodeSpec::new(NodeKind::Text)
            .id(TITLE_ID)
            .tooltip(HELP)
            .with(Prop::Align, Value::Int(0))
            .with(Prop::Text, Value::Text(crate::i18n::tr(TITLE_LABEL)));
        let mut children = vec![title];
        for index in 0..MAX_ROWS {
            children.push(
                NodeSpec::new(NodeKind::Text)
                    .id(row_label_id(index))
                    .with(Prop::Align, Value::Int(0))
                    .with(Prop::Text, Value::Text(String::new())),
            );
            children.push(
                NodeSpec::new(NodeKind::Trackbar)
                    .id(row_slider_id(index))
                    .with(Prop::Min, Value::Int(0))
                    .with(Prop::Max, Value::Int(i32::from(SUPERWEAPON_LIMIT_MAX)))
                    .with(Prop::Step, Value::Int(1))
                    .with(Prop::Text, Value::Text(String::new())),
            );
        }
        children.push(
            NodeSpec::new(NodeKind::Button)
                .id(BACK_ID)
                .with(Prop::Default, Value::Bool(true))
                .with(Prop::Cancel, Value::Bool(true))
                .with(Prop::Text, Value::Text(crate::i18n::tr(BACK_LABEL))),
        );
        children.push(
            NodeSpec::new(NodeKind::Button)
                .id(RESET_ID)
                .with(Prop::Text, Value::Text(crate::i18n::tr(RESET_LABEL))),
        );
        NodeSpec::new(NodeKind::Dialog).children(children)
    });
    page::sync_rects(gui, root, |id| {
        let id = i32::from(id);
        if id == TITLE_ID {
            return Some(layout.title);
        }
        if id == BACK_ID {
            return Some(layout.back);
        }
        if id == RESET_ID {
            return Some(layout.reset);
        }
        for index in 0..MAX_ROWS {
            if id == row_label_id(index) {
                return Some(layout.labels[index]);
            }
            if id == row_slider_id(index) {
                return Some(layout.sliders[index]);
            }
        }
        None
    });
    let rows = open.page.rows();
    for index in 0..MAX_ROWS {
        let label = rows.get(index).map(|row| row.name.clone()).unwrap_or_default();
        page::set(gui, root, row_label_id(index) as u16, Prop::Text, Value::Text(label));
        let slider = rows.get(index).map(|row| i32::from(row.limit)).unwrap_or(0);
        page::set(gui, root, row_slider_id(index) as u16, Prop::Pos, Value::Int(slider));
        page::set(
            gui,
            root,
            row_slider_id(index) as u16,
            Prop::Text,
            Value::Text(open.page.value_text(index)),
        );
    }
    Some(root)
}

/// The pointer over the open box: its cues and whether Back came up over its
/// own press, which closes the box keeping what the page set.
pub fn pointer(
    controller: &mut DialogController,
    state: &mut crate::ui::skirmish_shell::SkirmishShellState,
    layout: &SuperweaponLayout,
    at: crate::ui::skirmish_shell::page::Pointer,
    x: i32,
    y: i32,
) -> (Vec<PageCue>, bool) {
    let (mut cues, mut close) = (Vec::new(), false);
    let Some(open) = state.superweapons.as_mut() else {
        return (cues, close);
    };
    if sync(controller, open, layout).is_none() {
        return (cues, close);
    }
    for event in crate::ui::skirmish_shell::page::route(controller, at, x, y) {
        match event {
            PageEvent::Cue(cue) => cues.push(cue),
            PageEvent::Slid {
                id,
                value,
                final_: false,
            } => {
                if let Some(index) = row_of_slider(i32::from(id))
                    && open.page.set(index, value)
                {
                    cues.push(PageCue::ListClick);
                }
            }
            PageEvent::Activated(id) if i32::from(id) == BACK_ID => close = true,
            PageEvent::Activated(id) if i32::from(id) == RESET_ID => {
                if open.page.reset() {
                    cues.push(PageCue::ListClick);
                }
            }
            _ => {}
        }
    }
    (cues, close)
}

/// A key over the open box: Back on Enter or Escape, as Game Options closes.
pub fn key(
    controller: &mut DialogController,
    state: &mut crate::ui::skirmish_shell::SkirmishShellState,
    layout: &SuperweaponLayout,
    key: vera20k_gui::Key,
) -> bool {
    let Some(open) = state.superweapons.as_ref() else {
        return false;
    };
    if sync(controller, open, layout).is_none() {
        return false;
    }
    controller.on_input(vera20k_gui::InputEvent::Key(key));
    let raw = controller.drain_events();
    page::page_events(controller.gui(), raw)
        .contains(&PageEvent::Activated(BACK_ID as u16))
}

/// The row the pointer is over, for its status help.
pub fn hovered_row(gui: &vera20k_gui::Gui) -> Option<usize> {
    row_of_slider(i32::from(gui.id_of(gui.hovered()?)?))
}
#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        ["NukeSpecial", "IronCurtainSpecial"].map(String::from).to_vec()
    }

    #[test]
    fn rows_start_at_one_unless_the_profile_saves_another() {
        let mut saved = BTreeMap::new();
        saved.insert("IronCurtainSpecial".to_string(), 0u8);
        let page = SuperweaponPage::new(&names(), &saved);
        assert_eq!(
            page.rows(),
            [
                SuperweaponRow {
                    name: "NukeSpecial".into(),
                    limit: 1
                },
                SuperweaponRow {
                    name: "IronCurtainSpecial".into(),
                    limit: 0
                },
            ]
        );
        assert_eq!(page.values().get("IronCurtainSpecial"), Some(&0));
    }

    #[test]
    fn a_row_stays_within_zero_and_the_limit_and_zero_reads_off() {
        let mut page = SuperweaponPage::new(&names(), &BTreeMap::new());
        assert!(page.set(0, 4));
        assert!(!page.set(0, 4));
        assert!(page.step(0, -9));
        assert_eq!(page.rows()[0].limit, 0);
        assert_eq!(page.value_text(0), crate::i18n::tr(OFF_LABEL));
        assert!(page.step(1, 99));
        assert_eq!(page.rows()[1].limit, SUPERWEAPON_LIMIT_MAX);
        assert!(!page.step(7, 1));
    }

    #[test]
    fn reset_leaves_the_page_empty_so_every_superweapon_follows_the_slider() {
        let mut page = SuperweaponPage::new(&names(), &BTreeMap::new());
        assert!(page.reset());
        assert!(page.rows().is_empty());
        assert!(page.values().is_empty());
        assert!(!page.reset());
    }
    #[test]
    fn back_closes_the_page_and_reset_takes_every_row_back() {
        use crate::ui::skirmish_shell::SkirmishShellState;
        use crate::ui::skirmish_shell::page::Pointer;

        let layout = SuperweaponLayout::over(&crate::ui::skirmish_shell::compute_layout(800, 600));
        let names = ["NukeSpecial".to_string(), "IronCurtainSpecial".to_string()];
        let page = SuperweaponPage::new(&names, &BTreeMap::new());
        let mut state = SkirmishShellState {
            superweapons: Some(SuperweaponBox::new(page)),
            ..Default::default()
        };
        let mut controller = DialogController::default();
        let at = |state: &mut SkirmishShellState, controller: &mut DialogController, place: Pointer, x: i32, y: i32| {
            pointer(controller, state, &layout, place, x, y)
        };
        let centre = |rect: RectPx| (rect.x + rect.w / 2, rect.y + rect.h / 2);
        let (rx, ry) = centre(layout.reset);
        at(&mut state, &mut controller, Pointer::Move, rx, ry);
        at(&mut state, &mut controller, Pointer::Down, rx, ry);
        at(&mut state, &mut controller, Pointer::Up, rx, ry);
        assert!(state.superweapons.as_ref().unwrap().page.rows().is_empty());
        let (bx, by) = centre(layout.back);
        at(&mut state, &mut controller, Pointer::Move, bx, by);
        at(&mut state, &mut controller, Pointer::Down, bx, by);
        let (_, close) = at(&mut state, &mut controller, Pointer::Up, bx, by);
        assert!(close, "Back closes the page");
    }
}