//! VERA's Superweapons page: the second level under the skirmish Game
//! Options, where each superweapon the rules carry takes its own build limit,
//! 0 keeping it out of the game.
//!
//! The rows are the superweapons the rules define, named by the
//! `SuperWeapon=`/`SuperWeapon2=` entries buildings give, so a mod's own supers
//! show up without a table here. A row the page never touched follows the Game
//! Options' Superweapon Limit and saves no entry of its own, which is what
//! keeps this page an override rather than a second global setting.

use std::borrow::Cow;
use std::collections::BTreeMap;

use vera20k_gui::{NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::rules::personal_rules::SUPERWEAPON_LIMIT_MAX;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, SHELL_BASE_H, SHELL_BASE_W, ShellScale};
use crate::ui::shell::page::{self, PageCue, PageEvent};

use super::SkirmishShellLayout;
use super::game_options::superweapon_limit_text;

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

/// One superweapon the rules carry, its label and the most of it the page
/// allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuperweaponRow {
    /// The name the rules read, as `SuperWeapon=` writes it.
    pub name: String,
    /// The row's caption: the superweapon's `UIName=` text when it has one.
    pub label: String,
    /// `None` follows the Game Options' Superweapon Limit and saves nothing;
    /// `Some(0)` keeps the superweapon out of the game.
    pub limit: Option<u8>,
}

/// The page's rows, in rules order, and the global limit an unset row follows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuperweaponPage {
    rows: Vec<SuperweaponRow>,
    followed: u8,
}

impl SuperweaponPage {
    /// The page over `entries` (`(name, label)` in rules order), showing each
    /// superweapon's saved limit and nothing for one the profile never set, so
    /// that row keeps following `followed`.
    pub fn new(entries: &[(String, String)], saved: &BTreeMap<String, u8>, followed: u8) -> Self {
        let rows = entries
            .iter()
            .map(|(name, label)| SuperweaponRow {
                name: name.clone(),
                label: label.clone(),
                limit: saved.get(name).copied(),
            })
            .collect();
        Self { rows, followed }
    }

    pub fn rows(&self) -> &[SuperweaponRow] {
        &self.rows
    }

    /// What the page saves: only the rows it set, by name, so an untouched
    /// superweapon keeps following the Game Options' Superweapon Limit.
    pub fn values(&self) -> BTreeMap<String, u8> {
        self.rows
            .iter()
            .filter_map(|row| row.limit.map(|limit| (row.name.clone(), limit)))
            .collect()
    }

    /// The value row `index` holds, `None` while it follows the global limit.
    pub fn row_value(&self, index: usize) -> Option<u8> {
        self.rows.get(index).and_then(|row| row.limit)
    }

    /// The slider's position for row `index`: its own value, or the global
    /// limit's slider position while the row follows it.
    pub fn slider_value(&self, index: usize) -> i32 {
        match self.rows.get(index).and_then(|row| row.limit) {
            Some(limit) => i32::from(limit),
            None => i32::from(self.followed.max(1)),
        }
    }

    /// Sets row `index` to `limit` as the page admits it, and reports whether
    /// that changed the page.
    pub fn set(&mut self, index: usize, limit: i32) -> bool {
        let limit = limit.clamp(0, i32::from(SUPERWEAPON_LIMIT_MAX)) as u8;
        let Some(row) = self.rows.get_mut(index) else {
            return false;
        };
        std::mem::replace(&mut row.limit, Some(limit)) != Some(limit)
    }


    /// Takes every row back to following the Game Options' Superweapon Limit,
    /// the rows staying on the page, and reports whether anything changed.
    pub fn reset(&mut self) -> bool {
        let mut changed = false;
        for row in &mut self.rows {
            changed |= row.limit.take().is_some();
        }
        changed
    }

    /// The global limit an unset row follows.
    pub fn followed(&self) -> u8 {
        self.followed
    }

    /// Updates the global limit that unset rows follow.
    pub fn set_followed(&mut self, followed: u8) {
        self.followed = followed;
    }

    /// What row `index`'s value reads: its number, `off` at 0, and `followed`
    /// for a row the page never touched. Both texts are passed in because a
    /// sync reads the whole page and the catalogue lookups are per frame, not
    /// per row.
    pub fn text_for<'a>(&'a self, index: usize, off: &'a str, followed: &'a str) -> Cow<'a, str> {
        match self.rows.get(index) {
            Some(row) => match row.limit {
                Some(0) => Cow::Borrowed(off),
                Some(limit) => Cow::Owned(limit.to_string()),
                None => Cow::Borrowed(followed),
            },
            None => Cow::Borrowed(""),
        }
    }

    /// [`Self::text_for`] with the page's own catalogue lookups, for a caller
    /// that reads one row rather than the whole page.
    pub fn value_text(&self, index: usize) -> String {
        let off = crate::i18n::tr(OFF_LABEL);
        let followed = superweapon_limit_text(self.followed);
        self.text_for(index, &off, &followed).into_owned()
    }
}

/// The box's dialog resource, next to Game Options' own.
pub const DIALOG: DialogResourceId = DialogResourceId(0x7104);

/// The rows the box builds; a rules set with more superweapons shows the first
/// this many, and the rest keep following the global limit.
pub const MAX_ROWS: usize = 10;

const TITLE_ID: i32 = 1;
const BACK_ID: i32 = 2;
const RESET_ID: i32 = 3;

/// A row's caption.
const fn row_label_id(index: usize) -> i32 {
    10 + (index as i32) * 2
}

/// A row's slider.
const fn row_slider_id(index: usize) -> i32 {
    11 + (index as i32) * 2
}

/// Which row `id` belongs to, when it is a row's caption.
pub fn row_of_label(id: i32) -> Option<usize> {
    let index = (id - row_label_id(0)) / 2;
    (0..MAX_ROWS as i32)
        .contains(&index)
        .then_some(index as usize)
        .filter(|index| row_label_id(*index) == id)
}

/// Which row `id` belongs to, when it is a row's slider.
fn row_of_slider(id: i32) -> Option<usize> {
    let index = (id - row_slider_id(0)) / 2;
    (0..MAX_ROWS as i32)
        .contains(&index)
        .then_some(index as usize)
        .filter(|index| row_slider_id(*index) == id)
}

/// The open box: the page it edits. The page stays private so the shell state
/// holds an owner rather than an open slot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuperweaponBox {
    page: SuperweaponPage,
}

impl SuperweaponBox {
    pub fn new(page: SuperweaponPage) -> Self {
        Self { page }
    }

    /// The page the box edits.
    pub fn page(&self) -> &SuperweaponPage {
        &self.page
    }

    /// The page, for the pointer and the key handlers that set rows.
    pub fn page_mut(&mut self) -> &mut SuperweaponPage {
        &mut self.page
    }
}

/// The box's rects on screen, in the page's mapping. `hidden` is the empty
/// rect a row the rules do not reach takes, so it draws and hits nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuperweaponLayout {
    pub dialog: RectPx,
    pub title: RectPx,
    pub labels: [RectPx; MAX_ROWS],
    pub sliders: [RectPx; MAX_ROWS],
    pub hidden: RectPx,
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
        let popup = |x: i32, y: i32, w: i32, h: i32| {
            scale.scale_rect(RectPx::new(menu.x + x, menu.y + y, w, h))
        };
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
            hidden: popup(0, 0, 0, 0),
            back: popup(276, 292, 124, 24),
            reset: popup(24, 292, 110, 24),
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
    let rows = open.page().rows();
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
            let shown = index < rows.len();
            if id == row_label_id(index) {
                return shown.then_some(layout.labels[index]);
            }
            if id == row_slider_id(index) {
                return shown.then_some(layout.sliders[index]);
            }
        }
        None
    });
    // A sync runs on every pointer move: the two catalogue lookups happen once
    // here, text goes through the setter that allocates only on a change, and
    // the slider position is written only while it differs.
    let off = crate::i18n::tr(OFF_LABEL);
    let followed = superweapon_limit_text(open.page().followed());
    for index in 0..MAX_ROWS {
        let label = rows.get(index).map_or("", |row| row.label.as_str());
        page::set_text(gui, root, row_label_id(index) as u16, Prop::Text, label);
        let slider = row_slider_id(index) as u16;
        if let Some(node) = gui.find_id(root, i32::from(slider)) {
            page::set_if_changed(gui, node, Prop::Pos, Value::Int(open.page().slider_value(index)));
        }
        let text = open.page().text_for(index, &off, &followed);
        page::set_text(gui, root, slider, Prop::Text, &text);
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
    let Some(open) = state.superweapons_mut() else {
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
                    && open.page_mut().set(index, value)
                {
                    cues.push(PageCue::ListClick);
                }
            }
            PageEvent::Activated(id) if i32::from(id) == BACK_ID => close = true,
            PageEvent::Activated(id) if i32::from(id) == RESET_ID => {
                if open.page_mut().reset() {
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
    let Some(open) = state.superweapons() else {
        return false;
    };
    if sync(controller, open, layout).is_none() {
        return false;
    }
    controller.on_input(vera20k_gui::InputEvent::Key(key));
    let raw = controller.drain_events();
    page::page_events(controller.gui(), raw).contains(&PageEvent::Activated(BACK_ID as u16))
}


#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn entries() -> Vec<(String, String)> {
        [
            ("NukeSpecial", "Nuclear Missile"),
            ("IronCurtainSpecial", "Iron Curtain"),
        ]
        .map(|(name, label)| (name.to_string(), label.to_string()))
        .to_vec()
    }

    #[test]
    fn an_unset_row_follows_the_global_limit_and_saves_nothing() {
        let mut saved = BTreeMap::new();
        saved.insert("IronCurtainSpecial".to_string(), 0u8);
        let page = SuperweaponPage::new(&entries(), &saved, 4);
        assert_eq!(page.row_value(0), None);
        assert_eq!(page.row_value(1), Some(0));
        assert_eq!(page.slider_value(0), 4, "the global limit's position");
        assert_eq!(page.value_text(0), superweapon_limit_text(4));
        assert_eq!(
            page.values(),
            [("IronCurtainSpecial".to_string(), 0u8)].into_iter().collect()
        );
    }

    #[test]
    fn a_row_stays_within_zero_and_the_limit_and_zero_reads_off() {
        let mut page = SuperweaponPage::new(&entries(), &BTreeMap::new(), 0);
        assert!(page.set(0, 4));
        assert!(!page.set(0, 4));
        assert!(page.set(0, 0));
        assert_eq!(page.row_value(0), Some(0));
        assert_eq!(page.value_text(0), crate::i18n::tr(OFF_LABEL));
        assert!(page.set(1, SUPERWEAPON_LIMIT_MAX as i32 + 99));
        assert_eq!(page.row_value(1), Some(SUPERWEAPON_LIMIT_MAX));
        assert!(!page.set(7, 1));
    }

    #[test]
    fn reset_keeps_the_rows_and_returns_them_to_the_global_limit() {
        let mut page = SuperweaponPage::new(&entries(), &BTreeMap::new(), 3);
        page.set(0, 5);
        page.set(1, 0);
        assert_eq!(page.values().len(), 2);
        assert!(page.reset());
        assert_eq!(page.rows().len(), 2, "Reset keeps the rows on the page");
        assert!(page.values().is_empty());
        assert_eq!(page.value_text(0), superweapon_limit_text(3));
        assert!(!page.reset(), "a second Reset changes nothing");
    }

    #[test]
    fn back_closes_the_page_and_reset_takes_every_row_back() {
        use crate::ui::skirmish_shell::SkirmishShellState;
        use crate::ui::skirmish_shell::page::Pointer;

        let layout = SuperweaponLayout::over(&crate::ui::skirmish_shell::compute_layout(800, 600));
        let mut page = SuperweaponPage::new(&entries(), &BTreeMap::new(), 2);
        page.set(0, 6);
        let mut state = SkirmishShellState::default();
        state.set_superweapons(Some(SuperweaponBox::new(page)));
        let mut controller = DialogController::default();
        let at = |state: &mut SkirmishShellState,
                  controller: &mut DialogController,
                  place: Pointer,
                  x: i32,
                  y: i32| { pointer(controller, state, &layout, place, x, y) };
        let centre = |rect: RectPx| (rect.x + rect.w / 2, rect.y + rect.h / 2);
        let (rx, ry) = centre(layout.reset);
        at(&mut state, &mut controller, Pointer::Move, rx, ry);
        at(&mut state, &mut controller, Pointer::Down, rx, ry);
        at(&mut state, &mut controller, Pointer::Up, rx, ry);
        let open = state.superweapons().unwrap();
        assert_eq!(open.page().rows().len(), 2);
        assert!(open.page().values().is_empty());
        let (bx, by) = centre(layout.back);
        at(&mut state, &mut controller, Pointer::Move, bx, by);
        at(&mut state, &mut controller, Pointer::Down, bx, by);
        let (_, close) = at(&mut state, &mut controller, Pointer::Up, bx, by);
        assert!(close, "Back closes the page");

        // Unused rows beyond `rows.len()` stay hidden (`Prop::Visible == false`)
        // so their slider value plaques never render at the top-left corner.
        let root = controller.root_in(DIALOG).unwrap();
        let gui = controller.gui();
        for unused in 2..MAX_ROWS {
            for hidden_id in [row_label_id(unused), row_slider_id(unused)] {
                let node = gui.find_id(root, hidden_id).unwrap();
                assert_eq!(gui.get(node, Prop::Visible).unwrap(), Some(&Value::Bool(false)));
            }
        }
    }
}