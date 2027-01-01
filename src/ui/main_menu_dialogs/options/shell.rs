//! Physical-pixel layout and input for launcher resource 0xD5.
//!
//! Retail RT_DIALOG/0xD5/1033 provides the DLU rectangles; common setup
//! 0x00608CD0/0x00609730 anchors the rail, and 0x0060B950 adjusts its title.
//! The right-hand column picks a category; its page lays the settings table's
//! rows out in one column at the places retail's first band uses. Each laid-out
//! control is a node of a `vera20k-gui` tree, which owns its hit tests,
//! captures, hover and the open list; the host paints the tree with the
//! shared widget painter. The values stay the retained `OptionsDialogState`'s.

use super::{
    Category, HAS_CHECK_FOR_UPDATES, HAS_MODS, HAS_SET_WINDOW_SIZE, LauncherButton,
    LauncherCheckboxId, LauncherComboId, LauncherOptionsEvent, LauncherParentResult,
    LauncherTrackbarId, OptionsDialogState, Setting, SidebarSize, Zoom,
};
use std::borrow::Cow;

use vera20k_gui::{
    DialogKind, Gui, InputEvent, MouseButton, NodeId, NodeKind, NodeSpec, Prop, Value,
};

use crate::i18n::tr;
use crate::util::play_profiles::{BattleElement, MenuPlan, OptionsControlKey, SystemElement};
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::geom::{
    RectPx, ShellScale, center_offset, child_window, dlu_rect, right_panel_rects,
};
use crate::ui::shell::in_game_shell;
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageSpec};
use crate::ui::shell::modal::{FOOTER_TEMPLATE, template_on};
use crate::ui::shell::page::{self, PageCue, PageEvent};
use crate::ui::shell::pause_menu::PauseMenuTemplate;
use crate::ui::skirmish_shell::COMBO_FACE_H;

mod launcher_pages;

/// Something on a page, as the node standing for it in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Label(PageLabel),
    Setting(Setting),
    Button(LauncherButton),
}

/// A caption the page paints, by what it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageLabel {
    /// The category's name, in a retail band heading's place.
    Heading,
    Section(Category),
    /// A short explanation of the active set of menus.
    ProfileDescription,
    /// A list's or slider's caption, over its face or track.
    Caption(Setting),
    /// One of VERA's translation keys.
    Localized(&'static str),
    /// The step a plaque-less slider stands at, right-aligned over the
    /// track's end as retail prints Visual Details'.
    Step(LauncherTrackbarId),
    /// Static `GUI:Blank` at the status line's template place.
    Blank,
}

/// The page's controls on a `vera20k-gui` tree, which owns their values on
/// screen, hit tests, the press and capture of buttons and sliders, hover
/// and the open list. A node's `Prop::Id` is its index in `built`; a layout
/// that lists other controls (a page switch) builds the tree again.
pub(super) struct ShellGui {
    gui: Gui,
    /// The nodes' parent, which the host paints from.
    panel: NodeId,
    built: Vec<(Control, NodeId)>,
    /// Status help last written by a dialog hit test (`0x00622CCB`).
    status_help: Option<String>,
    /// The tree's UI clock starts here.
    epoch: crate::util::time::Instant,
}

impl Default for ShellGui {
    fn default() -> Self {
        let mut gui = Gui::new(256);
        let root = gui.create(NodeKind::Dialog, None).expect("an empty tree");
        let panel = gui.create(NodeKind::Panel, Some(root)).expect("budget");
        gui.push_dialog(root, DialogKind::Page)
            .expect("a Dialog root");
        Self {
            gui,
            panel,
            built: Vec::new(),
            status_help: None,
            epoch: crate::util::time::Instant::now(),
        }
    }
}

impl std::fmt::Debug for ShellGui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellGui")
            .field("controls", &self.built.len())
            .field("status_help", &self.status_help)
            .finish()
    }
}

impl ShellGui {
    /// One input for the tree, on its clock.
    fn input(&mut self, event: InputEvent) {
        let now = crate::util::time::Instant::now().saturating_duration_since(self.epoch);
        self.gui.input(event, now.as_millis() as u64);
    }

    /// The control whose node has id `id`.
    fn control(&self, id: u16) -> Option<Control> {
        self.built.get(usize::from(id)).map(|(control, _)| *control)
    }

    fn control_of(&self, node: NodeId) -> Option<Control> {
        self.control(u16::try_from(self.gui.id_of(node)?).ok()?)
    }

    /// The slider holding the mouse since a press on it.
    fn held_slider(&self) -> Option<LauncherTrackbarId> {
        match self.gui.pressed().and_then(|node| self.control_of(node)) {
            Some(Control::Setting(Setting::Slider(id))) => Some(id),
            _ => None,
        }
    }

    /// Drops every control, and with them a held slider or button and an
    /// open list; the status help stays.
    pub(super) fn clear(&mut self) {
        for (_, node) in self.built.drain(..) {
            let _ = self.gui.remove(node);
        }
    }

    /// Make the tree hold `wanted`, in order, each node with its spec's
    /// props. Nodes that stay keep their hover and capture.
    fn sync(&mut self, wanted: Vec<(Control, NodeSpec)>, scale: ShellScale) {
        let same = wanted
            .iter()
            .map(|(control, _)| control)
            .eq(self.built.iter().map(|(control, _)| control));
        if !same {
            self.clear();
            for (id, (control, spec)) in wanted.iter().enumerate() {
                let node = self
                    .gui
                    .create(spec.kind, Some(self.panel))
                    .expect("a page stays far below the node budget");
                let _ = self.gui.set(node, Prop::Id, Value::Int(id as i32));
                self.built.push((*control, node));
            }
        }
        for ((_, node), (_, spec)) in self.built.iter().zip(wanted) {
            for (prop, value) in spec.props {
                let _ = self.gui.set(*node, prop, value);
            }
        }
        if let Some(dialog) = self.gui.top_dialog() {
            self.gui.set_dialog_scale(dialog, scale);
        }
    }
}

pub const KEYBOARD_BUTTON: u16 = 0x05CE;
pub const MAIN_MENU_BUTTON: u16 = 0x0686;
/// VERA's category buttons under Keyboard, in [`Category::ALL`]'s order. Not
/// retail controls: the ids only name their rects in the page layout.
const CATEGORY_BUTTONS: [u16; 6] = [0x7FF0, 0x7FF1, 0x7FF2, 0x7FF3, 0x7FF4, 0x7FF5];
const _: () = assert!(CATEGORY_BUTTONS.len() == Category::ALL.len());
/// VERA's Mods button, on the tile between the last category and Main Menu.
const MODS_BUTTON: u16 = 0x7FF6;

/// A category's button: the stacked tops go on 27 DLUs at a time from
/// Keyboard's, as the family pages' do, so each lands on the next tile.
/// Its caption is the category's name and its help [`Category::help`].
const fn category_button(index: usize) -> MenuPageButtonSpec {
    MenuPageButtonSpec::new(CATEGORY_BUTTONS[index], 149 + 27 * index as i32, "", "")
}

/// The column above Main Menu, Mods last.
const COLUMN: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(
        KEYBOARD_BUTTON,
        122,
        "GUI:Keyboard",
        "STT:MainOptButtonKeyboard",
    ),
    category_button(0),
    category_button(1),
    category_button(2),
    category_button(3),
    category_button(4),
    category_button(5),
    MenuPageButtonSpec::new(MODS_BUTTON, 149 + 27 * 6, "", ""),
];

/// `0xD5` as a family page (Session `+0x30D8` clear at the main menu): the
/// right-panel column is Keyboard and Network (`0x006092CB`), then Main Menu
/// (`0x0060982C`); the heading and status line sit at the family places.
/// VERA leaves Network (`0x5CD`) out: it opens the IPX settings page `0xD7`,
/// and VERA's LAN runs on IPv4 UDP. VERA's category buttons take the six
/// tiles under Keyboard, and VERA's Mods the one after them, where the build
/// has mods ([`HAS_MODS`]). Button captions come from the dialog's own labels.
pub const OPTIONS_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DialogResourceId(0x00D5),
    title_key: "GUI:OptionsMenu",
    stacked: if HAS_MODS {
        COLUMN
    } else {
        COLUMN.split_at(COLUMN.len() - 1).0
    },
    back: MenuPageButtonSpec::new(
        MAIN_MENU_BUTTON,
        346,
        "GUI:MainMenu",
        "STT:MainOptButtonBack",
    )
    .returning(0x05CB),
};

/// Whether the `Mods` button appears above `Main Menu` on `LauncherMain`:
/// with every setting shown, or when a mod is installed or active.
pub const fn show_mods_button(plan: MenuPlan, has_mods: bool) -> bool {
    HAS_MODS && (plan.is_full() || has_mods)
}

/// The launcher page's slide column: its top buttons, and whether a button
/// stands on the tile above Back. None for a page the launcher reaches only
/// through the older column.
pub fn launcher_slide_column(category: Category) -> Option<(u32, bool)> {
    launcher_slide_column_for(category, MenuPlan::standard(), true)
}

/// Same as [`launcher_slide_column`], reflecting the active [`MenuPlan`]'s
/// visible right-rail subpages (Keyboard, optional Profiles and settings pages)
/// and whether `Mods` stands above `Main Menu`.
pub fn launcher_slide_column_for(
    category: Category,
    plan: MenuPlan,
    has_mods: bool,
) -> Option<(u32, bool)> {
    match category {
        Category::LauncherMain => Some((
            1 + u32::from(plan.shows_profiles()) + plan.optional_options_subpage_count(),
            show_mods_button(plan, has_mods),
        )),
        Category::Enhancements
        | Category::Experimental
        | Category::Extensions
        | Category::General => Some((0, false)),
        _ => None,
    }
}

/// Whether `category` is reachable from Main Menu → Options under `plan`.
pub const fn launcher_category_visible(category: Category, plan: MenuPlan) -> bool {
    match category {
        Category::Enhancements => plan.shows_option(OptionsControlKey::EnhancementsPage),
        Category::Experimental => plan.shows_option(OptionsControlKey::ExperimentalPage),
        Category::Extensions => plan.shows_option(OptionsControlKey::ExtensionsPage),
        Category::General => plan.shows_general_page(),
        _ => true,
    }
}

/// Whether the retail panel at this window size has a tile for every column
/// button above Main Menu's. 640x480's six tiles hold five, too few for the
/// column, so `0xD5` takes the fitted 800x600 page there instead: not native,
/// and the only size whose Options art is scaled while the other pages keep
/// the 640-wide set.
pub fn retail_column_fits(width: i32, height: i32) -> bool {
    right_panel_rects(width, height).tile_count > OPTIONS_PAGE.stacked.len() as i32
}

// A page in DLUs: the category's name in the first retail band heading's
// place (`GUI:DisplayOptions` at 20,18), then one column of rows from the
// Visual Details caption's place (89,38). Boxes keep the UI Options boxes' x
// and 15-DLU pitch. A slider's track sits 15 DLUs under its caption, as
// Visual Details' does, and the next row starts 9 DLUs under the track: at
// 640x480's 0.8 fit, 8 puts a stacked slider's edge where it maps back a
// pixel off, and that slider loses its frame art. A list's face hangs 16 px
// under its caption's top, as VERA's lists did on main's page, and the next
// row starts 4 px under the face.
const HEADING: (i32, i32) = (20, 18);
const ROW_X: i32 = 89;
const BOX_X: i32 = 93;
const FIRST_ROW: i32 = 38;
const BOX_PITCH: i32 = 15;
const SLIDER_PITCH: i32 = 37;
const LIST_PITCH: i32 = 27;
/// A box's width. Retail's are 130 DLUs, where VERA's longer captions, such as
/// "High refresh rate in battle", wrap, and a caption that wraps loses its second
/// line to the 10-DLU height.
const BOX_W: i32 = 160;
/// Width of the retail resolution list's face in the chrome atlas.
const OPTIONS_COMBO_W: i32 = 180;
const ESC_MENU_ROW_PITCH: i32 = 40;
const ESC_MENU_COLUMN_GAP: i32 = 18;
/// Retail's status help for the in-game Game Options Keyboard button, which
/// the in-game menu shows for its own (`app::input::pause_menu`).
pub const IN_GAME_KEYBOARD_HELP: &str = "STT:IGGameOptButtonKeyboard";
/// What a greyed control says on the in-game menu: a setting the next game
/// starts with ([`LauncherTrackbarId::fixed_in_match`]), or Check for Updates.
const NOT_IN_MATCH_HELP: &str = "VERA:NotInMatchHelp";
/// The HD art list's help while no HD art pack runs: what it needs.
const HD_LOOK_NEEDS_PACK_HELP: &str = "VERA:HdLookNeedsPack";
const SET_WINDOW_SIZE_LABEL: &str = "VERA:SetWindowSize";
/// The in-game page's first row. 8 DLUs below the main menu's to clear the
/// frame's top edge at 640x480, and a multiple of 8 so its sliders round to the
/// same authored heights ([`dlu_rect`] is `y * 13 / 8`).
const IN_GAME_FIRST_ROW: i32 = FIRST_ROW + 8;
/// The Game Options page's first row on FF, under the group that heads the page
/// there (`PauseMenuLayout::raise_internet_group`).
const IN_GAME_FIRST_ROW_UNDER_FF_GROUP: i32 = IN_GAME_FIRST_ROW + 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OptionsSurface {
    Launcher,
    InGame {
        template: PauseMenuTemplate,
        simple_tabs: bool,
    },
    /// The settings area above the Esc menu's footer, in device pixels.
    EscMenu(RectPx),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherOptionsLayout {
    /// The category whose page this is.
    pub category: Category,
    pub title: RectPx,
    pub warning: RectPx,
    /// Status line `0x695`.
    pub status_help: RectPx,
    /// Every control in hit and paint order: the column's buttons top to
    /// bottom (on the in-game menu, the ones it gives the column's rows),
    /// then the page's captions, settings and own buttons.
    pub controls: Vec<(Control, RectPx)>,
    /// The mapping the rects are in: `RETAIL_SCALE` centres the
    /// authored dialog in the window, otherwise the authored dialog is
    /// scaled to fit it, centred. Control sub-rects and art fits key on this.
    pub scale: ShellScale,
    /// The window, which a match shares: the zoom list depends on it.
    screen: (u32, u32),
    /// A battle's frame in this window at the chosen zoom and shape: the
    /// sidebar list depends on it.
    battle_frame: (u32, u32),
    /// The window's scale factor in percent (`Zoom::screen_density_percent`),
    /// which Android's `Zoom::Auto` row reads.
    density_percent: u32,
    surface: OptionsSurface,
}

/// Campaign and skirmish keep these tabs in place while changing settings.
/// The first five are also the shortcuts on the network Game Controls page.
pub(crate) const MATCH_TABS: [LauncherButton; 7] = [
    LauncherButton::InGameSound,
    LauncherButton::InGameKeyboard,
    LauncherButton::Category(Category::Display),
    LauncherButton::Category(Category::Gameplay),
    LauncherButton::Category(Category::General),
    LauncherButton::Category(Category::Interface),
    LauncherButton::Category(Category::Controls),
];

/// Game Controls has its own layout. Keep the two speed rows level with
/// their captions and put Tooltips beside Target Lines. Units are dialog units.
pub(super) const GAME_CONTROLS: [(Setting, [i32; 4]); 5] = {
    use LauncherCheckboxId as Check;
    use LauncherTrackbarId as Slider;
    [
        (Setting::Slider(Slider::GameSpeed), [144, 100, 128, 13]),
        (Setting::Slider(Slider::Scroll), [144, 131, 128, 13]),
        (Setting::Checkbox(Check::TargetLines), [89, 206, 119, 10]),
        (Setting::Checkbox(Check::Tooltips), [214, 206, 127, 10]),
        (Setting::Checkbox(Check::ShowHidden), [89, 224, 160, 10]),
    ]
};

fn game_controls(
    out: &mut Vec<(Control, RectPx)>,
    game_speed: bool,
    px: impl Fn(RectPx) -> RectPx,
) {
    for (setting, [x, y, w, h]) in GAME_CONTROLS {
        if let Setting::Slider(id) = setting {
            if id == LauncherTrackbarId::GameSpeed && !game_speed {
                continue;
            }
            let caption = Control::Label(PageLabel::Caption(setting));
            let step = Control::Label(PageLabel::Step(id));
            out.push((caption, px(dlu_rect(61, y - 1, 78, 15))));
            out.push((step, px(dlu_rect(278, y - 1, 88, 15))));
        }
        out.push((Control::Setting(setting), px(dlu_rect(x, y, w, h))));
    }
}

/// These preferences have one value for the player, with the same visibility
/// on every page that offers a shortcut to them.
fn preference_visible(plan: MenuPlan, id: LauncherCheckboxId) -> bool {
    use LauncherCheckboxId as Check;
    let key = match id {
        Check::RightClickOrders => OptionsControlKey::RightClickOrders,
        Check::MouseWheelZoom => OptionsControlKey::MouseWheelZoom,
        Check::ScrollWheelQueue => OptionsControlKey::ScrollWheelQueue,
        Check::ShiftQueue => OptionsControlKey::ShiftQueue,
        Check::WideMainMenu => OptionsControlKey::WideMainMenu,
        _ => return true,
    };
    plan.shows_option(key)
}

fn page_settings(category: Category, plan: MenuPlan) -> Vec<Setting> {
    let mut settings = category.settings();
    settings.retain(|setting| match *setting {
        Setting::Checkbox(id) => preference_visible(plan, id),
        Setting::Slider(
            LauncherTrackbarId::WheelZoomStep | LauncherTrackbarId::WheelZoomSmoothness,
        ) => preference_visible(plan, LauncherCheckboxId::MouseWheelZoom),
        _ => true,
    });
    settings
}

/// The rows of `settings` from `first_row` DLUs down, each authored rect put
/// on screen by `px`; returns where a further row would start, in DLUs.
fn page_rows(
    out: &mut Vec<(Control, RectPx)>,
    settings: &[Setting],
    first_row: i32,
    px: impl Fn(RectPx) -> RectPx,
) -> i32 {
    let dlu = |x, y, w, h| px(dlu_rect(x, y, w, h));
    let mut top = first_row;
    for &setting in settings {
        let caption = Control::Label(PageLabel::Caption(setting));
        let control = Control::Setting(setting);
        match setting {
            Setting::List(_) => {
                out.push((caption, dlu(ROW_X, top, 120, 10)));
                // The chrome atlas keys combo faces on their pixel size:
                // 180 is the retail resolution list's face.
                let at = dlu_rect(ROW_X, top, 0, 0);
                let face = RectPx::new(at.x, at.y + 16, OPTIONS_COMBO_W, COMBO_FACE_H);
                out.push((control, px(face)));
                top += LIST_PITCH;
                // The Font popup has two rows below its face.
                if setting == Setting::List(LauncherComboId::Font) {
                    top += 30;
                }
            }
            // Trackbar art exists for retail's windows only: 150 DLUs with
            // a value plaque (Generate Map's), 120 without (Visual Details').
            // The sliders run one pixel wider and taller than the template
            // (retail stills: 181x22 and 129x22).
            Setting::Slider(id) => {
                let width = if id.plaque_reserve() > 0 { 150 } else { 120 };
                if width == 150 {
                    out.push((caption, dlu(ROW_X, top, 150, 10)));
                } else if id == LauncherTrackbarId::EvaNotificationCompensation {
                    // Place the caption above the track and the rate value label
                    // directly below the track, both left-aligned to the track.
                    out.push((caption, dlu(ROW_X, top, 130, 10)));
                    let step = Control::Label(PageLabel::Step(id));
                    out.push((step, dlu(ROW_X, top + 30, 120, 10)));
                } else {
                    // A level number needs a narrow box; a step name, such
                    // as Visual Details' "Medium", half the track.
                    let step_w = match id {
                        LauncherTrackbarId::HouseColorStrength
                        | LauncherTrackbarId::WheelZoomSmoothness => 20,
                        LauncherTrackbarId::WheelZoomStep => 24,
                        _ => 60,
                    };
                    out.push((caption, dlu(ROW_X, top, 120 - step_w, 10)));
                    let step = Control::Label(PageLabel::Step(id));
                    out.push((step, dlu(ROW_X + 120 - step_w, top, step_w, 10)));
                }
                out.push((control, px(child_window(ROW_X, top + 15, width, 13))));
                top += SLIDER_PITCH;
            }
            Setting::Checkbox(_) => {
                out.push((control, dlu(BOX_X, top, BOX_W, 10)));
                top += BOX_PITCH;
            }
        }
    }
    top
}

/// Second column x (in DLUs) for Android's wheel-zoom sliders on `Controls`.
/// Aligned beside the 150-DLU placement-offset sliders (right edge 359 px in
/// 800x600, 279 px at 640x480) so the 120-DLU (181 px) tracks sit at x=366..547
/// (286..467 at 640x480), leaving 7 px gap on the left and 5 px headroom before
/// the 168 px sidebar.
const ANDROID_WHEEL_ZOOM_COL_X: i32 = 244;

/// Lay out `settings` for `category` from `first_row` DLUs down. On Android's
/// `Controls` page (`split_android_wheel_zoom`), place the two wheel-zoom
/// sliders in a second column aligned beside the placement-offset sliders so
/// both 640x480 in-game and 800x600 launcher dialogs keep headroom above the
/// status line and clear of the sidebar.
fn layout_page_settings(
    out: &mut Vec<(Control, RectPx)>,
    category: Category,
    settings: &[Setting],
    first_row: i32,
    split_android_wheel_zoom: bool,
    px: impl Fn(RectPx) -> RectPx,
) -> i32 {
    if !split_android_wheel_zoom || category != Category::Controls {
        return page_rows(out, settings, first_row, px);
    }
    let is_wheel_zoom_slider = |setting: &Setting| {
        matches!(
            setting,
            Setting::Slider(
                LauncherTrackbarId::WheelZoomStep | LauncherTrackbarId::WheelZoomSmoothness
            )
        )
    };
    let primary: Vec<Setting> = settings
        .iter()
        .copied()
        .filter(|setting| !is_wheel_zoom_slider(setting))
        .collect();
    let wheel_sliders: Vec<Setting> = settings
        .iter()
        .copied()
        .filter(is_wheel_zoom_slider)
        .collect();
    let end = page_rows(out, &primary, first_row, &px);
    if !wheel_sliders.is_empty() {
        // Align with the first non-Scroll slider (the 150-DLU placement-offset
        // pair on Android) so checkboxes above (`BOX_W = 160` DLUs) never meet
        // the second column horizontally, even when a MenuPlan hides rows.
        let mut second_col_top = first_row;
        for &setting in &primary {
            if matches!(setting, Setting::Slider(id) if id != LauncherTrackbarId::Scroll) {
                break;
            }
            second_col_top += match setting {
                Setting::List(LauncherComboId::Font) => LIST_PITCH + 30,
                Setting::List(_) => LIST_PITCH,
                Setting::Slider(_) => SLIDER_PITCH,
                Setting::Checkbox(_) => BOX_PITCH,
            };
        }
        let dx = dlu_rect(ANDROID_WHEEL_ZOOM_COL_X, 0, 0, 0).x - dlu_rect(ROW_X, 0, 0, 0).x;
        page_rows(out, &wheel_sliders, second_col_top, |rect| {
            px(rect.translate(dx, 0))
        });
    }
    end
}

/// Buttons that don't fit in the column sit below the page's rows and
/// use the size of Sound Options' Play and Stop (`0xD6`, MNBTTN type 3).
fn page_button(
    category: Category,
    end: i32,
    px: impl Fn(RectPx) -> RectPx,
) -> Option<(Control, RectPx)> {
    let (id, gap) = match category {
        Category::General if HAS_CHECK_FOR_UPDATES => (LauncherButton::CheckForUpdates, 6),
        // Tighter 4-DLU gap keeps EditLayout clear of the 640x480 status line
        // below Interface's EVA Notification Compensation slider.
        Category::Interface => (LauncherButton::EditLayout, 4),
        #[cfg(target_os = "android")]
        Category::Controls => (LauncherButton::ResetPlacementOffset, 6),
        _ => return None,
    };
    Some((Control::Button(id), px(dlu_rect(ROW_X, end + gap, 83, 15))))
}

impl LauncherOptionsLayout {
    /// Gamemd's centred `0xD5`: the authored dialog placed in the window at
    /// `RETAIL_SCALE`, or fitted where the panel is too short for the
    /// column ([`retail_column_fits`]).
    pub fn new(width: i32, height: i32, category: Category) -> Self {
        Self::new_with_plan(width, height, category, MenuPlan::standard(), true)
    }

    /// Same as [`Self::new`], applying the active [`MenuPlan`] and mod state.
    pub fn new_with_plan(
        width: i32,
        height: i32,
        category: Category,
        plan: MenuPlan,
        has_mods: bool,
    ) -> Self {
        let scale = if retail_column_fits(width, height) {
            crate::ui::shell::geom::RETAIL_SCALE
        } else {
            crate::ui::shell::geom::shell_scale(width, height)
        };
        Self::build(width, height, scale, category, plan, has_mods)
    }

    /// VERA's wide launcher page (`[VERA] WideMainMenu=`): the right panel at
    /// the window's right edge and the main page's settings in three columns
    /// beside it. Enhancements, Experimental and Extensions keep their rows
    /// where the 4:3 page has them, the middle of that space, so only the
    /// panel moves. All four pages go wide together. None in a window that
    /// cannot hold the columns, and for a page the launcher does not show.
    pub fn wide(width: i32, height: i32, category: Category) -> Option<Self> {
        Self::wide_with_plan(width, height, category, MenuPlan::standard(), true)
    }

    /// Same as [`Self::wide`], applying the active [`MenuPlan`] and mod state.
    pub fn wide_with_plan(
        width: i32,
        height: i32,
        category: Category,
        plan: MenuPlan,
        has_mods: bool,
    ) -> Option<Self> {
        launcher_slide_column_for(category, plan, has_mods)?;
        let scale = crate::ui::shell::geom::shell_scale(width, height).anchored_right();
        let docked = scale.dialog_rect().x;
        let spare = (docked as f32 / scale.factor()).floor() as i32;
        let columns = launcher_pages::WideColumns::new(spare)?;
        // Whole authored pixels, so every control keeps its authored size.
        let dx = match category {
            Category::LauncherMain => 0,
            _ => -(spare / 2),
        };
        let panel = menu_page::compute_layout_on(&OPTIONS_PAGE, scale);
        let controls = launcher_pages::controls(
            category,
            &panel,
            Some(&columns),
            plan,
            has_mods,
            |rect| scale.scale_rect(rect.translate(dx, 0)),
        )?;
        let size = (width.max(0) as u32, height.max(0) as u32);
        Some(Self {
            category,
            title: panel.title,
            warning: panel.warning_monitor,
            status_help: panel.status_help.translate(-docked, 0),
            controls,
            scale,
            screen: size,
            battle_frame: size,
            density_percent: 100,
            surface: OptionsSurface::Launcher,
        })
    }

    /// Whether this is [`Self::wide`]'s: no other page stands off centre.
    pub fn is_wide(&self) -> bool {
        self.scale.is_anchored_right()
    }

    /// Where the wide main page rules a line under each section's heading.
    pub fn wide_heading_lines(&self) -> impl Iterator<Item = RectPx> + '_ {
        let px = |authored: f32| (authored * self.scale.factor()).round().max(1.0) as i32;
        let thick = px(1.0);
        let gap = px(4.0);
        self.controls
            .iter()
            .filter(|(control, _)| {
                self.is_wide() && matches!(control, Control::Label(PageLabel::Section(_)))
            })
            .map(move |&(_, rect)| RectPx::new(rect.x, rect.y + rect.h + gap, rect.w, thick))
    }

    /// The same dialog scaled to fit the window.
    pub fn responsive(width: i32, height: i32, category: Category) -> Self {
        Self::responsive_with_plan(width, height, category, MenuPlan::standard(), true)
    }

    /// Same as [`Self::responsive`], applying the active [`MenuPlan`] and mod state.
    pub fn responsive_with_plan(
        width: i32,
        height: i32,
        category: Category,
        plan: MenuPlan,
        has_mods: bool,
    ) -> Self {
        let scale = crate::ui::shell::geom::shell_scale(width, height);
        Self::build(width, height, scale, category, plan, has_mods)
    }

    fn build(
        width: i32,
        height: i32,
        scale: ShellScale,
        category: Category,
        plan: MenuPlan,
        has_mods: bool,
    ) -> Self {
        // The scale centres a scaled page itself, so it takes no centring
        // offset of its own and every authored rect goes through the one scale.
        let stretch = !scale.is_unscaled();
        let (offset_x, offset_y) = if stretch {
            (0, 0)
        } else {
            (center_offset(width, 800), center_offset(height, 600))
        };
        let px = |rect: RectPx| scale.scale_rect(rect.translate(offset_x, offset_y));
        // The right-panel children follow the panel, not the dialog centring.
        let panel = if stretch {
            menu_page::compute_responsive_layout(&OPTIONS_PAGE, width as u32, height as u32)
        } else {
            menu_page::compute_layout(&OPTIONS_PAGE, width as u32, height as u32)
        };
        if let Some(controls) = launcher_pages::controls(category, &panel, None, plan, has_mods, px) {
            let size = (width.max(0) as u32, height.max(0) as u32);
            return Self {
                category,
                title: panel.title,
                warning: panel.warning_monitor,
                status_help: panel.status_help,
                controls,
                scale,
                screen: size,
                battle_frame: size,
                density_percent: 100,
                surface: OptionsSurface::Launcher,
            };
        }
        let keyboard = (
            KEYBOARD_BUTTON,
            LauncherButton::Exit(LauncherParentResult::Keyboard),
        );
        let column = std::iter::once(keyboard)
            .chain(
                CATEGORY_BUTTONS
                    .into_iter()
                    .zip(Category::ALL.map(LauncherButton::Category)),
            )
            .chain([
                (
                    MODS_BUTTON,
                    LauncherButton::Exit(LauncherParentResult::Mods),
                ),
                (
                    MAIN_MENU_BUTTON,
                    LauncherButton::Exit(LauncherParentResult::Back),
                ),
            ]);
        let mut controls: Vec<_> = column
            .filter_map(|(id, button)| Some((Control::Button(button), panel.button_rect(id)?)))
            .collect();
        controls.push((
            Control::Label(PageLabel::Heading),
            px(dlu_rect(HEADING.0, HEADING.1, 298, 10)),
        ));
        controls.push((
            Control::Label(PageLabel::Blank),
            px(dlu_rect(2, 355, 303, 12)),
        ));
        let end = layout_page_settings(
            &mut controls,
            category,
            &page_settings(category, plan),
            FIRST_ROW,
            cfg!(target_os = "android"),
            &px,
        );
        controls.extend(page_button(category, end, px));
        let size = (width.max(0) as u32, height.max(0) as u32);
        Self {
            category,
            title: panel.title,
            warning: panel.warning_monitor,
            status_help: panel.status_help,
            controls,
            scale,
            screen: size,
            battle_frame: size,
            density_percent: 100,
            surface: OptionsSurface::Launcher,
        }
    }

    /// Local settings and Basic-mode pause tabs share Game Controls' navigation.
    /// Full network settings keep the category column and put the child dialogs
    /// on their respective pages.
    fn has_match_tabs(&self) -> bool {
        self.category == Category::GameControls
            || matches!(
                self.surface,
                OptionsSurface::InGame {
                    template: PauseMenuTemplate::Offline,
                    ..
                } | OptionsSurface::InGame {
                    simple_tabs: true,
                    ..
                }
            )
    }

    pub fn button_on_page(&self, button: LauncherButton) -> bool {
        match button {
            #[cfg(target_os = "android")]
            LauncherButton::ResetPlacementOffset => true,
            LauncherButton::InGameKeyboard | LauncherButton::InGameSound => !self.has_match_tabs(),
            LauncherButton::CheckForUpdates
            | LauncherButton::EditLayout
            | LauncherButton::SetWindowSize
            | LauncherButton::InGameExperimental => true,
            _ => false,
        }
    }

    /// The tab label also titles its page when a single-player game is paused.
    pub fn page_heading(&self, category: Category) -> &'static str {
        if self.has_match_tabs() {
            match category {
                Category::Display => "VERA:DisplayPage",
                Category::Gameplay => "VERA:GameplayPage",
                Category::Interface => "VERA:InterfacePage",
                Category::Controls if !cfg!(target_os = "android") => "VERA:MousePage",
                _ => category.heading(),
            }
        } else {
            category.heading()
        }
    }

    /// Game Controls uses the pause menu's column for its child dialogs and
    /// settings, with Back pinned to the bottom. On the Game Options page,
    /// allow room for Internet controls where the relay does not own speed.
    pub fn in_game(
        size: (i32, i32),
        column: &[RectPx],
        category: Category,
        template: PauseMenuTemplate,
        ff_group: bool,
        game_speed: bool,
        window: (u32, u32),
    ) -> Self {
        Self::in_game_with_plan(
            size,
            column,
            category,
            template,
            ff_group,
            game_speed,
            window,
            MenuPlan::standard(),
        )
    }

    /// Same as [`Self::in_game`], applying `plan` so Basic mode keeps the
    /// uncluttered retail pause menu (Game Controls, Sound, Keyboard, Back;
    /// plus Android Controls).
    #[allow(clippy::too_many_arguments)]
    pub fn in_game_with_plan(
        (width, height): (i32, i32),
        column: &[RectPx],
        category: Category,
        template: PauseMenuTemplate,
        ff_group: bool,
        game_speed: bool,
        window: (u32, u32),
        plan: MenuPlan,
    ) -> Self {
        let nothing = RectPx::new(0, 0, 0, 0);
        let px = |rect: RectPx| in_game_shell::ordinary_child_rect(rect, width, height);
        let simple_tabs = !plan.shows_battle(BattleElement::SettingsTabs);
        let mut controls = Vec::new();
        if let Some((&back, rows)) = column.split_last() {
            let mut simple_links = Vec::with_capacity(4);
            simple_links.push(LauncherButton::InGameSound);
            simple_links.push(LauncherButton::InGameKeyboard);
            // Non-relay Internet matches host the Connection (latency fudge) and
            // Internet speed sliders on Gameplay, so keep that tab reachable in Basic.
            if ff_group {
                simple_links.push(LauncherButton::Category(Category::Gameplay));
            }
            #[cfg(target_os = "android")]
            simple_links.push(LauncherButton::Category(Category::Controls));
            let categories = Category::ALL.map(LauncherButton::Category);
            let links: &[LauncherButton] = if simple_tabs {
                &simple_links
            } else {
                match (template, category) {
                    (PauseMenuTemplate::Offline, _) => &MATCH_TABS,
                    (_, Category::GameControls) => &MATCH_TABS[..5],
                    _ => &categories,
                }
            };
            for (&button, &rect) in links.iter().zip(rows) {
                controls.push((Control::Button(button), rect));
            }
            controls.push((Control::Button(LauncherButton::InGameBack), back));
        }
        let mut layout = Self {
            category,
            title: nothing,
            warning: nothing,
            status_help: in_game_shell::status_line_rect(height),
            controls,
            scale: crate::ui::shell::geom::RETAIL_SCALE,
            screen: window,
            battle_frame: window,
            density_percent: 100,
            surface: OptionsSurface::InGame {
                template,
                simple_tabs,
            },
        };
        let controls = &mut layout.controls;
        if category == Category::GameControls {
            game_controls(controls, game_speed, px);
            return layout;
        }
        let first_row = if ff_group && category == Category::Gameplay {
            IN_GAME_FIRST_ROW_UNDER_FF_GROUP
        } else {
            IN_GAME_FIRST_ROW
        };
        let settings: Vec<Setting> = page_settings(category, plan)
            .into_iter()
            .filter(|setting| match setting {
                // Allow cheat codes applies only to offline Skirmish/Campaign.
                Setting::Checkbox(LauncherCheckboxId::AllowCheats) => {
                    template != PauseMenuTemplate::Internet
                }
                _ => true,
            })
            .collect();
        let end = layout_page_settings(
            controls,
            category,
            &settings,
            first_row,
            cfg!(target_os = "android"),
            &px,
        );
        let show_page_button = match category {
            Category::General => plan.shows_system(SystemElement::CheckForUpdates),
            Category::Interface => plan.shows_battle(BattleElement::EditLayout),
            _ => true,
        };
        let action = show_page_button
            .then(|| page_button(category, end, px))
            .flatten();
        controls.extend(action);
        if category == Category::Display
            && HAS_SET_WINDOW_SIZE
            && plan.shows_system(SystemElement::SetWindowSize)
        {
            // Reserve a second column beside Zoom even at 640x480.
            let caption = Control::Label(PageLabel::Localized(SET_WINDOW_SIZE_LABEL));
            controls.push((caption, px(dlu_rect(230, first_row, 130, 10))));
            controls.push((
                Control::Button(LauncherButton::SetWindowSize),
                px(dlu_rect(230, first_row + 10, 83, 15)),
            ));
        }
        // The experimental features' page, beside Check for Updates.
        if category == Category::General && plan.shows_battle(BattleElement::ExperimentalLink) {
            let has_updates =
                HAS_CHECK_FOR_UPDATES && plan.shows_system(SystemElement::CheckForUpdates);
            let x = ROW_X + 90 * i32::from(has_updates);
            let link = Control::Button(LauncherButton::InGameExperimental);
            controls.push((link, px(dlu_rect(x, end + 6, 83, 15))));
        }
        // Sound and Keyboard already have their own tabs in a solo match.
        // Leave the remaining audio settings beside Language on General.
        if template == PauseMenuTemplate::Offline {
            if category == Category::General {
                let device = Setting::List(LauncherComboId::AudioOutput);
                let mut mix_row = first_row;
                if device.available() {
                    let dx = dlu_rect(230, 0, 0, 0).x - dlu_rect(ROW_X, 0, 0, 0).x;
                    page_rows(controls, &[device], first_row, |rect| {
                        px(rect.translate(dx, 0))
                    });
                    mix_row += LIST_PITCH;
                }
                for (row, id) in [
                    LauncherCheckboxId::MixEditionPlaylists,
                    LauncherCheckboxId::DistanceSound,
                ]
                .into_iter()
                .enumerate()
                {
                    let check = Setting::Checkbox(id);
                    if check.available() {
                        let y = mix_row + BOX_PITCH * row as i32;
                        controls.push((Control::Setting(check), px(dlu_rect(230, y, 120, 10))));
                    }
                }
            }
            return layout;
        }
        // Basic-mode tabs already place Sound and Keyboard on the rail.
        if simple_tabs {
            return layout;
        }
        let shortcut = match category {
            Category::Controls => Some(LauncherButton::InGameKeyboard),
            Category::Audio => Some(LauncherButton::InGameSound),
            _ => None,
        };
        if let Some(id) = shortcut {
            // On Android, put the network game's Keyboard shortcut beside Reset.
            let (x, y) = if action.is_some() {
                (ROW_X + 90, end + 6)
            } else {
                (ROW_X, end + 13)
            };
            controls.push((Control::Button(id), px(dlu_rect(x, y, 83, 15))));
        }
        layout
    }

    /// Fit the settings between the top of the Allied box and its action row.
    /// The footer supplies the side margins and the native button dimensions.
    pub fn esc_menu(
        width: i32,
        height: i32,
        scale: ShellScale,
        text_width: impl Fn(&str) -> u32,
    ) -> Self {
        Self::esc_menu_with_plan(width, height, scale, MenuPlan::standard(), text_width)
    }

    /// Same as [`Self::esc_menu`], applying `plan` so Basic hides
    /// `Performance Stats` and `Set Window Size` until enabled.
    pub fn esc_menu_with_plan(
        width: i32,
        height: i32,
        scale: ShellScale,
        plan: MenuPlan,
        text_width: impl Fn(&str) -> u32,
    ) -> Self {
        use LauncherCheckboxId::{FullScreen, PerformanceStats};
        let modal = template_on(FOOTER_TEMPLATE, width, height, scale);
        let dialog = scale.base_rect(modal.dialog);
        let action = scale.base_rect(modal.button(0));
        let inset = action.x - dialog.x;
        let available = dialog.w - 2 * inset;
        let mut rows = vec![Setting::Checkbox(FullScreen)];
        if plan.shows_system(SystemElement::PerformanceStats) {
            rows.push(Setting::Checkbox(PerformanceStats));
        }
        rows.push(Setting::List(LauncherComboId::Language));
        let show_window_size =
            HAS_SET_WINDOW_SIZE && plan.shows_system(SystemElement::SetWindowSize);
        let captions = rows
            .iter()
            .map(|setting| setting.text().0)
            .chain(show_window_size.then_some(SET_WINDOW_SIZE_LABEL))
            .collect::<Vec<_>>();
        // Place the controls beside the longest caption in the active language.
        // A long translation can borrow space from the list down to the button's width.
        let max_caption = (available - ESC_MENU_COLUMN_GAP - action.w).max(0) as u32;
        let caption_w = captions
            .iter()
            .map(|key| text_width(&tr(key)))
            .max()
            .unwrap_or(0)
            .min(max_caption) as i32;
        let offset = caption_w + ESC_MENU_COLUMN_GAP;
        let value_x = action.x + offset;
        let control_w = OPTIONS_COMBO_W.min(available - offset);
        let body = RectPx::new(
            action.x,
            dialog.y + 8,
            offset + control_w,
            action.y - dialog.y - 16,
        );
        let row_h = COMBO_FACE_H.max(action.h);
        let count = captions.len() as i32;
        let top = body.y + (body.h - (count - 1) * ESC_MENU_ROW_PITCH - row_h) / 2;
        let cell = |row: usize, x, w, h| {
            let y = top + row as i32 * ESC_MENU_ROW_PITCH + (row_h - h) / 2;
            scale.scale_rect(RectPx::new(x, y, w, h))
        };
        let mut controls: Vec<_> = captions
            .iter()
            .enumerate()
            .map(|(row, &key)| {
                let label = Control::Label(PageLabel::Localized(key));
                (label, cell(row, body.x, offset, 17))
            })
            .collect();
        for (row, &setting) in rows.iter().enumerate() {
            let h = if matches!(setting, Setting::List(_)) {
                COMBO_FACE_H
            } else {
                18
            };
            controls.push((Control::Setting(setting), cell(row, value_x, control_w, h)));
        }
        if show_window_size {
            let button = Control::Button(LauncherButton::SetWindowSize);
            controls.push((button, cell(rows.len(), value_x, action.w, action.h)));
        }
        let nothing = RectPx::new(0, 0, 0, 0);
        let size = (width.max(0) as u32, height.max(0) as u32);
        Self {
            category: Category::ALL[0],
            title: nothing,
            warning: nothing,
            status_help: nothing,
            controls,
            scale,
            screen: size,
            battle_frame: size,
            density_percent: 100,
            surface: OptionsSurface::EscMenu(scale.scale_rect(body)),
        }
    }

    /// The same page for a battle frame other than the window: a zoomed or
    /// 4:3 match (`App::match_zoom_geometry`).
    pub fn with_battle_frame(mut self, battle_frame: (u32, u32)) -> Self {
        self.battle_frame = battle_frame;
        self
    }

    /// The same page with the window's scale factor (`Window::scale_factor`),
    /// for Android's `Zoom::Auto` label.
    pub fn with_screen_density(mut self, scale_factor: f64) -> Self {
        self.density_percent = Zoom::screen_density_percent(scale_factor);
        self
    }

    /// `control`'s rect when this page has it.
    pub fn rect(&self, control: Control) -> Option<RectPx> {
        self.controls
            .iter()
            .find(|(candidate, _)| *candidate == control)
            .map(|(_, rect)| *rect)
    }

    /// The page's buttons, the column's first.
    #[cfg(all(test, tests_ui))]
    pub fn buttons(&self) -> impl Iterator<Item = (LauncherButton, RectPx)> + '_ {
        self.controls
            .iter()
            .filter_map(|&(control, rect)| match control {
                Control::Button(id) => Some((id, rect)),
                _ => None,
            })
    }

    /// The page's settings, top to bottom.
    #[cfg(any(test, feature = "test-support"))]
    pub fn settings(&self) -> impl Iterator<Item = (Setting, RectPx)> + '_ {
        self.controls
            .iter()
            .filter_map(|&(control, rect)| match control {
                Control::Setting(setting) => Some((setting, rect)),
                _ => None,
            })
    }

    pub fn button_rect(&self, id: LauncherButton) -> Option<RectPx> {
        self.rect(Control::Button(id))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn trackbar_rect(&self, id: LauncherTrackbarId) -> Option<RectPx> {
        self.rect(Control::Setting(Setting::Slider(id)))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn checkbox_rect(&self, id: LauncherCheckboxId) -> Option<RectPx> {
        self.rect(Control::Setting(Setting::Checkbox(id)))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn combo_rect(&self, id: LauncherComboId) -> Option<RectPx> {
        self.rect(Control::Setting(Setting::List(id)))
    }
}

/// Where the Output Device list opens: twice the face's width, so a device's
/// full name keeps one row, and above the face when the face sits in the
/// screen's lower half (the launcher page's Audio band), so the list stays
/// clear of the status line. On the wide page, whose Audio column is beside
/// the right panel, or beside Language in a solo match, it opens to the left. VERA's own list; retail's lists
/// hang under their face at its width.
fn audio_output_popup(face: RectPx, layout: &LauncherOptionsLayout, rows: usize) -> Option<RectPx> {
    if rows == 0 {
        return None;
    }
    let row_h = vera20k_gui::shell::list::ListMetrics::combo(layout.scale).row_h;
    let h = row_h * i32::try_from(rows).ok()?;
    let screen_h = i32::try_from(layout.screen.1).unwrap_or(i32::MAX);
    let y = if face.y > screen_h / 2 {
        face.y - 1 - h
    } else {
        face.y + face.h + 1
    };
    let beside_language = layout.category == Category::General && layout.has_match_tabs();
    let x = if layout.is_wide() || beside_language {
        face.x - face.w
    } else {
        face.x
    };
    Some(RectPx::new(x, y, face.w * 2, h))
}

/// Bounds for the Extensions Copilot dropdown so long co-pilot lists stay clear
/// of the status line and neighboring controls (such as Android's
/// `ClassicTouch` checkbox below or `Phobos` above).
fn copilot_popup_bounds(
    rect: RectPx,
    layout: &LauncherOptionsLayout,
    rows: usize,
) -> (Option<i32>, Option<i32>) {
    let face = vera20k_gui::shell::combobox::combo_face_rect(rect, layout.scale);
    let row_h = vera20k_gui::shell::list::ListMetrics::combo(layout.scale)
        .row_h
        .max(1);
    let mut floor = layout.status_help.y;
    let mut ceiling = 0;
    for &(control, other) in &layout.controls {
        if matches!(
            control,
            Control::Label(_) | Control::Setting(Setting::List(LauncherComboId::Copilot))
        ) {
            continue;
        }
        let overlaps_x = other.x < face.x + face.w && other.x + other.w > face.x;
        if !overlaps_x {
            continue;
        }
        if other.y >= face.y + face.h {
            floor = floor.min(other.y);
        } else if other.y + other.h <= face.y {
            ceiling = ceiling.max(other.y + other.h);
        }
    }
    let below_rows = ((floor - (face.y + face.h + 1)) / row_h).max(0) as usize;
    let above_rows = ((face.y - 1 - ceiling) / row_h).max(0) as usize;
    if rows <= below_rows {
        return (None, None);
    }
    if above_rows > below_rows {
        let cap = above_rows.max(1);
        let visible_rows = (rows > cap).then_some(cap as i32);
        (visible_rows, Some(floor))
    } else {
        (Some(below_rows.max(1) as i32), None)
    }
}

/// A list's rows on a layout, the row and text its face shows, and what a pick
/// of each row publishes.
pub struct LauncherList {
    pub rows: Vec<String>,
    pub shown: Option<usize>,
    pub face: String,
    picks: Vec<LauncherOptionsEvent>,
}

impl LauncherList {
    /// `choices` with `shown` on the face.
    fn new<T: PartialEq>(
        choices: Vec<T>,
        shown: &T,
        label: impl Fn(&T) -> String,
        pick: fn(T) -> LauncherOptionsEvent,
    ) -> Self {
        Self {
            rows: choices.iter().map(&label).collect(),
            shown: choices.iter().position(|choice| choice == shown),
            face: label(shown),
            picks: choices.into_iter().map(pick).collect(),
        }
    }
}

impl OptionsDialogState {
    /// Native61E3AF..61E44E drops held/drag state once MK_LBUTTON is absent.
    /// Focus loss is the host's authoritative lost-gesture boundary; an open
    /// list stays.
    pub fn shell_cancel_pointer_gesture(&mut self) {
        self.shell.gui.cancel_pointer();
    }

    /// Whether an open list or a held slider has the pointer, so nothing
    /// outside the dialog should answer it.
    pub fn shell_pointer_taken(&self) -> bool {
        self.shell_list_open() || self.shell.held_slider().is_some()
    }

    /// Whether a list is open.
    pub fn shell_list_open(&self) -> bool {
        self.shell.gui.popup().is_some()
    }

    /// Close the open list with its close sound. False when none was open.
    pub fn shell_close_list(&mut self) -> bool {
        let closed = self.shell.gui.close_popup();
        if closed {
            self.pending_cues.push(PageCue::ComboClose);
        }
        closed
    }

    /// The tree the page paints from, and the nodes' parent.
    pub fn shell_gui(&self) -> (&Gui, NodeId) {
        (&self.shell.gui, self.shell.panel)
    }

    /// The control whose node has `Prop::Id` `id`.
    pub fn shell_control(&self, id: i32) -> Option<Control> {
        self.shell.control(u16::try_from(id).ok()?)
    }

    /// Where the open list hangs, on the tree's geometry: under the painted
    /// face, its rows on this window's dropdown device metrics. Unlike the
    /// template's 74-DLU drop allocation (ComboDropWin `0x006180CF..0x00618205`,
    /// five whole rows), it grows until the list reaches its visible row limit.
    pub fn shell_popup_rect(&self) -> Option<RectPx> {
        let node = self.shell.gui.popup()?;
        Some(self.shell.gui.combo_drop_down(node)?.popup.rect)
    }

    /// Game Controls places each speed between its caption and value.
    /// The launcher's volume captions sit above their tracks.
    fn page_label(
        &self,
        layout: &LauncherOptionsLayout,
        label: PageLabel,
    ) -> (Cow<'_, str>, ShellAlign) {
        let inline = layout.category == Category::GameControls;
        let text = match label {
            PageLabel::Heading => self.text(layout.category.heading()),
            PageLabel::Section(category) => self.text(category.heading()),
            PageLabel::ProfileDescription => {
                let key = self
                    .profile_choices
                    .iter()
                    .find(|c| c.active)
                    .and_then(|c| c.description_key);
                // User descriptions may be several lines long. They remain available
                // on hover and on the Profiles page.
                return (
                    tr(key.unwrap_or("VERA:ProfileMenuHelp")).into(),
                    ShellAlign::V_CENTER,
                );
            }
            PageLabel::Caption(Setting::Slider(LauncherTrackbarId::GameSpeed)) => {
                self.game_speed_caption.as_str().into()
            }
            PageLabel::Caption(setting @ Setting::Slider(id))
                if layout.category == Category::LauncherMain
                    && !layout.is_wide()
                    && id.is_audio() =>
            {
                return (self.text(setting.text().0), ShellAlign::H_CENTER);
            }
            PageLabel::Caption(setting) => self.text(setting.text().0),
            PageLabel::Localized(key) => tr(key).into(),
            PageLabel::Step(id) => {
                let align = if inline {
                    ShellAlign::V_CENTER
                } else if id == LauncherTrackbarId::EvaNotificationCompensation {
                    ShellAlign::NONE
                } else {
                    ShellAlign::H_RIGHT
                };
                return (self.slider_step(id), align);
            }
            PageLabel::Blank => self.labels.get("GUI:Blank").into(),
        };
        let align = if inline && matches!(label, PageLabel::Caption(_)) {
            ShellAlign::H_RIGHT | ShellAlign::V_CENTER
        } else {
            ShellAlign::NONE
        };
        (text, align)
    }

    /// The step name a plaque-less slider prints; a plaque slider shows its
    /// value on the plaque instead. VERA's Team Color Strength prints the
    /// level its position stands for, so the player never sees a 0 for
    /// gamemd's own colours.
    pub(super) fn slider_step(&self, id: LauncherTrackbarId) -> Cow<'_, str> {
        let position = usize::from(self.trackbar_position(id));
        Cow::Borrowed(match id {
            LauncherTrackbarId::GameSpeed => self
                .game_speed_names
                .get(position)
                .map_or("", String::as_str),
            LauncherTrackbarId::HouseColorStrength => {
                return Cow::Owned(self.house_color_strength().to_string());
            }
            LauncherTrackbarId::WheelZoomStep => {
                return Cow::Owned(format!("{}%", self.wheel_zoom_step()));
            }
            LauncherTrackbarId::WheelZoomSmoothness => {
                return Cow::Owned(self.wheel_zoom_smoothness().to_string());
            }
            _ => {
                return id
                    .steps()
                    .get(position)
                    .map_or(Cow::Borrowed(""), |key| self.text(key));
            }
        })
    }

    /// A box's text: its caption, or in the Esc menu's two columns, where the
    /// setting is already named on the left, Yes or No.
    pub(super) fn shell_checkbox_face_text(
        &self,
        layout: &LauncherOptionsLayout,
        id: LauncherCheckboxId,
    ) -> Cow<'_, str> {
        match layout.surface {
            OptionsSurface::EscMenu(_) => {
                let checked = self.shell_checkbox_checked(id);
                self.labels
                    .get(if checked { "GUI:Yes" } else { "GUI:No" })
                    .into()
            }
            _ => self.text(Setting::Checkbox(id).text().0),
        }
    }

    fn shell_button_label(
        &self,
        id: LauncherButton,
        layout: &LauncherOptionsLayout,
    ) -> Cow<'_, str> {
        #[cfg(target_os = "horizon")]
        if matches!(
            id,
            LauncherButton::Exit(LauncherParentResult::Keyboard) | LauncherButton::InGameKeyboard
        ) && !crate::util::input_device::keyboard_present()
        {
            return Cow::Owned(crate::i18n::tr("VERA:Controller"));
        }
        self.text(match id {
            LauncherButton::Exit(LauncherParentResult::Keyboard)
            | LauncherButton::InGameKeyboard => "GUI:Keyboard",
            LauncherButton::Exit(LauncherParentResult::Back) => "GUI:MainMenu",
            LauncherButton::Exit(LauncherParentResult::Mods) => crate::ui::mods_shell::TITLE_KEY,
            LauncherButton::Exit(LauncherParentResult::Profiles) => {
                crate::ui::play_profiles_shell::TITLE_KEY
            }
            LauncherButton::Exit(LauncherParentResult::Terminal) => return Cow::Borrowed(""),
            LauncherButton::Category(Category::LauncherMain) => "VERA:Previous",
            LauncherButton::Category(category) => layout.page_heading(category),
            LauncherButton::InGameBack => "GUI:Back",
            LauncherButton::CheckForUpdates => "VERA:CheckForUpdates",
            LauncherButton::EditLayout => "VERA:LayoutEdit",
            #[cfg(target_os = "android")]
            LauncherButton::ResetPlacementOffset => "VERA:ResetPlacementOffset",
            LauncherButton::SetWindowSize => {
                let (width, height) = self.launch_window_size;
                return Cow::Owned(format!("{width}x{height}"));
            }
            LauncherButton::InGameSound if layout.has_match_tabs() => "GUI:Sound",
            LauncherButton::InGameSound => "VERA:Themes",
            LauncherButton::InGameExperimental => Category::Experimental.heading(),
        })
    }

    /// Whether `id` is the column button of the page that shows. The in-game
    /// Experimental page, which General links to, keeps General lit.
    pub fn shell_button_selected(&self, id: LauncherButton) -> bool {
        id == LauncherButton::Category(self.category)
            || (self.category == Category::Experimental
                && id == LauncherButton::Category(Category::General))
    }

    /// The dialog's heading, the same on every page.
    pub fn shell_title_text(&self) -> &str {
        self.labels.get("GUI:OptionsMenu")
    }

    /// The zoom the face shows: a fixed choice this window can't reach shows
    /// as the step it gives way to.
    pub(super) fn shell_selected_zoom(&self, layout: &LauncherOptionsLayout) -> Zoom {
        match self.zoom {
            Zoom::Auto => Zoom::Auto,
            fixed => Zoom::Percent(fixed.percent(layout.screen.0, layout.screen.1)),
        }
    }

    /// The sidebar size the face shows: a size this battle frame has no room
    /// for shows as the size it gives way to.
    pub(super) fn shell_selected_sidebar(&self, layout: &LauncherOptionsLayout) -> SidebarSize {
        let (width, height) = layout.battle_frame;
        self.values.sidebar.in_effect(width, height)
    }

    /// `combo`'s list on this page. The Display list shows a screen the window
    /// layer no longer lists by its id, numbering the others from 1; the
    /// Language list names each language in its own words.
    pub fn shell_list(
        &self,
        combo: LauncherComboId,
        layout: &LauncherOptionsLayout,
    ) -> LauncherList {
        use super::{ColorVisionMode, DisplayTarget, HealthBarMode, SidebarColumns};
        use LauncherOptionsEvent as E;
        let v = &self.values;
        match combo {
            LauncherComboId::Zoom => {
                let (screen, original_shape) =
                    (layout.screen, v[LauncherCheckboxId::OriginalShape]);
                let label = |zoom: &Zoom| {
                    super::zoom_label_at_density(
                        *zoom,
                        screen,
                        original_shape,
                        layout.density_percent,
                    )
                };
                let choices = Zoom::choices(screen.0, screen.1);
                LauncherList::new(
                    choices,
                    &self.shell_selected_zoom(layout),
                    label,
                    E::ZoomSelected,
                )
            }
            LauncherComboId::Sidebar => {
                let (width, height) = layout.battle_frame;
                let choices = SidebarSize::choices(width, height);
                let shown = self.shell_selected_sidebar(layout);
                LauncherList::new(choices, &shown, |size| size.label(), E::SidebarSelected)
            }
            LauncherComboId::SidebarColumns => LauncherList::new(
                SidebarColumns::choices(),
                &v.sidebar_columns,
                |c| c.label(),
                E::SidebarColumnsSelected,
            ),
            LauncherComboId::HealthBars => LauncherList::new(
                HealthBarMode::choices(),
                &v.health_bars,
                |m| m.label(),
                E::HealthBarModeSelected,
            ),
            LauncherComboId::ColorVision => LauncherList::new(
                ColorVisionMode::choices(),
                &v.color_vision,
                |m| m.label(),
                E::ColorVisionModeSelected,
            ),
            // Without a pack Off is all there is, and picking it is no choice:
            // saved, it would keep a later pack off.
            LauncherComboId::HdLook if !v.hd_look_available => {
                let off = super::HdLook::Off.label();
                LauncherList {
                    rows: vec![off.clone()],
                    shown: Some(0),
                    face: off,
                    picks: Vec::new(),
                }
            }
            LauncherComboId::HdLook => LauncherList::new(
                super::HdLook::choices(),
                &v.hd_look,
                |look| look.label(),
                E::HdLookSelected,
            ),
            LauncherComboId::Ares => LauncherList::new(
                super::ares_choices(),
                &v.ares,
                |s| super::ares_label(*s),
                E::AresSelected,
            ),
            LauncherComboId::Kratos => LauncherList::new(
                super::kratos_choices(),
                &v.kratos,
                |s| super::kratos_label(*s),
                E::KratosSelected,
            ),
            LauncherComboId::Npatch => LauncherList::new(
                super::npatch_choices(),
                &v.npatch,
                |s| super::npatch_label(*s),
                E::NpatchSelected,
            ),
            LauncherComboId::Phobos => LauncherList::new(
                super::phobos_choices(),
                &v.phobos,
                |s| super::phobos_label(*s),
                E::PhobosSelected,
            ),
            LauncherComboId::GraphicsApi => LauncherList::new(
                super::GraphicsApi::choices(),
                &v.graphics_api,
                |api| api.label(),
                E::GraphicsApiSelected,
            ),
            LauncherComboId::Display => {
                let label = |target: &DisplayTarget| match target {
                    DisplayTarget::Auto => tr("VERA:DisplayAuto"),
                    DisplayTarget::Fixed(id) => self
                        .displays
                        .iter()
                        .position(|choice| &choice.id == id)
                        .map_or_else(|| id.clone(), |index| self.displays[index].label(index + 1)),
                };
                LauncherList::new(
                    self.display_choices(),
                    &self.display,
                    label,
                    E::DisplaySelected,
                )
            }
            LauncherComboId::Font => LauncherList::new(
                super::ClientFont::CHOICES.to_vec(),
                &v.font,
                |font| crate::i18n::tr(font.label()),
                E::FontSelected,
            ),
            LauncherComboId::Profile => {
                let shown = self.profile_choices.iter().position(|choice| choice.active);
                let name = shown
                    .map(|index| self.profile_choices[index].label.as_str())
                    .unwrap_or_default();
                LauncherList {
                    face: crate::i18n::tr_fill("VERA:ProfileMenuCaption", &[("name", &name)]),
                    shown,
                    rows: self
                        .profile_choices
                        .iter()
                        .map(|choice| choice.label.clone())
                        .collect(),
                    picks: self
                        .profile_choices
                        .iter()
                        .map(|choice| E::ProfileSelected(choice.id.clone()))
                        .collect(),
                }
            }
            LauncherComboId::Language => {
                let tags = self
                    .languages
                    .iter()
                    .map(|choice| choice.tag.clone())
                    .collect();
                let label = |tag: &String| {
                    self.languages
                        .iter()
                        .find(|choice| &choice.tag == tag)
                        .map_or_else(|| tag.clone(), |choice| choice.name.clone())
                };
                LauncherList::new(tags, &self.language, label, E::LanguageSelected)
            }
            LauncherComboId::AudioOutput => {
                let mut list = LauncherList::new(
                    self.audio_output_choices(),
                    &self.audio_output().to_owned(),
                    |id| self.audio_output_label(id, false),
                    E::AudioOutputSelected,
                );
                list.face = self.audio_output_label(self.audio_output(), true);
                list
            }
            LauncherComboId::LeftSupportPowerLayout => LauncherList::new(
                super::LeftSupportPowerLayout::CHOICES.to_vec(),
                &v.left_support_power_layout,
                |mode| mode.label(),
                E::LeftSupportPowerLayoutSelected,
            ),
            LauncherComboId::LeftSupportPowerScale => LauncherList::new(
                super::LeftSupportPowerScale::CHOICES.to_vec(),
                &v.left_support_power_scale,
                |scale| scale.label(),
                E::LeftSupportPowerScaleSelected,
            ),
            LauncherComboId::ChatBoxTopLeft => LauncherList::new(
                super::ChatBoxTopLeft::CHOICES.to_vec(),
                &v.chat_box_top_left,
                |choice| choice.label(),
                E::ChatBoxTopLeftSelected,
            ),
            LauncherComboId::Copilot => {
                let choices = self.copilot_choices();
                let saved = self.copilot();
                let shown = choices
                    .iter()
                    .find(|file| file.eq_ignore_ascii_case(saved))
                    .cloned()
                    .unwrap_or_else(|| saved.to_owned());
                LauncherList::new(
                    choices,
                    &shown,
                    |file| self.copilot_label(file),
                    E::CopilotSelected,
                )
            }
        }
    }

    /// Profile descriptions may be user text, so never interpret them as string keys.
    pub fn hovered_profile_description(&self) -> Option<&str> {
        let node = self.shell.gui.popup()?;
        if self.shell.control_of(node)? != Control::Setting(Setting::List(LauncherComboId::Profile))
        {
            return None;
        }
        let row = self.shell.gui.combo_drop_down(node)?.hot_row?;
        let description = &self.profile_choices.get(row)?.description;
        (!description.is_empty()).then_some(description)
    }

    /// The status help the line shows, a string-table or `VERA:` key: what
    /// the last dialog hit test wrote. While a slider or button holds the
    /// mouse capture, or a list is open, the dialog gets no hit test and the
    /// text stays.
    pub fn shell_status_help(&self) -> Option<&str> {
        self.shell.status_help.as_deref()
    }

    /// Status help (`0x00604729..0x00604838`) for `control`.
    fn control_help(
        &self,
        control: Control,
        layout: &LauncherOptionsLayout,
    ) -> Option<&'static str> {
        let id = match control {
            Control::Label(_) => return None,
            // A slider greyed for want of sound keeps its own help.
            Control::Setting(Setting::Slider(id)) if self.in_match && id.fixed_in_match() => {
                return Some(NOT_IN_MATCH_HELP);
            }
            // Without an HD art pack the HD art list says what it needs.
            Control::Setting(Setting::List(LauncherComboId::HdLook))
                if !self.values.hd_look_available =>
            {
                return Some(HD_LOOK_NEEDS_PACK_HELP);
            }
            Control::Setting(setting) => return Some(setting.text().1),
            Control::Button(id) => id,
        };
        let in_game = matches!(layout.surface, OptionsSurface::InGame { .. });
        Some(match id {
            LauncherButton::Category(category) => return category.help(),
            LauncherButton::InGameBack if self.category == Category::GameControls => {
                "STT:SoundOptButtonBack"
            }
            LauncherButton::InGameBack => "VERA:InGameOptionsBackHelp",
            LauncherButton::CheckForUpdates if self.button_enabled(id) => {
                "VERA:CheckForUpdatesHelp"
            }
            LauncherButton::CheckForUpdates => NOT_IN_MATCH_HELP,
            // Its help starts with "in a match", so the greyed button
            // says why as well.
            LauncherButton::EditLayout => "VERA:EditLayoutHelp",
            #[cfg(target_os = "android")]
            LauncherButton::ResetPlacementOffset => "VERA:ResetPlacementOffsetHelp",
            LauncherButton::Exit(LauncherParentResult::Mods) => {
                crate::ui::mods_shell::BUTTON_HELP_KEY
            }
            LauncherButton::Exit(LauncherParentResult::Profiles) => {
                crate::ui::play_profiles_shell::BUTTON_HELP_KEY
            }
            // The main menu's Esc box has no status line; the in-game
            // menu has.
            LauncherButton::SetWindowSize => return in_game.then_some("VERA:SetWindowSizeHelp"),
            // Retail's strings for the in-game Game Options buttons.
            LauncherButton::InGameKeyboard => IN_GAME_KEYBOARD_HELP,
            LauncherButton::Exit(LauncherParentResult::Keyboard) if in_game => {
                IN_GAME_KEYBOARD_HELP
            }
            LauncherButton::InGameSound => "VERA:ThemesHelp",
            LauncherButton::InGameExperimental => return Category::Experimental.help(),
            LauncherButton::Exit(LauncherParentResult::Keyboard) => COLUMN[0].tooltip_key,
            LauncherButton::Exit(LauncherParentResult::Back | LauncherParentResult::Terminal) => {
                OPTIONS_PAGE.back.tooltip_key
            }
        })
    }

    /// The layout's controls as nodes: their rects, values, texts, enabled
    /// states and help.
    fn shell_wanted(&self, layout: &LauncherOptionsLayout) -> Vec<(Control, NodeSpec)> {
        let esc_menu = match layout.surface {
            OptionsSurface::EscMenu(body) => Some(body),
            _ => None,
        };
        let control_spec = |control: Control, rect: RectPx| {
            let kind = match control {
                Control::Label(_) => NodeKind::Text,
                Control::Setting(Setting::Slider(_)) => NodeKind::Trackbar,
                Control::Setting(Setting::Checkbox(_)) => NodeKind::Checkbox,
                Control::Setting(Setting::List(_)) => NodeKind::Combo,
                Control::Button(_) => NodeKind::Button,
            };
            let mut node = NodeSpec::new(kind).with(Prop::Rect, Value::Rect(rect));
            if let Some(help) = self.control_help(control, layout) {
                node = node.tooltip(help);
            }
            match control {
                Control::Label(label) => {
                    let (caption, align) = self.page_label(layout, label);
                    if label == PageLabel::ProfileDescription {
                        node = node.with(
                            Prop::Color,
                            Value::Rgba(vera20k_gui::Rgba(244, 209, 113, 255)),
                        );
                    }
                    node.with(Prop::Text, Value::Text(caption.into_owned()))
                        .with(Prop::Align, Value::Int(i32::from(align.0)))
                }
                Control::Setting(Setting::Slider(id)) => {
                    let base = id.value_base();
                    let position = base + i32::from(self.trackbar_position(id));
                    let show_value = if layout.category == Category::Enhancements
                        && layout.surface == OptionsSurface::Launcher
                    {
                        launcher_pages::shows_value(id)
                    } else {
                        id.plaque_reserve() > 0
                    };
                    let mut node = node
                        .with(Prop::Min, Value::Int(base))
                        .with(
                            Prop::Max,
                            Value::Int(base + i32::from(self.trackbar_maximum(id))),
                        )
                        .with(Prop::Step, Value::Int(1))
                        .with(Prop::Pos, Value::Int(position))
                        .with(Prop::ShowValue, Value::Bool(show_value))
                        .with(Prop::Enabled, Value::Bool(self.trackbar_enabled(id)));
                    if show_value && id == LauncherTrackbarId::WheelZoomStep {
                        node = node.with(
                            Prop::Text,
                            Value::Text(self.slider_step(id).into_owned()),
                        );
                    }
                    node
                }
                // The boxes toggle on the press (`0x006163A0`).
                Control::Setting(Setting::Checkbox(id)) => {
                    let enabled = self.checkbox_enabled(id);
                    if !enabled {
                        // A greyed box's caption takes the red of the page's
                        // disabled trackbar text (`0x0061E2B1`).
                        let red = vera20k_gui::Rgba(0x9F, 0, 0, 0xFF);
                        node = node.with(Prop::DisabledColor, Value::Rgba(red));
                    }
                    node = node
                        .with(Prop::Enabled, Value::Bool(enabled))
                        .with(Prop::Checked, Value::Bool(self.shell_checkbox_checked(id)))
                        .with(
                            Prop::Text,
                            Value::Text(self.shell_checkbox_face_text(layout, id).into_owned()),
                        );
                    match esc_menu {
                        // The label and the Yes/No value are both part of this row.
                        Some(body) => node.with(
                            Prop::HitRect,
                            Value::Rect(RectPx {
                                x: body.x,
                                w: body.w,
                                ..rect
                            }),
                        ),
                        None => node,
                    }
                }
                // VERA's lists open from anywhere on their face; a pick
                // publishes even the row the face shows.
                Control::Setting(Setting::List(combo)) => {
                    let enabled = self.combo_enabled(combo);
                    if !enabled {
                        let red = vera20k_gui::Rgba(0x9F, 0, 0, 0xFF);
                        node = node.with(Prop::DisabledColor, Value::Rgba(red));
                    }
                    let list = self.shell_list(combo, layout);
                    let rows = list.rows.len();
                    node = node
                        .with(Prop::Enabled, Value::Bool(enabled))
                        .with(Prop::Selected, Value::Int(list.shown.unwrap_or(0) as i32))
                        .with(Prop::Text, Value::Text(list.face))
                        .with(Prop::Items, Value::Items(list.rows))
                        // The face's text 3 px in, clear of the arrow.
                        .with(Prop::TextInset, Value::Rect(RectPx::new(3, 0, 20, 0)))
                        .with(Prop::OpenAnywhere, Value::Bool(true));
                    match esc_menu {
                        // Keep the list in the control column and lift it just
                        // enough to clear the footer. Extra installed languages
                        // can use the window above the panel as well.
                        Some(body) => node.with(Prop::PopupBottom, Value::Int(body.y + body.h)),
                        None if combo == LauncherComboId::AudioOutput => {
                            match audio_output_popup(rect, layout, rows) {
                                Some(popup) => node.with(Prop::PopupRect, Value::Rect(popup)),
                                None => node,
                            }
                        }
                        None if combo == LauncherComboId::Language => {
                            let face =
                                vera20k_gui::shell::combobox::combo_face_rect(rect, layout.scale);
                            let row_h = vera20k_gui::shell::list::ListMetrics::combo(layout.scale)
                                .row_h
                                .max(1);
                            let screen_h = i32::try_from(layout.screen.1).unwrap_or(i32::MAX);
                            let max_rows =
                                ((screen_h - (face.y + face.h + 1) - 4) / row_h).max(1) as usize;
                            if rows > max_rows {
                                node.with(Prop::VisibleRows, Value::Int(max_rows as i32))
                            } else {
                                node
                            }
                        }
                        None if combo == LauncherComboId::Profile => node
                            .with(Prop::VisibleRows, Value::Int(8))
                            .with(Prop::PopupFlipBelow, Value::Int(layout.status_help.y)),
                        None if combo == LauncherComboId::Copilot => {
                            let (visible_rows, flip_below) =
                                copilot_popup_bounds(rect, layout, rows);
                            let mut node = node;
                            if let Some(cap) = visible_rows {
                                node = node.with(Prop::VisibleRows, Value::Int(cap));
                            }
                            if let Some(limit) = flip_below {
                                node = node.with(Prop::PopupFlipBelow, Value::Int(limit));
                            }
                            node
                        }
                        None => node,
                    }
                }
                // A disabled button takes the press and does nothing. The page
                // that shows keeps its column button lit (612B70 record+C5).
                Control::Button(id) => node
                    .with(Prop::Enabled, Value::Bool(self.button_enabled(id)))
                    .with(
                        Prop::Text,
                        Value::Text(self.shell_button_label(id, layout).into_owned()),
                    )
                    .with(Prop::Toggled, Value::Bool(self.shell_button_selected(id))),
            }
        };
        layout
            .controls
            .iter()
            .filter(|(control, _)| match control {
                Control::Label(PageLabel::Localized("VERA:Copilot"))
                | Control::Setting(Setting::List(LauncherComboId::Copilot)) => self.has_copilot(),
                Control::Setting(Setting::Checkbox(LauncherCheckboxId::AutomationAllowed)) => {
                    self.shows_automation()
                }
                _ => true,
            })
            .map(|&(control, rect)| (control, control_spec(control, rect)))
            .collect()
    }

    /// Bring the tree in line with `layout` and the values. Every pointer
    /// message does first; the hosts do before they paint.
    pub fn shell_sync(&mut self, layout: &LauncherOptionsLayout) {
        let wanted = self.shell_wanted(layout);
        self.shell.sync(wanted, layout.scale);
    }

    /// A move: the tree updates hover, a held slider and the open list's hot
    /// row; the status line follows the hit test unless a press holds the
    /// mouse or a list is open.
    fn shell_pointer_moved(&mut self, x: i32, y: i32) {
        let held = self.shell.gui.pressed().is_some() || self.shell_list_open();
        self.shell.input(InputEvent::PointerMove { x, y });
        if !held {
            self.shell.status_help = page::hovered_help(&self.shell.gui, self.shell.gui.hovered());
        }
    }

    /// The caller routes all pointer messages here while this parent is topmost.
    pub fn shell_mouse_down(&mut self, x: i32, y: i32, layout: &LauncherOptionsLayout) {
        self.shell_sync(layout);
        let down = InputEvent::PointerDown {
            x,
            y,
            button: MouseButton::Left,
        };
        if self.shell_list_open() {
            // ComboDropWin 0x0060E4E9..0x0060E500 plays Rules+0x1A8
            // (GUIComboCloseSound) before selection or outside dismissal.
            self.shell.input(down);
            self.shell_events(layout);
            self.shell.status_help = None;
            return;
        }
        if self.shell.held_slider().is_some() {
            return;
        }
        self.shell_pointer_moved(x, y);
        self.shell.input(down);
        self.shell_events(layout);
    }

    /// Scroll an open drop-down with the mouse wheel; true when a list took it.
    pub fn shell_mouse_wheel(
        &mut self,
        lines: f32,
        x: i32,
        y: i32,
        layout: &LauncherOptionsLayout,
    ) -> bool {
        if lines == 0.0 || !self.shell_list_open() {
            return false;
        }
        self.shell_sync(layout);
        let handled = crate::ui::shell::page::wheel_popup(&mut self.shell.gui, lines, x, y, 0);
        self.shell_events(layout);
        handled
    }

    pub fn shell_mouse_move(&mut self, x: i32, y: i32, layout: &LauncherOptionsLayout) {
        self.shell_sync(layout);
        self.shell_pointer_moved(x, y);
        self.shell_events(layout);
    }

    pub fn shell_mouse_up(&mut self, x: i32, y: i32, layout: &LauncherOptionsLayout) {
        self.shell_sync(layout);
        let up = InputEvent::PointerUp {
            x,
            y,
            button: MouseButton::Left,
        };
        // A slider lets go before the hit test runs again; a button's release
        // still sees its own capture.
        if self.shell.held_slider().is_some() {
            self.shell.input(up);
            self.shell_pointer_moved(x, y);
        } else {
            self.shell_pointer_moved(x, y);
            self.shell.input(up);
        }
        self.shell_events(layout);
    }

    /// What the tree's widgets did, in order ([`page::page_events`]): their
    /// cues wait for the host, and the dialog acts on the rest. gamemd-derived:
    /// ordinary `0xD5` owner-draw buttons emit `GUIMainButtonSound` on
    /// admitted primary mouse-down; `OptionsClass__ShowLauncherDialog @
    /// 0x0055FC80` observes the distinct Back/Keyboard result only on the
    /// later activation release. Like gamemd's combo owner `0x00617250`, a
    /// press on a list emits GUIComboOpen first.
    fn shell_events(&mut self, layout: &LauncherOptionsLayout) {
        let raw = self.shell.gui.drain_events();
        for event in page::page_events(&self.shell.gui, raw) {
            let id = match event {
                PageEvent::Cue(cue) => {
                    self.pending_cues.push(cue);
                    continue;
                }
                PageEvent::Toggled(id, _)
                | PageEvent::Picked(id, _)
                | PageEvent::Slid { id, .. }
                | PageEvent::Activated(id) => id,
                _ => continue,
            };
            // A page switch earlier in the batch leaves no control here.
            let Some(control) = self.shell.control(id) else {
                continue;
            };
            match (event, control) {
                (PageEvent::Toggled(_, on), Control::Setting(Setting::Checkbox(id))) => {
                    self.set_checkbox(id, on)
                }
                (PageEvent::Slid { value, .. }, Control::Setting(Setting::Slider(id))) => {
                    if let Ok(position) = u8::try_from(value - id.value_base()) {
                        self.set_trackbar_position(id, position);
                    }
                }
                (PageEvent::Picked(_, row), Control::Setting(Setting::List(combo))) => {
                    let picks = self.shell_list(combo, layout).picks;
                    let row = usize::try_from(row).ok();
                    if let Some(pick) = row.and_then(|row| picks.into_iter().nth(row)) {
                        self.publish(pick);
                    }
                }
                (PageEvent::Activated(_), Control::Button(id)) => self.activate_button(id),
                _ => {}
            }
        }
    }

    /// A button's release over itself.
    fn activate_button(&mut self, id: LauncherButton) {
        let event = match id {
            LauncherButton::Exit(result) => return self.request_result(result),
            LauncherButton::Category(category) => return self.select_category(category),
            LauncherButton::InGameBack if self.category == Category::GameControls => {
                return self.request_result(LauncherParentResult::Back);
            }
            LauncherButton::InGameBack => return self.select_category(Category::GameControls),
            LauncherButton::CheckForUpdates => return self.request_update_check(),
            LauncherButton::EditLayout => LauncherOptionsEvent::EditLayoutRequested,
            #[cfg(target_os = "android")]
            LauncherButton::ResetPlacementOffset => {
                for (axis, value) in LauncherTrackbarId::OFFSET_AXES
                    .into_iter()
                    .zip(super::DEFAULT_PLACEMENT_OFFSET)
                {
                    self.set_trackbar_position(axis, (value - axis.value_base()) as u8);
                }
                return;
            }
            LauncherButton::SetWindowSize => LauncherOptionsEvent::SetWindowSizeRequested,
            LauncherButton::InGameKeyboard => LauncherOptionsEvent::InGameKeyboardRequested,
            LauncherButton::InGameSound => LauncherOptionsEvent::InGameSoundRequested,
            LauncherButton::InGameExperimental => {
                return self.select_category(Category::Experimental);
            }
        };
        self.pending_events.push(event);
    }
}

/// An open list, for tests: one row per choice, in order.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LauncherComboPopup {
    pub combo: LauncherComboId,
    pub rect: RectPx,
    pub row_height: i32,
    pub rows: usize,
    pub selected: usize,
    pub hovered: Option<usize>,
}

#[cfg(test)]
impl LauncherComboPopup {
    pub fn row_rect(self, row: usize) -> RectPx {
        let y = self.rect.y + row as i32 * self.row_height;
        RectPx::new(self.rect.x, y, self.rect.w, self.row_height)
    }
}

#[cfg(test)]
impl OptionsDialogState {
    pub fn shell_trackbar_thumb_left(
        &self,
        id: LauncherTrackbarId,
        window: RectPx,
        scale: ShellScale,
    ) -> i32 {
        let range = vera20k_gui::shell::trackbar::TrackbarRange {
            reserve: id.plaque_reserve(),
            ..vera20k_gui::shell::trackbar::TrackbarRange::new(
                0,
                i32::from(self.trackbar_maximum(id)),
                1,
            )
        };
        range.thumb_left_in(i32::from(self.trackbar_position(id)), window, scale)
    }

    /// The slider holding the mouse, and whether it follows the pointer.
    #[cfg(test)]
    pub fn shell_trackbar_hold(&self) -> Option<(LauncherTrackbarId, bool)> {
        self.shell
            .held_slider()
            .map(|id| (id, self.shell.gui.dragging()))
    }

    /// The open list as the tree hangs it, and the row its face showed.
    pub fn shell_popup(&self, _: &LauncherOptionsLayout) -> Option<LauncherComboPopup> {
        let node = self.shell.gui.popup()?;
        let Some(Control::Setting(Setting::List(combo))) = self.shell.control_of(node) else {
            return None;
        };
        let open = self.shell.gui.combo_drop_down(node)?;
        let selected = match self.shell.gui.get(node, Prop::Selected) {
            Ok(Some(Value::Int(row))) => *row as usize,
            _ => 0,
        };
        Some(LauncherComboPopup {
            combo,
            rect: open.popup.rect,
            row_height: open.popup.row_height,
            rows: open.popup.total,
            selected,
            hovered: open.hot_row,
        })
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::main_menu_dialogs::options::{
        DisplayChoice, DisplayTarget, LauncherOptionsFrameOutput, LauncherOptionsLabels,
        LauncherOptionsValues,
    };
    use crate::ui::shell::pause_menu::{PauseMenuLayout, PauseMenuTemplate, pause_menu_layout};

    fn state() -> OptionsDialogState {
        OptionsDialogState::new(
            LauncherOptionsLabels::resolve(&|_| None),
            LauncherOptionsValues::default(),
            Zoom::Auto,
            true,
            vec![
                DisplayChoice {
                    id: "\\\\.\\DISPLAY1".to_owned(),
                    width: 1920,
                    height: 1080,
                    refresh_millihertz: Some(60_000),
                },
                DisplayChoice {
                    id: "\\\\.\\DISPLAY2".to_owned(),
                    width: 2560,
                    height: 1440,
                    refresh_millihertz: Some(144_000),
                },
            ],
            DisplayTarget::Auto,
        )
    }

    /// A category's page in the retail 800x600 window.
    fn page(category: Category) -> LauncherOptionsLayout {
        LauncherOptionsLayout::new(800, 600, category)
    }

    fn checkbox(layout: &LauncherOptionsLayout, id: LauncherCheckboxId) -> RectPx {
        layout
            .checkbox_rect(id)
            .unwrap_or_else(|| panic!("{id:?} on the {:?} page", layout.category))
    }

    fn button(layout: &LauncherOptionsLayout, id: LauncherButton) -> RectPx {
        layout
            .button_rect(id)
            .unwrap_or_else(|| panic!("{id:?} on the {:?} page", layout.category))
    }

    fn trackbars(layout: &LauncherOptionsLayout) -> Vec<(LauncherTrackbarId, RectPx)> {
        let slider = |(setting, rect)| match setting {
            Setting::Slider(id) => Some((id, rect)),
            _ => None,
        };
        layout.settings().filter_map(slider).collect()
    }

    fn combos(layout: &LauncherOptionsLayout) -> Vec<(LauncherComboId, RectPx)> {
        let list = |(setting, rect)| match setting {
            Setting::List(id) => Some((id, rect)),
            _ => None,
        };
        layout.settings().filter_map(list).collect()
    }

    fn labels(layout: &LauncherOptionsLayout) -> Vec<(RectPx, PageLabel)> {
        let label = |&(control, rect): &(Control, RectPx)| match control {
            Control::Label(label) => Some((rect, label)),
            _ => None,
        };
        layout.controls.iter().filter_map(label).collect()
    }

    /// The status help after the pointer moves to `(x, y)`.
    fn help_at(
        state: &mut OptionsDialogState,
        x: i32,
        y: i32,
        layout: &LauncherOptionsLayout,
    ) -> Option<String> {
        state.shell_mouse_move(x, y, layout);
        state.shell_status_help().map(str::to_owned)
    }

    fn disjoint(a: RectPx, b: RectPx) -> bool {
        a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y
    }

    /// The launcher page's Mods stands on the tile right above Main Menu,
    /// and a press there opens Mods.
    #[test]
    fn launcher_mods_slot_and_gui_hit_rect_are_next_to_main_menu() {
        for (w, h) in [(640, 480), (800, 600), (1536, 1152)] {
            let layout = LauncherOptionsLayout::responsive(w, h, Category::LauncherMain);
            let mods = LauncherButton::Exit(LauncherParentResult::Mods);
            assert_eq!(layout.button_rect(mods).is_some(), HAS_MODS);
            if let Some(rect) = layout.button_rect(mods) {
                let back = button(&layout, LauncherButton::Exit(LauncherParentResult::Back));
                assert_eq!((rect.x, rect.y + rect.h, rect.w), (back.x, back.y, back.w));
                let mut dialog = state();
                dialog.shell_mouse_down(rect.x + 4, rect.y + 4, &layout);
                dialog.shell_mouse_up(rect.x + 4, rect.y + 4, &layout);
                assert_eq!(
                    dialog.drain_output().result,
                    Some(LauncherParentResult::Mods)
                );
            }
        }
    }

    #[test]
    fn options_leave_difficulty_to_campaigns_and_only_show_gameplay_for_queues() {
        use crate::util::play_profiles::{MenuPlan, OptionsControlKey, UiElement};
        use LauncherCheckboxId as Check;
        use LauncherTrackbarId as Slider;

        assert!(!super::super::ROWS.iter().any(|row| row.id == "Difficulty"));
        let queues = [
            (OptionsControlKey::ShiftQueue, Check::ShiftQueue),
            (
                OptionsControlKey::BuildingProductionQueue,
                Check::BuildingProductionQueue,
            ),
        ];
        for plan in [
            MenuPlan::simple(),
            MenuPlan::simple().with_element(UiElement::Options(queues[0].0)),
            MenuPlan::simple().with_element(UiElement::Options(queues[1].0)),
            MenuPlan::full(),
            MenuPlan::full()
                .without_element(UiElement::Options(queues[0].0))
                .without_element(UiElement::Options(queues[1].0)),
        ] {
            for layout in [
                LauncherOptionsLayout::responsive_with_plan(
                    640,
                    480,
                    Category::LauncherMain,
                    plan,
                    false,
                ),
                LauncherOptionsLayout::responsive_with_plan(
                    800,
                    600,
                    Category::LauncherMain,
                    plan,
                    false,
                ),
                LauncherOptionsLayout::wide_with_plan(
                    1280,
                    720,
                    Category::LauncherMain,
                    plan,
                    false,
                )
                .unwrap(),
            ] {
                let section = |cat| layout.rect(Control::Label(PageLabel::Section(cat)));
                let gameplay = section(Category::Gameplay);
                assert_eq!(
                    gameplay.is_some(),
                    queues.iter().any(|&(key, _)| plan.shows_option(key))
                );
                for (key, check) in queues {
                    assert_eq!(
                        layout.checkbox_rect(check).is_some(),
                        plan.shows_option(key)
                    );
                    if let Some(rect) = layout.checkbox_rect(check) {
                        let heading = gameplay.unwrap();
                        assert!(heading.y + heading.h <= rect.y);
                        assert!(disjoint(rect, section(Category::Interface).unwrap()));
                    }
                }
                let sliders: Vec<_> = trackbars(&layout).into_iter().map(|(id, _)| id).collect();
                assert_eq!(
                    sliders,
                    [
                        Slider::Detail,
                        Slider::Scroll,
                        Slider::Score,
                        Slider::Sound,
                        Slider::Voice
                    ]
                );
                assert!(layout.trackbar_rect(Slider::Voice).unwrap().y < layout.status_help.y);
                if layout.is_wide() {
                    assert_eq!(
                        section(Category::Display).unwrap().y,
                        section(Category::Interface).unwrap().y
                    );
                }
                let settings: Vec<_> = layout.settings().collect();
                for (i, (a, rect)) in settings.iter().enumerate() {
                    for (b, other) in &settings[i + 1..] {
                        assert!(
                            disjoint(*rect, *other),
                            "{a:?} {rect:?} overlaps {b:?} {other:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn launcher_main_aligns_display_columns_and_centers_the_volume_captions() {
        use LauncherCheckboxId as Check;
        use LauncherComboId as Combo;
        use LauncherTrackbarId as Slider;

        for (w, h) in [(800, 600), (1600, 1200)] {
            let layout = LauncherOptionsLayout::responsive(w, h, Category::LauncherMain);
            let mut dialog = state();
            dialog.select_category(Category::LauncherMain);
            let fullscreen = checkbox(&layout, Check::FullScreen);
            let lock = checkbox(&layout, Check::LockCursor);
            let shape = checkbox(&layout, Check::OriginalShape);
            assert_eq!(fullscreen.x, lock.x);
            assert_eq!(fullscreen.x, shape.x);
            assert!(fullscreen.y + fullscreen.h <= lock.y && lock.y + lock.h <= shape.y);
            if super::super::HAS_VSYNC {
                let vsync = checkbox(&layout, Check::VSync);
                assert_eq!(vsync.x, fullscreen.x);
                assert!(fullscreen.y + fullscreen.h <= vsync.y && vsync.y + vsync.h <= lock.y);
                dialog.shell_mouse_down(vsync.x + 2, vsync.y + 2, &layout);
                dialog.shell_mouse_up(vsync.x + 2, vsync.y + 2, &layout);
                assert!(matches!(
                    dialog.drain_output().events.as_slice(),
                    [LauncherOptionsEvent::Toggled(Check::VSync, _)]
                ));
            }

            let labels = labels(&layout);
            let gameplay = labels
                .iter()
                .find(|(_, label)| *label == PageLabel::Section(Category::Gameplay))
                .unwrap()
                .0;
            let zoom = layout.combo_rect(Combo::Zoom).unwrap();
            let mut previous = zoom;
            for id in [Combo::Display, Combo::GraphicsApi] {
                if let Some(rect) = layout.combo_rect(id) {
                    assert_eq!((rect.x, rect.w), (zoom.x, zoom.w));
                    assert!(previous.y + previous.h <= rect.y);
                    previous = rect;
                }
            }
            assert!(previous.y + previous.h < gameplay.y);
            assert_eq!(layout.trackbar_rect(Slider::Scroll).unwrap().x, zoom.x);

            let wanted = dialog.shell_wanted(&layout);
            let [score, sound, voice] = [Slider::Score, Slider::Sound, Slider::Voice].map(|id| {
                let setting = Setting::Slider(id);
                let label = PageLabel::Caption(setting);
                let track = layout.trackbar_rect(id).unwrap();
                let caption = labels.iter().find(|(_, l)| *l == label).unwrap().0;
                assert_eq!((caption.x, caption.w), (track.x, track.w));
                assert_eq!(dialog.page_label(&layout, label).1, ShellAlign::H_CENTER);
                let (_, node) = wanted
                    .iter()
                    .find(|(control, _)| *control == Control::Setting(setting))
                    .unwrap();
                assert!(node.props.contains(&(Prop::ShowValue, Value::Bool(true))));
                track
            });
            assert_eq!((score.w, score.y), (sound.w, sound.y));
            assert_eq!((score.w, score.y), (voice.w, voice.y));
            assert_eq!(sound.x - score.x, voice.x - sound.x);
            let thumb = dialog.shell_trackbar_thumb_left(Slider::Sound, sound, layout.scale);
            dialog.shell_mouse_down(sound.x + thumb + 5, sound.y + sound.h - 3, &layout);
            assert_eq!(dialog.shell_trackbar_hold(), Some((Slider::Sound, true)));
            dialog.shell_mouse_up(sound.x + thumb + 5, sound.y + sound.h - 3, &layout);
        }
    }

    #[test]
    fn copilot_controls_follow_installed_files_and_prior_permission() {
        use LauncherCheckboxId::AutomationAllowed;
        use LauncherComboId::Copilot;
        let label = Control::Label(PageLabel::Localized("VERA:Copilot"));
        let picker = Control::Setting(Setting::List(Copilot));
        let permission = Control::Setting(Setting::Checkbox(AutomationAllowed));
        for layout in [
            page(Category::Extensions),
            LauncherOptionsLayout::responsive(1280, 720, Category::Extensions),
            LauncherOptionsLayout::wide(1920, 1080, Category::Extensions).unwrap(),
        ] {
            let mut dialog = state();
            dialog.select_category(Category::Extensions);
            let contains = |dialog: &OptionsDialogState, control| {
                dialog.shell.built.iter().any(|(id, _)| *id == control)
            };
            let face = layout.combo_rect(Copilot).unwrap();
            for saved in ["", "Removed.wasm"] {
                dialog.set_copilots(vec![], saved.into());
                dialog.shell_sync(&layout);
                assert!(!contains(&dialog, label));
                assert!(!contains(&dialog, picker));
                assert!(!contains(&dialog, permission));
                dialog.shell_mouse_down(face.x + 5, face.y + 5, &layout);
                dialog.shell_mouse_up(face.x + 5, face.y + 5, &layout);
                assert!(!dialog.shell_list_open());
                assert!(dialog.drain_output().events.is_empty());
            }

            // A different module or a grant the player can revoke needs only the checkbox.
            for (other, granted) in [(true, false), (false, true)] {
                dialog.set_other_automation(other);
                dialog.values[AutomationAllowed] = granted;
                dialog.shell_sync(&layout);
                assert!(contains(&dialog, permission));
                assert!(!contains(&dialog, picker));
                assert!(!contains(&dialog, label));
            }
            dialog.values[AutomationAllowed] = false;
            dialog.set_copilots(vec!["Helper.wasm".into()], "Removed.wasm".into());
            dialog.shell_sync(&layout);
            assert!(contains(&dialog, label));
            assert!(contains(&dialog, picker));
            assert!(contains(&dialog, permission));
            assert_eq!(dialog.copilot(), "");
            assert_eq!(dialog.copilot_choices(), ["", "Helper.wasm"]);
            dialog.set_copilots(vec!["Helper.wasm".into()], "HELPER.wasm".into());
            assert_eq!(dialog.copilot(), "Helper.wasm");

            dialog.set_copilots(vec![], "Helper.wasm".into());
            dialog.shell_sync(&layout);
            assert!(!contains(&dialog, label));
            assert!(!contains(&dialog, picker));
            assert!(!contains(&dialog, permission));
        }
    }

    #[test]
    fn launcher_extensions_align_each_group_and_keep_dropdowns_clear() {
        use LauncherComboId::{Ares, Copilot, HdLook, Kratos, Npatch, Phobos};

        for (w, h) in [(800, 600), (1920, 1080)] {
            let layout = LauncherOptionsLayout::responsive(w, h, Category::Extensions);
            let [ares, kratos, npatch, phobos, hd, copilot] =
                [Ares, Kratos, Npatch, Phobos, HdLook, Copilot]
                    .map(|id| layout.combo_rect(id).unwrap());
            assert_eq!((ares.x, ares.w), (npatch.x, npatch.w));
            assert_eq!((npatch.x, npatch.w), (phobos.x, phobos.w));
            assert_eq!((kratos.x, kratos.w), (hd.x, hd.w));
            assert_eq!((ares.y, ares.w), (kratos.y, kratos.w));
            assert!(ares.x + ares.w < kratos.x && ares.y + ares.h < npatch.y);
            assert!(npatch.y + npatch.h < phobos.y);
            assert_eq!((copilot.x, copilot.w), (hd.x, hd.w));
            assert_eq!((copilot.y, copilot.h), (phobos.y, phobos.h));
            let checks: Vec<_> = layout
                .settings()
                .filter_map(|(setting, rect)| match setting {
                    Setting::Checkbox(id) => Some((id, rect)),
                    _ => None,
                })
                .collect();
            assert_eq!(
                checks.len(),
                1 + 4 * usize::from(cfg!(target_os = "android"))
            );
            for (id, rect) in checks {
                if id == LauncherCheckboxId::AutomationAllowed {
                    assert!(rect.y >= copilot.y + copilot.h);
                    #[cfg(target_os = "android")]
                    assert!(disjoint(
                        rect,
                        button(&layout, LauncherButton::ResetPlacementOffset)
                    ));
                    continue;
                }
                #[cfg(target_os = "android")]
                if id == LauncherCheckboxId::ClassicTouch {
                    assert_eq!(rect.x, phobos.x);
                    assert!(rect.y >= phobos.y + phobos.h);
                    assert!(disjoint(
                        rect,
                        button(&layout, LauncherButton::ResetPlacementOffset)
                    ));
                    for axis in LauncherTrackbarId::OFFSET_AXES {
                        let track = layout.trackbar_rect(axis).unwrap();
                        assert!(track.y + track.h <= layout.status_help.y);
                    }
                    continue;
                }
                assert_eq!((rect.x, rect.w), (hd.x, hd.w), "{id:?}");
                assert!(npatch.y <= rect.y && rect.y + rect.h < hd.y);
            }

            for (id, face) in [
                (Ares, ares),
                (Kratos, kratos),
                (Npatch, npatch),
                (Phobos, phobos),
                (HdLook, hd),
                (Copilot, copilot),
            ] {
                let mut dialog = state();
                dialog.select_category(Category::Extensions);
                dialog.values.hd_look_available = true;
                // More than fit, so the list must stop at its neighbours.
                let files = (1..=9).map(|n| format!("copilot_{n}.wasm")).collect();
                dialog.set_copilots(files, "copilot_2.wasm".to_owned());
                dialog.shell_mouse_down(face.x + face.w / 2, face.y + face.h / 2, &layout);
                let popup = dialog.shell_popup(&layout).unwrap();
                assert_eq!(popup.combo, id);
                assert!(popup.rect.y + popup.rect.h <= layout.status_help.y);
                #[cfg(target_os = "android")]
                assert!(disjoint(
                    popup.rect,
                    button(&layout, LauncherButton::ResetPlacementOffset)
                ));
                for (other, rect) in layout.settings() {
                    if other != Setting::List(id) {
                        assert!(
                            disjoint(popup.rect, rect),
                            "{id:?} dropdown overlaps {other:?}"
                        );
                    }
                }
                let first = popup.row_rect(0);
                dialog.shell_mouse_down(first.x + 2, first.y + 2, &layout);
                assert!(dialog.shell_popup(&layout).is_none());
                assert_eq!(dialog.drain_output().events.len(), 1);
            }
        }
    }

    /// Without an HD art pack the list holds Off alone, and picking it changes
    /// nothing: saved, it would keep a later pack off.
    #[test]
    fn picking_off_without_an_hd_art_pack_is_no_choice() {
        let id = LauncherComboId::HdLook;
        let layout = LauncherOptionsLayout::responsive(800, 600, Category::Extensions);
        let face = layout.combo_rect(id).unwrap();
        let mut dialog = state();
        dialog.select_category(Category::Extensions);
        assert!(!dialog.values.hd_look_available);
        let list = dialog.shell_list(id, &layout);
        assert_eq!(list.rows, [super::super::HdLook::Off.label()]);
        assert_eq!((list.shown, &list.face), (Some(0), &list.rows[0]));

        dialog.shell_mouse_down(face.x + face.w / 2, face.y + face.h / 2, &layout);
        let popup = dialog.shell_popup(&layout).unwrap();
        assert_eq!(popup.combo, id);
        let off = popup.row_rect(0);
        dialog.shell_mouse_down(off.x + 2, off.y + 2, &layout);
        assert!(dialog.shell_popup(&layout).is_none());
        assert!(dialog.drain_output().events.is_empty());
    }

    #[test]
    fn launcher_graphics_api_keeps_its_saved_choice_and_opens_from_its_new_face() {
        use super::super::GraphicsApi;

        for (w, h) in [(800, 600), (1600, 1200)] {
            let layout = LauncherOptionsLayout::responsive(w, h, Category::LauncherMain);
            let combo = LauncherComboId::GraphicsApi;
            let face = layout.combo_rect(combo);
            assert_eq!(face.is_some(), super::super::HAS_GRAPHICS_API);
            let Some(face) = face else { continue };
            let saved = GraphicsApi::choices()[1];
            let mut dialog = state();
            dialog.select_category(Category::LauncherMain);
            dialog.values.graphics_api = saved;
            let list = dialog.shell_list(combo, &layout);
            assert_eq!(list.face, saved.label());
            assert_eq!(list.rows.len(), GraphicsApi::choices().len());

            dialog.shell_mouse_down(face.x + 4, face.y + face.h / 2, &layout);
            let popup = dialog.shell_popup(&layout).unwrap();
            assert_eq!((popup.combo, popup.selected), (combo, 1));
            dialog.drain_output();
            let auto = popup.row_rect(0);
            dialog.shell_mouse_down(auto.x + 4, auto.y + auto.h / 2, &layout);
            assert_eq!(dialog.values.graphics_api, GraphicsApi::Auto);
            assert_eq!(
                dialog.drain_output().events,
                [LauncherOptionsEvent::GraphicsApiSelected(GraphicsApi::Auto)]
            );
        }
    }

    #[test]
    fn enhancements_give_both_slider_tracks_the_same_value_reserve() {
        use LauncherTrackbarId::{HouseColorStrength, SidebarColumns};
        let layout = page(Category::Enhancements);
        let rect = |id| {
            layout
                .controls
                .iter()
                .find(|(control, _)| *control == Control::Setting(Setting::Slider(id)))
                .unwrap()
                .1
        };
        assert_eq!(
            (rect(SidebarColumns).x, rect(SidebarColumns).w),
            (rect(HouseColorStrength).x, rect(HouseColorStrength).w)
        );
        let dialog = state();
        for id in [SidebarColumns, HouseColorStrength] {
            let controls = dialog.shell_wanted(&layout);
            let (_, node) = controls
                .iter()
                .find(|(control, _)| *control == Control::Setting(Setting::Slider(id)))
                .unwrap();
            assert!(node.props.contains(&(Prop::ShowValue, Value::Bool(true))));
        }
    }

    #[test]
    fn enhancements_compensation_slider_fits_without_overlap() {
        use LauncherTrackbarId::EvaNotificationCompensation;

        let layout = LauncherOptionsLayout::new(800, 600, Category::Enhancements);
        let track = layout.trackbar_rect(EvaNotificationCompensation).unwrap();
        let step_label = layout
            .controls
            .iter()
            .find(|(control, _)| {
                *control == Control::Label(PageLabel::Step(EvaNotificationCompensation))
            })
            .unwrap()
            .1;
        assert!(
            step_label.y >= track.y + track.h,
            "compensation value label should sit below the slider track"
        );
        assert!(
            step_label.y + step_label.h <= layout.status_help.y,
            "compensation value label overlaps status_help"
        );
        assert!(
            track.y + track.h <= layout.status_help.y,
            "compensation slider track overlaps status_help"
        );
        for (other, rect) in layout.settings() {
            if other != Setting::Slider(EvaNotificationCompensation) {
                assert!(
                    disjoint(track, rect),
                    "{other:?} overlaps EvaNotificationCompensation at 800x600"
                );
            }
        }

        let compact = LauncherOptionsLayout::responsive(640, 480, Category::Enhancements);
        let compact_track = compact.trackbar_rect(EvaNotificationCompensation).unwrap();
        assert!(
            compact_track.y + compact_track.h <= compact.status_help.y,
            "compensation slider track overlaps status_help at 640x480"
        );
        for (other, rect) in compact.settings() {
            if other != Setting::Slider(EvaNotificationCompensation) {
                assert!(
                    disjoint(compact_track, rect),
                    "{other:?} overlaps EvaNotificationCompensation at 640x480"
                );
            }
        }
    }

    #[test]
    fn wheel_zoom_sliders_place_cleanly_format_values_and_emit_events() {
        use LauncherOptionsEvent as Event;
        use LauncherTrackbarId::{WheelZoomSmoothness, WheelZoomStep};

        let mut dialog = state();
        assert_eq!(dialog.wheel_zoom_step(), 4);
        assert_eq!(dialog.wheel_zoom_smoothness(), 6);
        assert_eq!(dialog.slider_step(WheelZoomStep), "4%");
        assert_eq!(dialog.slider_step(WheelZoomSmoothness), "6");

        dialog.set_trackbar_position(WheelZoomStep, 9);
        dialog.set_trackbar_position(WheelZoomSmoothness, 0);
        assert_eq!(dialog.wheel_zoom_step(), 10);
        assert_eq!(dialog.wheel_zoom_smoothness(), 0);
        assert_eq!(dialog.slider_step(WheelZoomStep), "10%");
        assert_eq!(dialog.slider_step(WheelZoomSmoothness), "0");
        assert_eq!(
            dialog.drain_output().events,
            [
                Event::WheelZoomStepChanged(10),
                Event::WheelZoomSmoothnessChanged(0),
            ]
        );

        let enhancements = page(Category::Enhancements);
        let controls = in_game((640, 480), Category::Controls, false);
        for layout in [&enhancements, &controls] {
            let step = layout.trackbar_rect(WheelZoomStep).unwrap();
            let smooth = layout.trackbar_rect(WheelZoomSmoothness).unwrap();
            assert!(disjoint(step, smooth));
            assert!(step.y + step.h <= layout.status_help.y);
            assert!(smooth.y + smooth.h <= layout.status_help.y);
            for (other, rect) in layout.settings() {
                if !matches!(
                    other,
                    Setting::Slider(WheelZoomStep | WheelZoomSmoothness)
                ) {
                    assert!(disjoint(step, rect), "{other:?} overlaps WheelZoomStep");
                    assert!(
                        disjoint(smooth, rect),
                        "{other:?} overlaps WheelZoomSmoothness"
                    );
                }
            }
        }
        let wanted = dialog.shell_wanted(&enhancements);
        for id in [WheelZoomStep, WheelZoomSmoothness] {
            let (_, node) = wanted
                .iter()
                .find(|(control, _)| *control == Control::Setting(Setting::Slider(id)))
                .unwrap();
            assert!(node.props.contains(&(Prop::ShowValue, Value::Bool(true))));
            if id == WheelZoomStep {
                assert!(
                    node.props
                        .contains(&(Prop::Text, Value::Text("10%".to_owned())))
                );
            }
        }

        // Hiding MouseWheelZoom via MenuPlan hides both wheel-zoom tuning
        // sliders on Enhancements and in-game Controls.
        let hidden = MenuPlan::full().without_element(
            crate::util::play_profiles::UiElement::Options(OptionsControlKey::MouseWheelZoom),
        );
        let enh_hidden =
            LauncherOptionsLayout::new_with_plan(800, 600, Category::Enhancements, hidden, true);
        let menu = in_game_menu((640, 480), Category::Controls, PauseMenuTemplate::Offline);
        let ctrl_hidden = LauncherOptionsLayout::in_game_with_plan(
            (640, 480),
            menu.page_column(),
            Category::Controls,
            menu.template,
            false,
            true,
            (1920, 1080),
            hidden,
        );
        for layout in [&enh_hidden, &ctrl_hidden] {
            assert!(layout.trackbar_rect(WheelZoomStep).is_none());
            assert!(layout.trackbar_rect(WheelZoomSmoothness).is_none());
        }

        // Verify the Android two-column Controls split directly on all hosts:
        // Scroll + 8 checkboxes + two 150-DLU offset sliders (represented by
        // Score/Sound with the same plaque_reserve() == 50) + LockCursor +
        // Reset button, at both 640x480 in-game and 800x600 launcher sizes.
        use LauncherCheckboxId as Check;
        use LauncherTrackbarId as Slider;
        let android_like_rows = [
            Setting::Slider(Slider::Scroll),
            Setting::Checkbox(Check::RightClickOrders),
            Setting::Checkbox(Check::MinimapBeacons),
            Setting::Checkbox(Check::MouseWheelZoom),
            Setting::Slider(WheelZoomStep),
            Setting::Slider(WheelZoomSmoothness),
            Setting::Checkbox(Check::ScrollWheelQueue),
            Setting::Checkbox(Check::Tooltips),
            Setting::Checkbox(Check::TargetLines),
            Setting::Checkbox(Check::ShowHidden),
            Setting::Checkbox(Check::AutoRepair),
            Setting::Slider(Slider::Score),
            Setting::Slider(Slider::Sound),
            Setting::Checkbox(Check::LockCursor),
        ];
        for (size, first_row, status_y, px_fn) in [
            (
                (640, 480),
                IN_GAME_FIRST_ROW,
                in_game_shell::status_line_rect(480).y,
                Box::new(|r| in_game_shell::ordinary_child_rect(r, 640, 480))
                    as Box<dyn Fn(RectPx) -> RectPx>,
            ),
            (
                (800, 600),
                FIRST_ROW,
                dlu_rect(2, 355, 303, 12).y,
                Box::new(|r| r) as Box<dyn Fn(RectPx) -> RectPx>,
            ),
        ] {
            let mut placed = Vec::new();
            let end = layout_page_settings(
                &mut placed,
                Category::Controls,
                &android_like_rows,
                first_row,
                true,
                &*px_fn,
            );
            // Include the Android Reset button below the primary column.
            placed.push((
                Control::Button(LauncherButton::EditLayout),
                px_fn(dlu_rect(ROW_X, end + 6, 83, 15)),
            ));
            for (i, (a, ra)) in placed.iter().enumerate() {
                assert!(
                    ra.x >= 0
                        && ra.y >= 0
                        && ra.x + ra.w <= size.0 - 168
                        && ra.y + ra.h <= status_y,
                    "Android Controls {a:?} out of bounds at {size:?}: {ra:?} (status_y={status_y})"
                );
                for (b, rb) in &placed[i + 1..] {
                    assert!(
                        disjoint(*ra, *rb),
                        "Android Controls {a:?} {ra:?} overlaps {b:?} {rb:?} at {size:?}"
                    );
                }
            }
        }
    }

    /// The pause menu the app would build for this settings page.
    fn in_game_menu(
        (width, height): (i32, i32),
        category: Category,
        template: PauseMenuTemplate,
    ) -> PauseMenuLayout {
        let mut menu = pause_menu_layout(
            width,
            height,
            in_game_shell::allied_fixture_layout(width, height),
            [125, 25],
            template,
        );
        menu.show_options_column();
        if category == Category::Gameplay {
            menu.raise_internet_group();
        } else {
            menu.internet = None;
        }
        menu
    }

    /// A page on the in-game menu in a shell of `size` pixels.
    fn in_game(size: (i32, i32), category: Category, internet: bool) -> LauncherOptionsLayout {
        let template = if internet {
            PauseMenuTemplate::Internet
        } else {
            PauseMenuTemplate::Offline
        };
        let menu = in_game_menu(size, category, template);
        LauncherOptionsLayout::in_game(
            size,
            menu.page_column(),
            category,
            menu.template,
            menu.internet.is_some(),
            true,
            (1920, 1080),
        )
    }

    fn click_in_game(
        dialog: &mut OptionsDialogState,
        id: LauncherButton,
        internet: bool,
    ) -> LauncherOptionsFrameOutput {
        let layout = in_game((640, 480), dialog.category(), internet);
        let rect = button(&layout, id);
        let (x, y) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
        dialog.shell_mouse_down(x, y, &layout);
        dialog.shell_mouse_up(x, y, &layout);
        dialog.drain_output()
    }

    #[cfg(target_os = "android")]
    #[test]
    fn classic_touch_reset_works_in_both_pause_menus() {
        use super::super::DEFAULT_PLACEMENT_OFFSET;
        use LauncherButton as B;
        use LauncherCheckboxId as Check;
        use LauncherOptionsEvent as Event;

        for internet in [false, true] {
            let mut dialog = state();
            dialog.set_in_game_controls(String::new(), Vec::new(), 0);
            dialog.select_category(Category::Controls);
            let layout = in_game((640, 480), Category::Controls, internet);
            assert!(layout.button_on_page(B::ResetPlacementOffset));
            assert!(!dialog.button_enabled(B::ResetPlacementOffset));
            dialog.set_checkbox(Check::TouchControls, false);
            dialog.set_checkbox(Check::ClassicTouch, true);
            for axis in LauncherTrackbarId::OFFSET_AXES {
                dialog.set_trackbar_position(axis, 0);
            }
            dialog.drain_output();
            let result = click_in_game(&mut dialog, B::ResetPlacementOffset, internet);
            assert_eq!(
                result.events.last(),
                Some(&Event::PlacementOffsetChanged(DEFAULT_PLACEMENT_OFFSET))
            );
            assert_eq!(
                click_in_game(&mut dialog, B::InGameKeyboard, internet).events,
                [Event::InGameKeyboardRequested]
            );
        }
    }

    #[test]
    fn game_controls_links_and_back_follow_the_visible_pages() {
        use LauncherButton as B;
        use LauncherOptionsEvent as Event;
        let mut dialog = state();
        dialog.set_in_game_controls(String::new(), Vec::new(), 0);
        dialog.select_category(Category::GameControls);
        let click = |dialog: &mut OptionsDialogState, id| click_in_game(dialog, id, false);
        let quick = in_game((640, 480), Category::GameControls, false);
        assert!(quick.trackbar_rect(LauncherTrackbarId::Score).is_none());
        assert_eq!(dialog.shell_button_label(B::InGameSound, &quick), "Sound");
        assert_eq!(
            dialog.shell_button_label(B::InGameKeyboard, &quick),
            "Keyboard"
        );
        assert!(quick.button_rect(B::SetWindowSize).is_none());
        assert_eq!(button(&quick, B::InGameSound).y, 227);
        assert_eq!(button(&quick, B::InGameKeyboard).y, 252);
        assert_eq!(
            click(&mut dialog, B::InGameSound).events,
            [Event::InGameSoundRequested]
        );
        assert_eq!(
            click(&mut dialog, B::InGameKeyboard).events,
            [Event::InGameKeyboardRequested]
        );

        click(&mut dialog, B::Category(Category::Interface));
        assert_eq!(dialog.category(), Category::Interface);
        let sidebar = in_game((640, 480), dialog.category(), false);
        assert!(sidebar.combo_rect(LauncherComboId::Sidebar).is_some());
        assert!(
            sidebar
                .combo_rect(LauncherComboId::SidebarColumns)
                .is_some()
        );
        assert!(sidebar.button_rect(B::EditLayout).is_some());
        assert_eq!(click(&mut dialog, B::InGameBack).result, None);
        assert_eq!(dialog.category(), Category::GameControls);

        click(&mut dialog, B::Category(Category::Display));
        assert_eq!(dialog.category(), Category::Display);
        if HAS_SET_WINDOW_SIZE {
            assert_eq!(
                click(&mut dialog, B::SetWindowSize).events,
                [Event::SetWindowSizeRequested]
            );
        }
        click(&mut dialog, B::Category(Category::Controls));
        assert_eq!(
            click(&mut dialog, B::InGameKeyboard).events,
            [Event::InGameKeyboardRequested]
        );
        assert_eq!(
            click(&mut dialog, B::InGameSound).events,
            [Event::InGameSoundRequested]
        );
        assert_eq!(click(&mut dialog, B::InGameBack).result, None);
        assert_eq!(
            click(&mut dialog, B::InGameBack).result,
            Some(LauncherParentResult::Back)
        );
    }

    #[test]
    fn game_controls_keeps_all_navigation_in_the_right_column() {
        use LauncherButton as B;
        let expected = [
            B::InGameSound,
            B::InGameKeyboard,
            B::Category(Category::Display),
            B::Category(Category::Gameplay),
            B::Category(Category::General),
            B::Category(Category::Interface),
            B::Category(Category::Controls),
        ];
        for size in [(640, 480), (800, 600), (1024, 768), (1920, 1080)] {
            for template in [
                PauseMenuTemplate::Offline,
                PauseMenuTemplate::Network,
                PauseMenuTemplate::Internet,
            ] {
                let menu = in_game_menu(size, Category::GameControls, template);
                let (back, rows) = menu.page_column().split_last().unwrap();
                for page in [
                    Category::GameControls,
                    Category::Interface,
                    Category::Controls,
                    Category::Display,
                    Category::Gameplay,
                    Category::General,
                    Category::Experimental,
                ] {
                    let layout = LauncherOptionsLayout::in_game(
                        size,
                        menu.page_column(),
                        page,
                        template,
                        false,
                        true,
                        (1920, 1080),
                    );
                    let buttons: Vec<_> = layout
                        .buttons()
                        .filter(|(id, _)| !layout.button_on_page(*id))
                        .collect();
                    let (last, tabs) = buttons.split_last().unwrap();
                    assert_eq!(*last, (B::InGameBack, *back));
                    let full = Category::ALL.map(B::Category);
                    let wanted: &[B] = match (template, page) {
                        (PauseMenuTemplate::Offline, _) => &expected,
                        (_, Category::GameControls) => &expected[..5],
                        _ => &full,
                    };
                    assert_eq!(tabs.len(), wanted.len());
                    for ((&tab, &id), &rect) in tabs.iter().zip(wanted).zip(rows) {
                        assert_eq!(tab, (id, rect));
                        assert!(rect.y + rect.h <= back.y);
                    }
                    if page == Category::GameControls {
                        assert_eq!(buttons.len(), layout.buttons().count());
                    }
                }
            }
        }
    }

    #[test]
    fn offline_tabs_switch_from_interface_to_mouse_without_leaving_game_controls() {
        use LauncherButton as B;
        let mut dialog = state();
        dialog.set_in_game_controls(String::new(), Vec::new(), 0);
        dialog.select_category(Category::GameControls);
        for (page, name, setting) in [
            (
                Category::Interface,
                "Interface",
                LauncherCheckboxId::HdRadar,
            ),
            (
                Category::Controls,
                if cfg!(target_os = "android") {
                    "Controls"
                } else {
                    "Mouse"
                },
                LauncherCheckboxId::RightClickOrders,
            ),
        ] {
            let id = B::Category(page);
            let before = in_game((640, 480), dialog.category(), false);
            assert_eq!(dialog.shell_button_label(id, &before), name);
            assert_eq!(click_in_game(&mut dialog, id, false).result, None);
            assert_eq!(dialog.category(), page);
            let after = in_game((640, 480), page, false);
            assert_eq!(dialog.shell_button_label(id, &after), name);
            assert!(dialog.shell_button_selected(id));
            assert!(after.checkbox_rect(setting).is_some());
        }
        click_in_game(&mut dialog, B::InGameBack, false);
        assert_eq!(dialog.category(), Category::GameControls);
    }

    #[test]
    fn offline_general_leaves_the_device_picker_accessible_beside_language() {
        use super::super::AudioOutputChoice;
        let layout = in_game((640, 480), Category::General, false);
        let id = LauncherComboId::AudioOutput;
        assert!(
            in_game((640, 480), Category::General, true)
                .combo_rect(id)
                .is_none()
        );
        if !Setting::List(id).available() {
            assert!(layout.combo_rect(id).is_none());
            return;
        }
        let mut dialog = state();
        dialog.select_category(Category::General);
        dialog.set_audio_outputs(
            vec![AudioOutputChoice {
                id: "test".into(),
                name: "Test speakers".into(),
                short: "Speakers".into(),
            }],
            None,
            String::new(),
        );
        let face = layout.combo_rect(id).unwrap();
        let language = layout.combo_rect(LauncherComboId::Language).unwrap();
        assert_eq!(face.y, language.y);
        assert!(language.x + language.w < face.x);
        dialog.shell_mouse_down(face.x + 5, face.y + 5, &layout);
        let popup = dialog.shell_popup(&layout).unwrap();
        assert_eq!(popup.combo, id);
        assert!(popup.rect.x >= 0 && popup.rect.x + popup.rect.w <= 640 - 168);
        let row = popup.row_rect(1);
        dialog.shell_mouse_down(row.x + 8, row.y + row.h / 2, &layout);
        assert_eq!(
            dialog.drain_output().events,
            [LauncherOptionsEvent::AudioOutputSelected("test".into())]
        );
    }

    #[test]
    fn game_controls_shortcuts_open_each_page_directly_and_back_returns_to_controls() {
        use LauncherButton as B;
        let mut dialog = state();
        dialog.set_in_game_controls(String::new(), Vec::new(), 0);
        dialog.select_category(Category::GameControls);
        for internet in [false, true] {
            for (category, label) in [
                (Category::Display, "Display"),
                (Category::Gameplay, "Gameplay"),
                (Category::General, "General"),
            ] {
                let shortcut = B::Category(category);
                let quick = in_game((640, 480), Category::GameControls, internet);
                assert_eq!(dialog.shell_button_label(shortcut, &quick), label);
                assert_eq!(click_in_game(&mut dialog, shortcut, internet).result, None);
                assert_eq!(dialog.category(), category);
                assert_eq!(
                    click_in_game(&mut dialog, B::InGameBack, internet).result,
                    None
                );
                assert_eq!(dialog.category(), Category::GameControls);
            }
        }
    }

    #[test]
    fn game_controls_keep_speed_labels_inline_and_hide_the_entire_unavailable_row() {
        use LauncherCheckboxId as Check;
        use LauncherTrackbarId as Slider;
        let size = (640, 480);
        let menu = in_game_menu(size, Category::GameControls, PauseMenuTemplate::Internet);
        for show_speed in [true, false] {
            let layout = LauncherOptionsLayout::in_game(
                size,
                menu.page_column(),
                Category::GameControls,
                menu.template,
                false,
                show_speed,
                (640, 480),
            );
            for id in [Slider::GameSpeed, Slider::Scroll] {
                let setting = Setting::Slider(id);
                let caption = layout.rect(Control::Label(PageLabel::Caption(setting)));
                let value = layout.rect(Control::Label(PageLabel::Step(id)));
                let track = layout.trackbar_rect(id);
                if id == Slider::GameSpeed && !show_speed {
                    assert_eq!((caption, track, value), (None, None, None));
                    continue;
                }
                let (left, track, right) = (caption.unwrap(), track.unwrap(), value.unwrap());
                assert!(left.x + left.w <= track.x && track.x + track.w <= right.x);
                assert!(left.y <= track.y && track.y < left.y + left.h);
                assert_eq!(left.y, right.y);
                assert!(left.x >= 0 && right.x + right.w <= size.0 - 168);
            }
            let lines = checkbox(&layout, Check::TargetLines);
            let tips = checkbox(&layout, Check::Tooltips);
            let hidden = checkbox(&layout, Check::ShowHidden);
            assert_eq!(lines.y, tips.y);
            assert_eq!(lines.x, hidden.x);
            assert!(lines.x < tips.x && lines.y < hidden.y);
        }
    }

    /// Cheat codes are an offline option.
    #[test]
    fn cheat_codes_stay_off_an_internet_match_page() {
        let has_box = |internet| {
            in_game((800, 600), Category::Gameplay, internet)
                .checkbox_rect(LauncherCheckboxId::AllowCheats)
                .is_some()
        };
        assert!(has_box(false));
        assert!(!has_box(true));
    }

    /// The end-game switches and Commander Clips live in VERA.INI alone.
    #[test]
    fn ini_only_boxes_are_on_no_options_page() {
        let hidden = |layout: &LauncherOptionsLayout, page: &str| {
            for (setting, _) in layout.settings() {
                assert!(
                    !matches!(setting, Setting::Checkbox(id) if id.ini_only()),
                    "{page} shows {setting:?}"
                );
            }
        };
        let launcher = [
            Category::LauncherMain,
            Category::Enhancements,
            Category::Experimental,
            Category::Extensions,
            Category::General,
        ];
        for category in launcher {
            for (w, h) in [(800, 600), (1920, 1080)] {
                hidden(
                    &LauncherOptionsLayout::responsive(w, h, category),
                    &format!("launcher {category:?}"),
                );
            }
        }
        for category in Category::ALL.into_iter().chain([Category::Experimental]) {
            for internet in [false, true] {
                hidden(
                    &in_game((800, 600), category, internet),
                    &format!("in-game {category:?}"),
                );
            }
        }
    }

    /// Every in-game page fits left of the sidebar and above the status line
    /// at every shell size, down to the 640x480 minimum, clear of FF's group
    /// and with authored art for each slider and list.
    #[test]
    fn every_in_game_page_fits_beside_the_sidebar() {
        use crate::ui::shell::trackbar_frames::trackbar_frame_slot;
        const SIDEBAR_W: i32 = 168;
        for (size, internet) in [
            ((640, 480), false),
            ((640, 480), true),
            ((1920, 1080), true),
        ] {
            let pages = [Category::GameControls].into_iter().chain(Category::ALL);
            for category in pages.chain([Category::Experimental]) {
                let menu = in_game_menu(
                    size,
                    category,
                    if internet {
                        PauseMenuTemplate::Internet
                    } else {
                        PauseMenuTemplate::Offline
                    },
                );
                let layout = in_game(size, category, internet);
                for (id, rect) in trackbars(&layout) {
                    assert!(
                        trackbar_frame_slot(id.plaque_reserve() > 0, rect.w, rect.h).is_some(),
                        "{id:?} on {category:?} at {size:?} is {}x{}",
                        rect.w,
                        rect.h
                    );
                }
                for (id, rect) in combos(&layout) {
                    assert_eq!(rect.w, 180, "{id:?} on {category:?}");
                }
                let rects: Vec<RectPx> = layout
                    .settings()
                    .map(|(_, rect)| rect)
                    .chain(
                        layout
                            .buttons()
                            .filter(|(id, _)| layout.button_on_page(*id))
                            .map(|(_, rect)| rect),
                    )
                    .chain(
                        menu.internet
                            .filter(|_| category == Category::Gameplay)
                            .map(|internet| internet.group),
                    )
                    .collect();
                for (index, a) in rects.iter().enumerate() {
                    assert!(
                        a.x >= 0
                            && a.y >= 0
                            && a.x + a.w <= size.0 - SIDEBAR_W
                            && a.y + a.h <= layout.status_help.y,
                        "{category:?} at {size:?}: {a:?}"
                    );
                    for b in &rects[index + 1..] {
                        assert!(
                            disjoint(*a, *b),
                            "{category:?} at {size:?}: {a:?} overlaps {b:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn general_font_fits_and_can_be_selected_at_640() {
        use super::super::ClientFont;
        let launcher = LauncherOptionsLayout::responsive(640, 480, Category::LauncherMain);
        assert!(
            launcher
                .button_rect(LauncherButton::Category(Category::General))
                .is_some()
        );
        for layout in [
            LauncherOptionsLayout::responsive(640, 480, Category::General),
            in_game((640, 480), Category::General, false),
        ] {
            let mut dialog = state();
            dialog.select_category(Category::General);
            let face = layout.combo_rect(LauncherComboId::Font).unwrap();
            let language = layout.combo_rect(LauncherComboId::Language).unwrap();
            assert!(language.y + language.h <= face.y);
            dialog.shell_mouse_down(face.x + 5, face.y + 5, &layout);
            let popup = dialog.shell_popup(&layout).unwrap();
            let hd_label = layout
                .rect(Control::Label(PageLabel::Caption(Setting::List(
                    LauncherComboId::HdLook,
                ))))
                .unwrap();
            assert_eq!((popup.combo, popup.rows), (LauncherComboId::Font, 2));
            assert!(popup.rect.y + popup.rect.h <= hd_label.y);
            if let Some(update) = layout.button_rect(LauncherButton::CheckForUpdates) {
                assert!(update.y + update.h <= 448);
            }
            let noto = popup.row_rect(1);
            dialog.shell_mouse_down(noto.x + 5, noto.y + 3, &layout);
            assert_eq!(dialog.values.font, ClientFont::Noto);
            assert!(
                dialog
                    .drain_output()
                    .events
                    .contains(&LauncherOptionsEvent::FontSelected(ClientFont::Noto))
            );
        }
    }

    #[test]
    fn esc_menu_controls_follow_the_widest_visible_caption() {
        let stats = tr("VERA:PerformanceStats");
        for width in [94, 166] {
            let layout = LauncherOptionsLayout::esc_menu(
                800,
                600,
                crate::ui::shell::geom::RETAIL_SCALE,
                |caption| {
                    if caption == stats { width } else { 40 }
                },
            );
            let face = layout.combo_rect(LauncherComboId::Language).unwrap();
            let gap = face.x - (labels(&layout)[0].0.x + width as i32);
            assert!(
                (12..=22).contains(&gap),
                "gap after the longest caption is {gap}px"
            );
            let lamp = checkbox(&layout, LauncherCheckboxId::FullScreen);
            assert!(help_at(&mut state(), face.x + face.w + 1, lamp.y + 2, &layout).is_none());
        }
    }

    #[test]
    fn display_face_names_a_saved_screen_the_desktop_no_longer_has() {
        // The profile keeps a name this desktop does not: the face still names
        // it, so the player can see what is saved, and its row is not selected.
        let mut state = OptionsDialogState::new(
            LauncherOptionsLabels::resolve(&|_| None),
            LauncherOptionsValues::default(),
            Zoom::Auto,
            true,
            state().displays().to_vec(),
            DisplayTarget::Fixed("\\\\.\\DISPLAY9".to_owned()),
        );
        assert_eq!(
            state
                .shell_list(LauncherComboId::Display, &page(Category::Display))
                .face,
            "\\\\.\\DISPLAY9"
        );
        let layout = page(Category::Display);
        let face = layout.combo_rect(LauncherComboId::Display).unwrap();
        state.shell_mouse_down(face.x + 10, face.y + 5, &layout);
        let popup = state.shell_popup(&layout).unwrap();
        assert_eq!(
            (popup.rows, popup.selected),
            (3, 0),
            "an absent screen still falls back to Auto's row"
        );
    }

    /// With the experimental switch off its features' boxes grey: their
    /// captions take the disabled colour, which the painter needs to dim them.
    #[test]
    fn a_greyed_experimental_box_has_a_disabled_caption_colour() {
        let six_tabs = Control::Setting(Setting::Checkbox(LauncherCheckboxId::SidebarSixTabs));
        let wanted = state().shell_wanted(&in_game((800, 600), Category::Experimental, false));
        let (_, node) = wanted
            .iter()
            .find(|(control, _)| *control == six_tabs)
            .expect("on the in-game Experimental page");
        assert!(node.props.contains(&(Prop::Enabled, Value::Bool(false))));
        assert!(
            node.props
                .iter()
                .any(|(prop, _)| *prop == Prop::DisabledColor)
        );
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn discord_presence_toggles_in_both_menus_without_experimental_features() {
        use LauncherCheckboxId::{DiscordPresence, ExperimentalMaster};
        for layout in [
            LauncherOptionsLayout::responsive(800, 600, Category::Experimental),
            LauncherOptionsLayout::responsive(1600, 900, Category::Experimental),
            LauncherOptionsLayout::responsive(640, 480, Category::General),
            in_game((640, 480), Category::General, false),
            in_game((640, 480), Category::General, true),
        ] {
            let mut dialog = state();
            dialog.select_category(layout.category);
            let rect = checkbox(&layout, DiscordPresence);
            assert!(!dialog.shell_checkbox_checked(ExperimentalMaster));
            assert!(dialog.shell_checkbox_checked(DiscordPresence));
            for on in [false, true] {
                dialog.shell_mouse_down(rect.x + 4, rect.y + 4, &layout);
                dialog.shell_mouse_up(rect.x + 4, rect.y + 4, &layout);
                assert_eq!(dialog.shell_checkbox_checked(DiscordPresence), on);
                assert_eq!(
                    dialog.drain_output().events,
                    [LauncherOptionsEvent::Toggled(DiscordPresence, on)]
                );
            }
        }
    }

    /// The in-game column has no row for the Experimental page: General links
    /// to it, and General stays lit there.
    #[test]
    fn in_game_general_links_to_the_experimental_page() {
        use LauncherCheckboxId::SidebarSixTabs;
        let general = in_game((640, 480), Category::General, false);
        assert_eq!(general.checkbox_rect(SidebarSixTabs), None);
        let link = button(&general, LauncherButton::InGameExperimental);
        let mut dialog = state();
        dialog.select_category(Category::General);
        dialog.shell_mouse_down(link.x + 4, link.y + 4, &general);
        dialog.shell_mouse_up(link.x + 4, link.y + 4, &general);
        assert_eq!(dialog.category(), Category::Experimental);
        let page = in_game((640, 480), Category::Experimental, false);
        assert!(page.checkbox_rect(SidebarSixTabs).is_some());
        assert!(dialog.shell_button_selected(LauncherButton::Category(Category::General)));
    }

    #[test]
    fn left_support_power_controls_fit_and_grey_until_enabled() {
        use super::super::{LeftSupportPowerLayout, LeftSupportPowerScale};
        for layout in [
            LauncherOptionsLayout::responsive(800, 600, Category::Experimental),
            LauncherOptionsLayout::responsive(1600, 900, Category::Experimental),
            in_game((640, 480), Category::Experimental, false),
            in_game((1920, 1080), Category::Experimental, false),
        ] {
            let bar = layout
                .checkbox_rect(LauncherCheckboxId::LeftSupportPowerBar)
                .unwrap();
            let layout_combo = layout
                .combo_rect(LauncherComboId::LeftSupportPowerLayout)
                .unwrap();
            let scale_combo = layout
                .combo_rect(LauncherComboId::LeftSupportPowerScale)
                .unwrap();
            let numbers = layout
                .checkbox_rect(LauncherCheckboxId::LeftSupportPowerNumbers)
                .unwrap();
            assert!(disjoint(bar, layout_combo));
            assert!(disjoint(bar, scale_combo));
            assert!(disjoint(layout_combo, scale_combo));
            assert!(disjoint(layout_combo, numbers));
            assert!(disjoint(scale_combo, numbers));
            assert!(numbers.y + numbers.h <= layout.status_help.y);

            // Disabled until both ExperimentalMaster and LeftSupportPowerBar are ticked.
            let mut dialog = state();
            dialog.select_category(Category::Experimental);
            let wanted = dialog.shell_wanted(&layout);
            for combo in [
                LauncherComboId::LeftSupportPowerLayout,
                LauncherComboId::LeftSupportPowerScale,
            ] {
                let (_, node) = wanted
                    .iter()
                    .find(|(control, _)| *control == Control::Setting(Setting::List(combo)))
                    .unwrap();
                assert!(node.props.contains(&(Prop::Enabled, Value::Bool(false))));
                assert!(
                    node.props
                        .iter()
                        .any(|(prop, _)| *prop == Prop::DisabledColor)
                );
            }
            // Clicking a greyed combo does not open its popup.
            dialog.shell_mouse_down(
                layout_combo.x + 5,
                layout_combo.y + layout_combo.h / 2,
                &layout,
            );
            assert!(dialog.shell_popup(&layout).is_none());

            // Ticking master + left bar enables both lists and emits their events.
            dialog.set_checkbox(LauncherCheckboxId::ExperimentalMaster, true);
            dialog.set_checkbox(LauncherCheckboxId::LeftSupportPowerBar, true);
            dialog.drain_output();
            dialog.shell_mouse_down(
                layout_combo.x + 5,
                layout_combo.y + layout_combo.h / 2,
                &layout,
            );
            let popup = dialog.shell_popup(&layout).unwrap();
            assert_eq!(popup.combo, LauncherComboId::LeftSupportPowerLayout);
            assert!(popup.rect.y + popup.rect.h <= layout.status_help.y);
            let flow = popup.row_rect(1);
            dialog.shell_mouse_down(flow.x + 4, flow.y + flow.h / 2, &layout);
            assert_eq!(
                dialog.values.left_support_power_layout,
                LeftSupportPowerLayout::Flow
            );
            assert!(dialog.drain_output().events.contains(
                &LauncherOptionsEvent::LeftSupportPowerLayoutSelected(LeftSupportPowerLayout::Flow)
            ));

            dialog.shell_mouse_down(
                scale_combo.x + 5,
                scale_combo.y + scale_combo.h / 2,
                &layout,
            );
            let popup = dialog.shell_popup(&layout).unwrap();
            assert_eq!(popup.combo, LauncherComboId::LeftSupportPowerScale);
            assert!(popup.rect.y + popup.rect.h <= layout.status_help.y);
            let full = popup.row_rect(1);
            dialog.shell_mouse_down(full.x + 4, full.y + full.h / 2, &layout);
            assert_eq!(
                dialog.values.left_support_power_scale,
                LeftSupportPowerScale::Full100
            );
            assert!(dialog.drain_output().events.contains(
                &LauncherOptionsEvent::LeftSupportPowerScaleSelected(
                    LeftSupportPowerScale::Full100
                )
            ));
        }
    }

    #[test]
    fn chat_box_controls_fit_and_grey_until_enabled() {
        use super::super::ChatBoxTopLeft;
        for layout in [
            LauncherOptionsLayout::responsive(800, 600, Category::Experimental),
            LauncherOptionsLayout::responsive(1600, 900, Category::Experimental),
            in_game((640, 480), Category::Experimental, false),
            in_game((1920, 1080), Category::Experimental, false),
        ] {
            let chat_box = layout.checkbox_rect(LauncherCheckboxId::ChatBox).unwrap();
            let top_left = layout.combo_rect(LauncherComboId::ChatBoxTopLeft).unwrap();
            for other in [
                layout.checkbox_rect(LauncherCheckboxId::BuildPerimeter),
                layout.checkbox_rect(LauncherCheckboxId::LeftSupportPowerNumbers),
                layout.combo_rect(LauncherComboId::LeftSupportPowerLayout),
                layout.combo_rect(LauncherComboId::LeftSupportPowerScale),
            ]
            .into_iter()
            .map(Option::unwrap)
            {
                assert!(disjoint(chat_box, other), "{chat_box:?} overlaps {other:?}");
                assert!(disjoint(top_left, other), "{top_left:?} overlaps {other:?}");
            }
            assert!(disjoint(chat_box, top_left));
            assert!(top_left.y + top_left.h <= layout.status_help.y);

            // Off by default and greyed until the master switch is ticked; the
            // list needs the chat box too.
            let mut dialog = state();
            dialog.select_category(Category::Experimental);
            assert!(!dialog.shell_checkbox_checked(LauncherCheckboxId::ChatBox));
            assert!(!dialog.checkbox_enabled(LauncherCheckboxId::ChatBox));
            let wanted = dialog.shell_wanted(&layout);
            let (_, node) = wanted
                .iter()
                .find(|(control, _)| {
                    *control == Control::Setting(Setting::List(LauncherComboId::ChatBoxTopLeft))
                })
                .unwrap();
            assert!(node.props.contains(&(Prop::Enabled, Value::Bool(false))));
            dialog.shell_mouse_down(top_left.x + 5, top_left.y + top_left.h / 2, &layout);
            assert!(dialog.shell_popup(&layout).is_none());

            dialog.set_checkbox(LauncherCheckboxId::ExperimentalMaster, true);
            dialog.shell_mouse_down(chat_box.x + 5, chat_box.y + chat_box.h / 2, &layout);
            dialog.shell_mouse_up(chat_box.x + 5, chat_box.y + chat_box.h / 2, &layout);
            assert!(dialog.shell_checkbox_checked(LauncherCheckboxId::ChatBox));
            assert!(
                dialog
                    .drain_output()
                    .events
                    .contains(&LauncherOptionsEvent::Toggled(
                        LauncherCheckboxId::ChatBox,
                        true
                    ))
            );
            dialog.shell_mouse_down(top_left.x + 5, top_left.y + top_left.h / 2, &layout);
            let popup = dialog.shell_popup(&layout).unwrap();
            assert_eq!(popup.combo, LauncherComboId::ChatBoxTopLeft);
            assert!(
                popup.rect.y + popup.rect.h <= layout.status_help.y,
                "{:?} {:?} {:?}",
                popup.rect,
                top_left,
                layout.status_help
            );
            let hidden = popup.row_rect(2);
            dialog.shell_mouse_down(hidden.x + 4, hidden.y + hidden.h / 2, &layout);
            assert_eq!(dialog.values.chat_box_top_left, ChatBoxTopLeft::Hidden);
            assert!(dialog.drain_output().events.contains(
                &LauncherOptionsEvent::ChatBoxTopLeftSelected(ChatBoxTopLeft::Hidden)
            ));
        }
    }

    fn assert_build_perimeter_layout(layout: &LauncherOptionsLayout) {
        let perimeter = layout
            .checkbox_rect(LauncherCheckboxId::BuildPerimeter)
            .unwrap();
        let numbers = layout
            .checkbox_rect(LauncherCheckboxId::LeftSupportPowerNumbers)
            .unwrap();
        let left_layout = layout
            .combo_rect(LauncherComboId::LeftSupportPowerLayout)
            .unwrap();
        let left_scale = layout
            .combo_rect(LauncherComboId::LeftSupportPowerScale)
            .unwrap();
        for (a, b) in [
            (perimeter, numbers),
            (perimeter, left_layout),
            (perimeter, left_scale),
        ] {
            assert!(disjoint(a, b), "{a:?} overlaps {b:?}");
        }
        assert!(perimeter.y + perimeter.h <= layout.status_help.y);

        let mut dialog = state();
        dialog.select_category(Category::Experimental);
        assert!(dialog.shell_checkbox_checked(LauncherCheckboxId::BuildPerimeter));
        assert!(!dialog.checkbox_enabled(LauncherCheckboxId::BuildPerimeter));
        dialog.set_checkbox(LauncherCheckboxId::ExperimentalMaster, true);
        assert!(dialog.checkbox_enabled(LauncherCheckboxId::BuildPerimeter));
        dialog.shell_mouse_down(perimeter.x + 5, perimeter.y + perimeter.h / 2, layout);
        dialog.shell_mouse_up(perimeter.x + 5, perimeter.y + perimeter.h / 2, layout);
        assert!(!dialog.shell_checkbox_checked(LauncherCheckboxId::BuildPerimeter));
        assert!(
            dialog
                .drain_output()
                .events
                .contains(&LauncherOptionsEvent::Toggled(
                    LauncherCheckboxId::BuildPerimeter,
                    false,
                ))
        );
        assert!(dialog.shell_popup(layout).is_none());
    }

    #[test]
    fn build_perimeter_controls_fit_without_text_overlap() {
        for layout in [
            LauncherOptionsLayout::responsive(800, 600, Category::Experimental),
            LauncherOptionsLayout::responsive(1600, 900, Category::Experimental),
            in_game((640, 480), Category::Experimental, false),
            in_game((1920, 1080), Category::Experimental, false),
        ] {
            assert_build_perimeter_layout(&layout);
        }
    }

    fn assert_placement_preview_layout(layout: &LauncherOptionsLayout) {
        let preview = layout
            .checkbox_rect(LauncherCheckboxId::PlacementPreview)
            .unwrap();
        let perimeter = layout
            .checkbox_rect(LauncherCheckboxId::BuildPerimeter)
            .unwrap();
        let numbers = layout
            .checkbox_rect(LauncherCheckboxId::LeftSupportPowerNumbers)
            .unwrap();
        let left_layout = layout
            .combo_rect(LauncherComboId::LeftSupportPowerLayout)
            .unwrap();
        let left_scale = layout
            .combo_rect(LauncherComboId::LeftSupportPowerScale)
            .unwrap();
        for (a, b) in [
            (preview, perimeter),
            (preview, numbers),
            (preview, left_layout),
            (preview, left_scale),
        ] {
            assert!(disjoint(a, b), "{a:?} overlaps {b:?}");
        }
        assert!(preview.y + preview.h <= layout.status_help.y);

        let mut dialog = state();
        dialog.select_category(Category::Experimental);
        assert!(!dialog.shell_checkbox_checked(LauncherCheckboxId::PlacementPreview));
        assert!(!dialog.checkbox_enabled(LauncherCheckboxId::PlacementPreview));
        dialog.set_checkbox(LauncherCheckboxId::ExperimentalMaster, true);
        assert!(dialog.checkbox_enabled(LauncherCheckboxId::PlacementPreview));
        dialog.shell_mouse_down(preview.x + 5, preview.y + preview.h / 2, layout);
        dialog.shell_mouse_up(preview.x + 5, preview.y + preview.h / 2, layout);
        assert!(dialog.shell_checkbox_checked(LauncherCheckboxId::PlacementPreview));
        assert!(
            dialog
                .drain_output()
                .events
                .contains(&LauncherOptionsEvent::Toggled(
                    LauncherCheckboxId::PlacementPreview,
                    true,
                ))
        );
        assert!(dialog.shell_popup(layout).is_none());
    }

    #[test]
    fn placement_preview_controls_fit_without_text_overlap() {
        for layout in [
            LauncherOptionsLayout::responsive(800, 600, Category::Experimental),
            LauncherOptionsLayout::responsive(1600, 900, Category::Experimental),
            in_game((640, 480), Category::Experimental, false),
            in_game((1920, 1080), Category::Experimental, false),
        ] {
            assert_placement_preview_layout(&layout);
        }
    }

    #[test]
    fn launcher_main_slide_column_matches_top_button_count() {
        let layout = LauncherOptionsLayout::responsive(800, 600, Category::LauncherMain);
        let top_count = layout
            .controls
            .iter()
            .filter(|(ctrl, _)| {
                matches!(
                    ctrl,
                    Control::Button(btn)
                        if !matches!(
                            btn,
                            LauncherButton::Exit(
                                LauncherParentResult::Mods | LauncherParentResult::Back
                            )
                        )
                )
            })
            .count() as u32;
        let has_mods = layout
            .button_rect(LauncherButton::Exit(LauncherParentResult::Mods))
            .is_some();
        assert_eq!(
            launcher_slide_column(Category::LauncherMain),
            Some((top_count, has_mods))
        );
    }

    #[test]
    fn standard_options_show_every_page_without_a_profile_picker_or_editor() {
        for layout in [
            LauncherOptionsLayout::new(640, 480, Category::LauncherMain),
            LauncherOptionsLayout::responsive(800, 600, Category::LauncherMain),
            LauncherOptionsLayout::wide(1920, 1080, Category::LauncherMain).unwrap(),
        ] {
            assert!(layout.combo_rect(LauncherComboId::Profile).is_none());
            let description = Control::Label(PageLabel::ProfileDescription);
            let profiles = LauncherButton::Exit(LauncherParentResult::Profiles);
            let keyboard = LauncherButton::Exit(LauncherParentResult::Keyboard);
            assert!(layout.rect(description).is_none());
            assert!(layout.button_rect(profiles).is_none());
            let mut previous = button(&layout, keyboard);
            for page in [
                Category::Enhancements,
                Category::Experimental,
                Category::Extensions,
                Category::General,
            ] {
                let current = button(&layout, LauncherButton::Category(page));
                assert!(current.y >= previous.y + previous.h);
                previous = current;
            }
        }
        assert_eq!(
            launcher_slide_column(Category::LauncherMain),
            Some((5, HAS_MODS))
        );
    }

    #[test]
    fn launcher_profile_picker_stays_put_and_emits_only_a_new_selection() {
        use crate::ui::skirmish_shell::SkirmishProfileChoice;
        use crate::util::play_profiles::{ADVANCED_PROFILE_ID, DEFAULT_PROFILE_ID};

        for (w, h) in [(640, 480), (800, 600), (1280, 800), (1920, 1080)] {
            let layout = |plan| {
                LauncherOptionsLayout::responsive_with_plan(
                    w,
                    h,
                    Category::LauncherMain,
                    plan,
                    false,
                )
            };
            let basic = layout(MenuPlan::simple());
            let advanced = layout(MenuPlan::full());
            let id = LauncherComboId::Profile;
            let face = basic.combo_rect(id).unwrap();
            assert_eq!(advanced.combo_rect(id), Some(face));
            let profiles = LauncherButton::Exit(LauncherParentResult::Profiles);
            assert_eq!(basic.button_rect(profiles), advanced.button_rect(profiles));
            for page in [&basic, &advanced] {
                for (other, rect) in page.settings() {
                    if other != Setting::List(id) {
                        assert!(face.y + face.h <= rect.y, "selector overlaps {other:?}");
                    }
                }
            }
            for (page, active) in [(&basic, 0), (&advanced, 1)] {
                let mut dialog = state();
                let ids = [DEFAULT_PROFILE_ID, ADVANCED_PROFILE_ID];
                dialog.set_profile_choices(
                    ids.iter()
                        .enumerate()
                        .map(|(i, &id)| SkirmishProfileChoice {
                            id: id.into(),
                            label: ["Basic", "Advanced"][i].into(),
                            description: format!("Description {i}"),
                            description_key: None,
                            active: active == i,
                        })
                        .collect(),
                );
                let list = dialog.shell_list(id, page);
                assert_eq!(list.shown, Some(active));
                assert!(list.face.contains(&list.rows[active]));
                for row in [active, 1 - active] {
                    dialog.shell_mouse_down(face.x + 5, face.y + 5, page);
                    dialog.shell_mouse_up(face.x + 5, face.y + 5, page);
                    let popup = dialog.shell_popup(page).unwrap();
                    assert_eq!((popup.combo, popup.rows, popup.selected), (id, 2, active));
                    assert!(popup.rect.y + popup.rect.h <= page.status_help.y);
                    let hit = popup.row_rect(row);
                    let (x, y) = (hit.x + 5, hit.y + hit.h / 2);
                    dialog.shell_mouse_move(x, y, page);
                    assert_eq!(
                        dialog.hovered_profile_description().unwrap(),
                        format!("Description {row}")
                    );
                    dialog.shell_mouse_down(x, y, page);
                    dialog.shell_mouse_up(x, y, page);
                    assert!(!dialog.shell_list_open());
                    let output = dialog.drain_output();
                    assert!(output.result.is_none());
                    if row == active {
                        assert!(output.events.is_empty());
                    } else {
                        assert_eq!(
                            output.events,
                            [LauncherOptionsEvent::ProfileSelected(ids[row].into())]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn profile_picker_scrolls_to_custom_profiles_without_selecting_on_wheel_or_cancel() {
        use crate::ui::skirmish_shell::SkirmishProfileChoice;

        let mut dialog = state();
        let layout = LauncherOptionsLayout::new_with_plan(
            800,
            600,
            Category::LauncherMain,
            MenuPlan::full(),
            true,
        );
        dialog.set_profile_choices(
            (0..15)
                .map(|i| SkirmishProfileChoice {
                    id: format!("profile-{i}"),
                    label: format!("Custom {i}"),
                    description: format!("Note {i}"),
                    description_key: None,
                    active: i == 0,
                })
                .collect(),
        );
        let face = layout.combo_rect(LauncherComboId::Profile).unwrap();
        let click = |dialog: &mut OptionsDialogState, x, y| {
            dialog.shell_mouse_down(x, y, &layout);
            dialog.shell_mouse_up(x, y, &layout);
        };
        click(&mut dialog, face.x + 5, face.y + 5);
        let popup = dialog.shell_popup(&layout).unwrap();
        assert!(popup.rect.y >= face.y + face.h);
        assert!(popup.rect.y + popup.rect.h < layout.status_help.y);
        assert!(dialog.shell_close_list());
        assert!(dialog.drain_output().events.is_empty());
        click(&mut dialog, face.x + 5, face.y + 5);
        let x = popup.rect.x + 8;
        let y = popup.rect.y + popup.rect.h - popup.row_height / 2;
        assert!(dialog.shell_mouse_wheel(-20.0, x, y, &layout));
        assert!(dialog.drain_output().events.is_empty());
        dialog.shell_mouse_move(x, y, &layout);
        assert_eq!(dialog.hovered_profile_description(), Some("Note 14"));
        click(&mut dialog, x, y);
        assert_eq!(
            dialog.drain_output().events,
            [LauncherOptionsEvent::ProfileSelected("profile-14".into())]
        );
    }

    #[test]
    fn global_controls_follow_each_profile_in_options_and_pause_menus() {
        use crate::util::play_profiles::UiElement;
        use LauncherCheckboxId as Check;
        use OptionsControlKey as Key;

        let cases = [
            (
                Key::RightClickOrders,
                Check::RightClickOrders,
                Category::Controls,
            ),
            (
                Key::MouseWheelZoom,
                Check::MouseWheelZoom,
                Category::Controls,
            ),
            (
                Key::ScrollWheelQueue,
                Check::ScrollWheelQueue,
                Category::Controls,
            ),
            (Key::ShiftQueue, Check::ShiftQueue, Category::Gameplay),
            (Key::WideMainMenu, Check::WideMainMenu, Category::General),
        ];
        for (key, id, category) in cases {
            let item = UiElement::Options(key);
            for (plan, expected) in [
                (MenuPlan::simple(), false),
                (MenuPlan::simple().with_element(item), true),
                (MenuPlan::full().without_element(item), false),
                (MenuPlan::full(), true),
            ] {
                let launcher =
                    |page| LauncherOptionsLayout::responsive_with_plan(800, 600, page, plan, false);
                assert_eq!(
                    launcher(category).checkbox_rect(id).is_some(),
                    expected,
                    "{key:?}"
                );
                if id == Check::WideMainMenu {
                    assert_eq!(
                        launcher(Category::Experimental).checkbox_rect(id).is_some(),
                        expected
                    );
                    assert!(!expected || plan.shows_general_page());
                }
                for template in [PauseMenuTemplate::Offline, PauseMenuTemplate::Internet] {
                    let menu = in_game_menu((800, 600), category, template);
                    let layout = LauncherOptionsLayout::in_game_with_plan(
                        (800, 600),
                        menu.page_column(),
                        category,
                        template,
                        menu.internet.is_some(),
                        true,
                        (800, 600),
                        plan,
                    );
                    assert_eq!(layout.checkbox_rect(id).is_some(), expected, "{key:?}");
                }
            }
        }
    }

    #[test]
    fn mouse_controls_fit_once_with_or_without_the_enhancements_page() {
        use crate::util::play_profiles::UiElement;
        use LauncherCheckboxId as Check;
        use OptionsControlKey as Key;

        let mouse = [
            (Key::RightClickOrders, Check::RightClickOrders),
            (Key::MouseWheelZoom, Check::MouseWheelZoom),
            (Key::ScrollWheelQueue, Check::ScrollWheelQueue),
        ];
        for mask in 0..8 {
            for mut plan in [
                MenuPlan::simple(),
                MenuPlan::full(),
                MenuPlan::full().without_element(UiElement::Options(Key::EnhancementsPage)),
            ] {
                for (i, (key, _)) in mouse.iter().enumerate() {
                    let item = UiElement::Options(*key);
                    plan = if mask & (1 << i) == 0 {
                        plan.without_element(item)
                    } else {
                        plan.with_element(item)
                    };
                }
                for (w, h) in [(640, 480), (800, 600), (1280, 720)] {
                    let page = |category| {
                        if w == 1280 {
                            LauncherOptionsLayout::wide_with_plan(w, h, category, plan, false)
                                .unwrap()
                        } else {
                            LauncherOptionsLayout::responsive_with_plan(w, h, category, plan, false)
                        }
                    };
                    let main = page(Category::LauncherMain);
                    let enhancements = page(Category::Enhancements);
                    let extra_page = main
                        .button_rect(LauncherButton::Category(Category::Enhancements))
                        .is_some();
                    assert!(main.combo_rect(LauncherComboId::Zoom).is_some());
                    for (key, id) in mouse {
                        let visible = plan.shows_option(key);
                        assert_eq!(main.checkbox_rect(id).is_some(), visible && !extra_page);
                        if extra_page {
                            assert_eq!(enhancements.checkbox_rect(id).is_some(), visible);
                        }
                    }
                    for layout in [&main, &enhancements] {
                        let settings: Vec<_> = layout.settings().collect();
                        for (i, (a, rect)) in settings.iter().enumerate() {
                            for (b, other) in &settings[i + 1..] {
                                assert!(disjoint(*rect, *other), "{a:?} overlaps {b:?} at {w}x{h}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn menu_plan_streamlines_options_pause_and_esc_menus() {
        use crate::util::play_profiles::{FeatureGroup, UiElement};

        let simple = MenuPlan::simple();
        for (layout, has_mods) in [
            (
                LauncherOptionsLayout::responsive_with_plan(
                    800,
                    600,
                    Category::LauncherMain,
                    simple,
                    false,
                ),
                false,
            ),
            (
                LauncherOptionsLayout::wide_with_plan(
                    1920,
                    1080,
                    Category::LauncherMain,
                    simple,
                    true,
                )
                .expect("wide layout at 1920x1080"),
                true,
            ),
        ] {
            // Basic rail keeps only Keyboard + Profiles (+ Mods when installed) + Back.
            let kb = layout
                .button_rect(LauncherButton::Exit(LauncherParentResult::Keyboard))
                .expect("Keyboard");
            let profiles = layout
                .button_rect(LauncherButton::Exit(LauncherParentResult::Profiles))
                .expect("Profiles");
            assert!(kb.y < profiles.y);
            assert!(layout
                .button_rect(LauncherButton::Category(Category::General))
                .is_none());
            assert!(layout
                .button_rect(LauncherButton::Category(Category::Enhancements))
                .is_none());
            assert!(layout
                .button_rect(LauncherButton::Category(Category::Experimental))
                .is_none());
            assert!(layout
                .button_rect(LauncherButton::Category(Category::Extensions))
                .is_none());
            assert_eq!(
                layout
                    .button_rect(LauncherButton::Exit(LauncherParentResult::Mods))
                    .is_some(),
                HAS_MODS && has_mods
            );
            assert_eq!(
                launcher_slide_column_for(Category::LauncherMain, simple, has_mods),
                Some((2, HAS_MODS && has_mods))
            );
            // Language sits right on LauncherMain, the profile selector is always present,
            // and hardware/enhancement extras stay hidden in Basic.
            assert!(layout.combo_rect(LauncherComboId::Language).is_some());
            assert!(layout.combo_rect(LauncherComboId::Display).is_none());
            assert!(layout.combo_rect(LauncherComboId::GraphicsApi).is_none());
            assert!(layout.combo_rect(LauncherComboId::AudioOutput).is_none());
            assert!(layout.checkbox_rect(LauncherCheckboxId::VSync).is_none());
            assert!(
                layout
                    .checkbox_rect(LauncherCheckboxId::LockCursor)
                    .is_none()
            );
            assert!(
                layout
                    .checkbox_rect(LauncherCheckboxId::OriginalShape)
                    .is_none()
            );
            assert!(
                layout
                    .checkbox_rect(LauncherCheckboxId::RenderInterpolation)
                    .is_none()
            );
            assert!(
                layout
                    .checkbox_rect(LauncherCheckboxId::ShiftQueue)
                    .is_none()
            );
            assert!(
                layout
                    .checkbox_rect(LauncherCheckboxId::BuildingProductionQueue)
                    .is_none()
            );
            assert!(layout.combo_rect(LauncherComboId::Profile).is_some());
            assert!(
                layout
                    .checkbox_rect(LauncherCheckboxId::FullScreen)
                    .is_some()
            );
            assert!(layout.checkbox_rect(LauncherCheckboxId::Tooltips).is_some());
            assert!(
                layout
                    .rect(Control::Label(PageLabel::Section(Category::Gameplay)))
                    .is_none()
            );
        }

        // Advanced restores Display, Audio Output, General/Enhancements/Experimental/Extensions,
        // and keeps the profile selector in the same slot on 4:3.
        let simple_43 = LauncherOptionsLayout::responsive_with_plan(
            800,
            600,
            Category::LauncherMain,
            simple,
            false,
        );
        let full_43 = LauncherOptionsLayout::responsive_with_plan(
            800,
            600,
            Category::LauncherMain,
            MenuPlan::full(),
            false,
        );
        assert_eq!(
            simple_43.combo_rect(LauncherComboId::Profile),
            full_43.combo_rect(LauncherComboId::Profile),
            "Profile selector must stay in the same slot across Basic and Advanced"
        );
        assert!(full_43.combo_rect(LauncherComboId::Language).is_none());
        assert_eq!(
            full_43.combo_rect(LauncherComboId::Display).is_some(),
            crate::ui::main_menu_dialogs::options::HAS_VSYNC
        );
        assert_eq!(
            full_43.combo_rect(LauncherComboId::AudioOutput).is_some(),
            crate::ui::main_menu_dialogs::options::HAS_AUDIO_OUTPUT
        );
        assert!(full_43
            .button_rect(LauncherButton::Category(Category::General))
            .is_some());
        assert_eq!(
            full_43
                .button_rect(LauncherButton::Exit(LauncherParentResult::Mods))
                .is_some(),
            HAS_MODS
        );
        assert_eq!(
            launcher_slide_column_for(Category::LauncherMain, MenuPlan::full(), false),
            Some((6, HAS_MODS))
        );

        // Pinning only System::DisplayDevice on Basic moves Language off LauncherMain
        // and surfaces General on the rail so Language stays reachable.
        let display_only =
            MenuPlan::simple().with_element(UiElement::System(SystemElement::DisplayDevice));
        let display_main = LauncherOptionsLayout::responsive_with_plan(
            800,
            600,
            Category::LauncherMain,
            display_only,
            false,
        );
        assert!(display_main.combo_rect(LauncherComboId::Language).is_none());
        assert!(display_main
            .button_rect(LauncherButton::Category(Category::General))
            .is_some());
        let display_general = LauncherOptionsLayout::responsive_with_plan(
            800,
            600,
            Category::General,
            display_only,
            false,
        );
        assert!(display_general.combo_rect(LauncherComboId::Language).is_some());
        assert!(display_general
            .button_rect(LauncherButton::CheckForUpdates)
            .is_none());

        // With no queue controls the UI section follows Display directly.
        let interp_only =
            MenuPlan::simple().with_element(UiElement::Options(OptionsControlKey::RenderInterpolation));
        let interp_with_gfx = interp_only.with_group(FeatureGroup::System);
        for plan in [interp_only, interp_with_gfx] {
            for layout in [
                LauncherOptionsLayout::responsive_with_plan(
                    800,
                    600,
                    Category::LauncherMain,
                    plan,
                    false,
                ),
                LauncherOptionsLayout::new_with_plan(
                    640,
                    480,
                    Category::LauncherMain,
                    plan,
                    false,
                ),
                LauncherOptionsLayout::wide_with_plan(
                    1920,
                    1080,
                    Category::LauncherMain,
                    plan,
                    false,
                )
                .expect("wide 1920x1080"),
            ] {
                let interp = layout
                    .checkbox_rect(LauncherCheckboxId::RenderInterpolation)
                    .expect("RenderInterpolation");
                for obstacle in [
                    layout.combo_rect(LauncherComboId::Language),
                    layout.combo_rect(LauncherComboId::Display),
                    layout.combo_rect(LauncherComboId::GraphicsApi),
                ]
                .into_iter()
                .flatten()
                {
                    assert!(
                        interp.y >= obstacle.y + obstacle.h
                            || interp.y + interp.h <= obstacle.y
                            || interp.x + interp.w <= obstacle.x
                            || interp.x >= obstacle.x + obstacle.w,
                        "RenderInterpolation {interp:?} must not overlap {obstacle:?}"
                    );
                }
                let ui_heading = layout
                    .rect(Control::Label(PageLabel::Section(Category::Interface)))
                    .expect("UI section heading");
                if !layout.is_wide() {
                    assert!(interp.y + interp.h <= ui_heading.y);
                }
            }
        }

        // Basic in-game pause menu shows retail Sound + Keyboard (+ Android Controls) + Back only.
        let menu = in_game_menu((800, 600), Category::GameControls, PauseMenuTemplate::Offline);
        let pause_simple = LauncherOptionsLayout::in_game_with_plan(
            (800, 600),
            menu.page_column(),
            Category::GameControls,
            PauseMenuTemplate::Offline,
            false,
            true,
            (800, 600),
            simple,
        );
        assert!(pause_simple.button_rect(LauncherButton::InGameSound).is_some());
        assert!(pause_simple.button_rect(LauncherButton::InGameKeyboard).is_some());
        assert!(pause_simple.button_rect(LauncherButton::InGameBack).is_some());
        assert!(pause_simple
            .button_rect(LauncherButton::Category(Category::Display))
            .is_none());
        assert!(pause_simple
            .button_rect(LauncherButton::Category(Category::Gameplay))
            .is_none());
        assert!(pause_simple
            .button_rect(LauncherButton::Category(Category::General))
            .is_none());
        assert_eq!(
            pause_simple
                .button_rect(LauncherButton::Category(Category::Controls))
                .is_some(),
            cfg!(target_os = "android")
        );

        // Network Controls page in Basic mode keeps rail-style Sound/Keyboard with zero duplicates.
        let net_menu = in_game_menu((800, 600), Category::Controls, PauseMenuTemplate::Network);
        let net_controls_simple = LauncherOptionsLayout::in_game_with_plan(
            (800, 600),
            net_menu.page_column(),
            Category::Controls,
            PauseMenuTemplate::Network,
            false,
            false,
            (800, 600),
            simple,
        );
        assert!(!net_controls_simple.button_on_page(LauncherButton::InGameSound));
        assert!(!net_controls_simple.button_on_page(LauncherButton::InGameKeyboard));
        let kb_count = net_controls_simple
            .controls
            .iter()
            .filter(|&&(c, _)| c == Control::Button(LauncherButton::InGameKeyboard))
            .count();
        assert_eq!(kb_count, 1);

        // Non-relay Internet match keeps Gameplay reachable in Basic so Connection stays accessible;
        // relay Internet match omits it.
        let inet_menu = in_game_menu((800, 600), Category::GameControls, PauseMenuTemplate::Internet);
        let inet_non_relay = LauncherOptionsLayout::in_game_with_plan(
            (800, 600),
            inet_menu.page_column(),
            Category::GameControls,
            PauseMenuTemplate::Internet,
            true,
            false,
            (800, 600),
            simple,
        );
        assert!(inet_non_relay
            .button_rect(LauncherButton::Category(Category::Gameplay))
            .is_some());
        let inet_relay = LauncherOptionsLayout::in_game_with_plan(
            (800, 600),
            inet_menu.page_column(),
            Category::GameControls,
            PauseMenuTemplate::Internet,
            false,
            false,
            (800, 600),
            simple,
        );
        assert!(inet_relay
            .button_rect(LauncherButton::Category(Category::Gameplay))
            .is_none());

        // Basic Esc menu shows Full Screen + Language only (hiding Performance Stats & Set Window Size).
        let esc_simple = LauncherOptionsLayout::esc_menu_with_plan(
            800,
            600,
            crate::ui::shell::geom::RETAIL_SCALE,
            simple,
            |s| s.len() as u32 * 8,
        );
        assert!(esc_simple.checkbox_rect(LauncherCheckboxId::FullScreen).is_some());
        assert!(esc_simple.combo_rect(LauncherComboId::Language).is_some());
        assert!(esc_simple
            .checkbox_rect(LauncherCheckboxId::PerformanceStats)
            .is_none());
        assert!(esc_simple
            .button_rect(LauncherButton::SetWindowSize)
            .is_none());

        let esc_full = LauncherOptionsLayout::esc_menu_with_plan(
            800,
            600,
            crate::ui::shell::geom::RETAIL_SCALE,
            MenuPlan::full(),
            |s| s.len() as u32 * 8,
        );
        assert!(esc_full
            .checkbox_rect(LauncherCheckboxId::PerformanceStats)
            .is_some());
        assert_eq!(
            esc_full
                .button_rect(LauncherButton::SetWindowSize)
                .is_some(),
            HAS_SET_WINDOW_SIZE
        );
    }

    #[test]
    fn offline_in_game_general_exposes_the_sound_boxes() {
        for size in [(640, 480), (1920, 1080)] {
            let layout = in_game(size, Category::General, false);
            for id in [
                LauncherCheckboxId::MixEditionPlaylists,
                LauncherCheckboxId::DistanceSound,
            ] {
                assert!(
                    layout
                        .settings()
                        .any(|(setting, _)| setting == Setting::Checkbox(id)),
                    "{id:?} must be reachable in offline in-game pause options at {size:?}"
                );
            }
        }
    }

    #[test]
    fn copilot_and_automation_controls_sit_on_extensions_alone_and_never_in_game() {
        for (w, h) in [(800, 600), (1920, 1080)] {
            for category in [
                Category::LauncherMain,
                Category::Enhancements,
                Category::Experimental,
                Category::General,
            ] {
                let layout = LauncherOptionsLayout::responsive(w, h, category);
                assert!(
                    layout.combo_rect(LauncherComboId::Copilot).is_none(),
                    "{w}x{h} {category:?} unexpectedly exposes Copilot"
                );
                assert!(
                    layout.settings().all(|(setting, _)| {
                        setting != Setting::Checkbox(LauncherCheckboxId::AutomationAllowed)
                            && setting != Setting::List(LauncherComboId::Copilot)
                    }),
                    "{w}x{h} {category:?} unexpectedly exposes AutomationAllowed or Copilot"
                );
            }
        }
        for internet in [false, true] {
            for category in Category::ALL {
                let layout = in_game((800, 600), category, internet);
                assert!(
                    layout.settings().all(|(setting, _)| {
                        setting != Setting::Checkbox(LauncherCheckboxId::AutomationAllowed)
                            && setting != Setting::List(LauncherComboId::Copilot)
                    }),
                    "in-game {category:?} (internet={internet}) unexpectedly exposes AutomationAllowed or Copilot"
                );
            }
        }
    }

    #[cfg(target_os = "android")]
    #[test]
    fn android_build_perimeter_controls_fit_without_text_overlap() {
        for layout in [
            LauncherOptionsLayout::responsive(800, 600, Category::Experimental),
            in_game((640, 480), Category::Experimental, false),
        ] {
            assert_build_perimeter_layout(&layout);
        }
    }

    #[cfg(target_os = "android")]
    #[test]
    fn android_placement_preview_controls_fit_without_text_overlap() {
        for layout in [
            LauncherOptionsLayout::responsive(800, 600, Category::Experimental),
            in_game((640, 480), Category::Experimental, false),
        ] {
            assert_placement_preview_layout(&layout);
        }
    }
}
