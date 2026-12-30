use super::*;
use crate::ui::main_menu_dialogs::options::{
    HAS_AUDIO_OUTPUT, HAS_GRAPHICS_API, HAS_HD_MAP_PREVIEWS, HAS_VSYNC,
};
use crate::ui::shell::geom::{SDBTNANM_CELL_H, SDBTNANM_CELL_W_NARROW};
use crate::util::play_profiles::{MenuPlan, OptionsControlKey, SystemElement};
use LauncherCheckboxId as Check;
use LauncherComboId as Combo;
use LauncherTrackbarId as Slider;

fn general_setting_visible(setting: Setting, plan: MenuPlan) -> bool {
    match setting {
        Setting::List(Combo::Language) => true,
        Setting::List(Combo::Font) => plan.shows_option(OptionsControlKey::Font),
        Setting::List(Combo::HdLook) => plan.shows_option(OptionsControlKey::HdLook),
        Setting::Checkbox(Check::YrOriginalStyle) => {
            plan.shows_option(OptionsControlKey::YrOriginalStyle)
        }
        Setting::Checkbox(Check::RenderInterpolation) => {
            plan.shows_option(OptionsControlKey::RenderInterpolation)
        }
        Setting::Checkbox(Check::SmoothOnlineMenus) => {
            plan.shows_option(OptionsControlKey::SmoothOnlineMenus)
        }
        Setting::Checkbox(Check::HdMapPreviews) => {
            plan.shows_option(OptionsControlKey::HdMapPreviews)
        }
        Setting::Checkbox(Check::VeraIcon) => plan.shows_option(OptionsControlKey::VeraIcon),
        Setting::Checkbox(Check::SkipIntro) => plan.shows_option(OptionsControlKey::SkipIntro),
        Setting::Checkbox(Check::ShowStringKeys) => {
            plan.shows_option(OptionsControlKey::ShowStringKeys)
        }
        _ => true,
    }
}

/// Only show a Game Options section when this profile exposes a queue control.
fn queue_controls(plan: MenuPlan) -> impl Iterator<Item = Check> {
    [
        preference_visible(plan, Check::ShiftQueue).then_some(Check::ShiftQueue),
        plan.shows_option(OptionsControlKey::BuildingProductionQueue)
            .then_some(Check::BuildingProductionQueue),
    ]
    .into_iter()
    .flatten()
}

/// A custom Basic profile can pin individual mouse controls without having
/// to expose all of Enhancements. Show them in only one place on the launcher.
fn pinned_mouse_controls(plan: MenuPlan) -> impl Iterator<Item = Check> {
    [
        Check::RightClickOrders,
        Check::MouseWheelZoom,
        Check::ScrollWheelQueue,
    ]
    .into_iter()
    .filter(move |&id| {
        !plan.shows_option(OptionsControlKey::EnhancementsPage) && preference_visible(plan, id)
    })
}

pub(super) fn controls(
    category: Category,
    panel: &menu_page::MenuPageLayout,
    wide: Option<&WideColumns>,
    plan: MenuPlan,
    has_mods: bool,
    px: impl Fn(RectPx) -> RectPx,
) -> Option<Vec<(Control, RectPx)>> {
    use LauncherButton::{Category as Link, Exit};
    use LauncherParentResult::{Back, Keyboard, Mods, Profiles};

    let mut controls = Vec::new();
    let x = 134;
    let right = 344;
    let back = panel.button_rect(MAIN_MENU_BUTTON)?;
    let mut column = |id, button| {
        if let Some(rect) = panel.button_rect(id) {
            controls.push((Control::Button(button), rect));
        }
    };
    match category {
        Category::LauncherMain => {
            column(KEYBOARD_BUTTON, Exit(Keyboard));
            let mut slot = 0usize;
            let mut next_slot = |button| {
                column(CATEGORY_BUTTONS[slot], button);
                slot += 1;
            };
            if plan.shows_profiles() {
                next_slot(Exit(Profiles));
            }
            if plan.shows_option(OptionsControlKey::EnhancementsPage) {
                next_slot(Link(Category::Enhancements));
            }
            if plan.shows_option(OptionsControlKey::ExperimentalPage) {
                next_slot(Link(Category::Experimental));
            }
            if plan.shows_option(OptionsControlKey::ExtensionsPage) {
                next_slot(Link(Category::Extensions));
            }
            if plan.shows_general_page() {
                next_slot(Link(Category::General));
            }
            if show_mods_button(plan, has_mods) {
                let rail = panel.right_panel;
                let rect =
                    rail.row_cell(rail.tile_count - 2, SDBTNANM_CELL_W_NARROW, SDBTNANM_CELL_H);
                controls.push((Control::Button(Exit(Mods)), rect));
            }
            controls.push((Control::Button(Exit(Back)), back));
        }
        Category::Enhancements
        | Category::Experimental
        | Category::Extensions
        | Category::General => {
            controls.push((Control::Button(Link(Category::LauncherMain)), back));
        }
        _ => return None,
    }
    if category == Category::General {
        let settings: Vec<Setting> = page_settings(category, plan)
            .into_iter()
            .filter(|setting| general_setting_visible(*setting, plan))
            .collect();
        let end = page_rows(&mut controls, &settings, FIRST_ROW, &px);
        if plan.shows_system(SystemElement::CheckForUpdates) {
            controls.extend(page_button(category, end, px));
        }
        return Some(controls);
    }
    let mut row = |control, rect| controls.push((control, px(rect)));
    if let (Category::LauncherMain, Some(columns)) = (category, wide) {
        columns.main(plan, &mut row);
        return Some(controls);
    }
    match category {
        Category::LauncherMain => {
            let x = 137;
            let right = 352;
            if plan.shows_profiles() {
                profile_selector(&mut row, 36, 600);
            }
            // Give the short Display section some of the room normally taken
            // by the hardware controls. The full page keeps its original rows.
            let plain_display = !plan.shows_system(SystemElement::VSync)
                && !plan.shows_system(SystemElement::LockCursor)
                && !plan.shows_system(SystemElement::GraphicsApi)
                && !plan.shows_option(OptionsControlKey::OriginalShape)
                && !plan.shows_option(OptionsControlKey::RenderInterpolation);
            let inset = if plain_display { 24 } else { 0 };
            section(&mut row, Category::Display, 46 + inset);
            slider(&mut row, Slider::Detail, x, 67 + inset, 181);
            combo(&mut row, Combo::Zoom, right, 67 + inset);
            check(&mut row, Check::FullScreen, x, 128 + inset);
            let show_language_here = plan.shows_main_page_language();
            let show_display_device =
                HAS_VSYNC && plan.shows_system(SystemElement::DisplayDevice);
            let show_graphics_api =
                HAS_GRAPHICS_API && plan.shows_system(SystemElement::GraphicsApi);
            if show_language_here {
                combo(&mut row, Combo::Language, right, 125 + inset);
            } else if show_display_device {
                combo(&mut row, Combo::Display, right, 125 + inset);
            }
            if show_graphics_api {
                combo(&mut row, Combo::GraphicsApi, right, 180);
            }
            let mut left_y = 152;
            if HAS_VSYNC && plan.shows_system(SystemElement::VSync) {
                check(&mut row, Check::VSync, x, left_y);
                left_y += 24;
            }
            if plan.shows_system(SystemElement::LockCursor) {
                check(&mut row, Check::LockCursor, x, left_y);
                left_y += 24;
            }
            if plan.shows_option(OptionsControlKey::OriginalShape) {
                check(&mut row, Check::OriginalShape, x, left_y);
                left_y += 22;
            }
            if plan.shows_option(OptionsControlKey::RenderInterpolation) {
                // RenderInterpolation spans both columns (width 390); keep it
                // clear of GraphicsApi (y=180..225) and Language/Display (y=125..176).
                let right_clear_y = if show_graphics_api {
                    225
                } else if show_language_here || show_display_device {
                    176
                } else {
                    152
                };
                let interp_y = left_y.max(right_clear_y);
                check_with_width(&mut row, Check::RenderInterpolation, x, interp_y, 390);
            }

            let mut queues = queue_controls(plan).peekable();
            let mut pinned = pinned_mouse_controls(plan).peekable();
            let show_output = HAS_AUDIO_OUTPUT && plan.shows_system(SystemElement::AudioOutput);
            let (ui_y, audio_y) = if queues.peek().is_some() {
                section(&mut row, Category::Gameplay, 252);
                for (id, column) in queues.zip([x, right]) {
                    check(&mut row, id, column, 279);
                }
                (if pinned.peek().is_some() { 308 } else { 316 }, 440)
            } else {
                // Balance the three remaining sections and keep the volume
                // sliders clear of the footer when Output Device is available.
                (
                    if plain_display { 260 } else { 274 },
                    if show_output { 415 } else { 423 },
                )
            };
            section(&mut row, Category::Interface, ui_y);
            check(&mut row, Check::Tooltips, x, ui_y + 32);
            check(&mut row, Check::TargetLines, x, ui_y + 56);
            check(&mut row, Check::ShowHidden, x, ui_y + 80);
            slider(&mut row, Slider::Scroll, right, ui_y + 33, 181);
            for (id, (column, offset)) in pinned.zip([(right, 80), (x, 104), (right, 104)]) {
                check(&mut row, id, column, ui_y + offset);
            }

            section(&mut row, Category::Audio, audio_y);
            let volumes_y = if show_output {
                combo(&mut row, Combo::AudioOutput, x, audio_y + 18);
                audio_y + 70
            } else {
                audio_y + 33
            };
            for (index, id) in [Slider::Score, Slider::Sound, Slider::Voice]
                .into_iter()
                .enumerate()
            {
                let setting = Setting::Slider(id);
                let x = 126 + index as i32 * 144;
                row(
                    Control::Label(PageLabel::Caption(setting)),
                    RectPx::new(x, volumes_y, 129, 17),
                );
                row(
                    Control::Setting(setting),
                    RectPx::new(x, volumes_y + 22, 129, 22),
                );
            }
        }
        Category::Enhancements => {
            heading(&mut row, "VERA:EnhancementsHeading", 46);
            for (id, xp, y) in [
                (Combo::Language, x, 70),
                (Combo::Sidebar, x, 129),
                (Combo::HealthBars, x, 186),
                (Combo::ColorVision, right, 70),
            ] {
                combo(&mut row, id, xp, y);
            }
            let width = 181;
            slider(&mut row, Slider::SidebarColumns, right, 129, width);
            slider(&mut row, Slider::HouseColorStrength, right, 186, width);
            let mut bottom = 252;
            for (column, boxes) in [
                (
                    x,
                    [
                        Check::AutoRepair,
                        Check::HdRadar,
                        Check::CompactSuperTimers,
                        Check::DetailedEvaText,
                        Check::GroupedSuperTimers,
                        Check::ScrollWheelQueue,
                    ],
                ),
                (
                    right,
                    [
                        Check::RightClickOrders,
                        Check::MinimapBeacons,
                        Check::MouseWheelZoom,
                        Check::YrOriginalStyle,
                        Check::ConvenienceHelp,
                        Check::AllowCheats,
                    ],
                ),
            ] {
                let mut y = 252;
                for id in boxes.into_iter().filter(|&id| preference_visible(plan, id)) {
                    check(&mut row, id, column, y);
                    y += 24;
                }
                bottom = bottom.max(y);
            }
            check_with_width(&mut row, Check::MixEditionPlaylists, x, bottom, 420);
            let mut next_y = bottom + 26;
            if preference_visible(plan, Check::MouseWheelZoom) {
                slider(&mut row, Slider::WheelZoomStep, x, next_y, width);
                slider(&mut row, Slider::WheelZoomSmoothness, right, next_y, width);
                next_y += 50;
            }
            slider(&mut row, Slider::EvaNotificationCompensation, x, next_y, width);
            // The right column is free beside the last slider.
            check(&mut row, Check::DistanceSound, right, next_y + 22);
        }
        Category::Experimental => {
            // Enhancements' heading place, with its rows 28 pixels under it.
            heading(&mut row, "VERA:ExperimentalHeading", 46);
            let top = 74;
            for (i, id) in [
                Check::SmoothOnlineMenus,
                Check::ShowStringKeys,
                Check::PerformanceStats,
                #[cfg(target_os = "android")]
                Check::Ra2Mode,
                Check::WideMainMenu,
            ]
            .into_iter()
            .filter(|&id| preference_visible(plan, id))
            .enumerate()
            {
                check(&mut row, id, x, top + i as i32 * 24);
            }
            check(&mut row, Check::SkipIntro, right, top);
            check(&mut row, Check::VeraIcon, right, top + 24);
            if HAS_HD_MAP_PREVIEWS {
                check(&mut row, Check::HdMapPreviews, right, top + 48);
            }
            if HAS_VSYNC {
                check_with_width(
                    &mut row,
                    Check::HighRefreshRateInBattle,
                    right,
                    top + 72,
                    255,
                );
            }
            if HAS_CHECK_FOR_UPDATES {
                row(
                    Control::Button(LauncherButton::CheckForUpdates),
                    RectPx::new(right, top + 105, 140, 24),
                );
            }
            // The experimental features, under their master switch.
            heading(&mut row, "VERA:ExperimentalFeaturesHeading", 224);
            check_with_width(&mut row, Check::ExperimentalMaster, x, 250, 420);
            check_with_width(&mut row, Check::SidebarSixTabs, x, 276, 420);
            #[cfg(target_os = "android")]
            check_with_width(&mut row, Check::TouchHudCompactDrawers, x, 302, 420);
            let below = if cfg!(target_os = "android") {
                328
            } else {
                302
            };
            check_with_width(&mut row, Check::PerFactoryQueues, x, below, 420);
            // The chat box and its top-left list share a row: a three-row
            // list opening any lower would run past the status line at 800x600.
            let chat_y = below + 26;
            check_with_width(&mut row, Check::ChatBox, x, chat_y, 200);
            combo(&mut row, Combo::ChatBoxTopLeft, right, chat_y);
            let next_y = chat_y + 62;
            check_with_width(&mut row, Check::LeftSupportPowerBar, x, next_y, 420);
            combo(&mut row, Combo::LeftSupportPowerLayout, x, next_y + 28);
            combo(&mut row, Combo::LeftSupportPowerScale, right, next_y + 28);
            check_with_width(&mut row, Check::LeftSupportPowerNumbers, x, next_y + 90, 420);
            // BuildPerimeter is short across locales; share its row with MultiModMode
            // so longer labels like SidebarSixTabs keep their full 420px width.
            check_with_width(&mut row, Check::BuildPerimeter, x, next_y + 118, 240);
            check_with_width(&mut row, Check::MultiModMode, x + 250, next_y + 118, 170);
            check_with_width(&mut row, Check::PlacementPreview, x, next_y + 144, 420);
        }
        Category::Extensions => {
            let upper = 50;
            let lower = 204;
            // NPatch's three-row dropdown ends below `lower`'s label; the next
            // combo in the column starts under it.
            let under_npatch = lower + 126;
            for (heading, id, column, y) in [
                ("VERA:ExtensionsAresHeading", Combo::Ares, x, upper),
                ("VERA:KratosSetting", Combo::Kratos, right, upper),
                ("VERA:NPatchSetting", Combo::Npatch, x, lower),
                ("VERA:PhobosSetting", Combo::Phobos, x, under_npatch),
            ] {
                row(
                    Control::Label(PageLabel::Localized(heading)),
                    RectPx::new(column, y, OPTIONS_COMBO_W, 17),
                );
                row(
                    Control::Setting(Setting::List(id)),
                    RectPx::new(column, y + 28, OPTIONS_COMBO_W, COMBO_FACE_H),
                );
            }
            row(
                Control::Label(PageLabel::Localized("VERA:ExtensionsVeraHeading")),
                RectPx::new(right, lower, OPTIONS_COMBO_W, 17),
            );
            let touch_checks: &[Check] = &[
                #[cfg(target_os = "android")]
                Check::TouchControls,
                #[cfg(target_os = "android")]
                Check::TouchCameraStick,
                #[cfg(target_os = "android")]
                Check::PinchZoom,
            ];
            let pitch = 20;
            for (i, &id) in touch_checks.iter().enumerate() {
                check_with_width(
                    &mut row,
                    id,
                    right - 7,
                    lower + 28 + i as i32 * pitch,
                    OPTIONS_COMBO_W,
                );
            }
            // VERA's HD art switch (`render::hd_switch`).
            let hd_y = lower + 34 + touch_checks.len() as i32 * pitch;
            combo(&mut row, Combo::HdLook, right, hd_y);
            // The co-pilot and its permission to give orders, beside Phobos.
            row(
                Control::Label(PageLabel::Localized("VERA:Copilot")),
                RectPx::new(right, under_npatch, OPTIONS_COMBO_W, 17),
            );
            row(
                Control::Setting(Setting::List(Combo::Copilot)),
                RectPx::new(right, under_npatch + 28, OPTIONS_COMBO_W, COMBO_FACE_H),
            );
            check_with_width(
                &mut row,
                Check::AutomationAllowed,
                right - 7,
                under_npatch + 60,
                OPTIONS_COMBO_W,
            );
            #[cfg(target_os = "android")]
            {
                // Start under Phobos's open three-row dropdown and keep the
                // checkbox hit area clear of the reset button.
                let reset_x = right + 50;
                let reset_y = under_npatch + 146;
                check_with_width(
                    &mut row,
                    Check::ClassicTouch,
                    x - 7,
                    reset_y + 4,
                    reset_x - x - 8,
                );
                row(
                    Control::Button(LauncherButton::ResetPlacementOffset),
                    RectPx::new(reset_x, reset_y, 130, 24),
                );
                slider(&mut row, Slider::PlacementOffsetX, x, reset_y + 31, 181);
                slider(&mut row, Slider::PlacementOffsetY, right, reset_y + 31, 181);
            }
        }
        _ => unreachable!(),
    }
    Some(controls)
}

/// The x of the wide main page's three columns, in the shell's 800x600
/// pixels. The middle column holds UI and any enabled queue controls.
pub(super) struct WideColumns([i32; 3]);

/// A column holds a box's caption; its sliders and lists keep their authored
/// sizes, which their frame art is made for.
pub(super) const WIDE_COLUMN_W: i32 = 240;
const WIDE_GAP_MIN: i32 = 20;
const WIDE_GAP_MAX: i32 = 52;
const WIDE_MARGIN: i32 = 12;
const WIDE_TOP: i32 = 48;
/// From a section's heading to its first row, and between its rows: one for
/// a slider or a list with its caption over it, one for a box.
const WIDE_HEADING_H: i32 = 34;
const WIDE_ROW_H: i32 = 56;
const WIDE_BOX_H: i32 = 27;
/// Room between a section's last slider or list and its first box, and
/// between two sections.
const WIDE_BOX_GAP: i32 = 6;
const WIDE_SECTION_GAP: i32 = 28;

impl WideColumns {
    /// The columns centred in the space left of the docked right panel, which
    /// starts `spare` pixels left of the authored page. None where they do
    /// not fit, below about 16:10.
    pub(super) fn new(spare: i32) -> Option<Self> {
        let content = spare + 800 - crate::ui::shell::geom::RIGHT_PANEL_WIDTH;
        let room = content - 3 * WIDE_COLUMN_W - 2 * WIDE_MARGIN;
        if room < 2 * WIDE_GAP_MIN {
            return None;
        }
        let step = WIDE_COLUMN_W + (room / 2).min(WIDE_GAP_MAX);
        let left = (content - 2 * step - WIDE_COLUMN_W) / 2 - spare;
        Some(Self([0, 1, 2].map(|column| left + column * step)))
    }

    /// The main page's controls, each once, as the 4:3 page has them.
    fn main(&self, plan: MenuPlan, row: &mut impl FnMut(Control, RectPx)) {
        let [display, middle, audio] = self.0;
        if plan.shows_profiles() {
            profile_selector(row, display, audio + WIDE_COLUMN_W);
        }
        let y = wide_heading(row, Category::Display, display, WIDE_TOP);
        slider(row, Slider::Detail, display, y, 181);
        let lists = [
            Some(Combo::Zoom),
            plan.shows_main_page_language().then_some(Combo::Language),
            (HAS_VSYNC && plan.shows_system(SystemElement::DisplayDevice))
                .then_some(Combo::Display),
            (HAS_GRAPHICS_API && plan.shows_system(SystemElement::GraphicsApi))
                .then_some(Combo::GraphicsApi),
        ];
        let mut y = y + WIDE_ROW_H;
        for id in lists.into_iter().flatten() {
            combo(row, id, display, y);
            y += WIDE_ROW_H;
        }
        let boxes = [
            Some(Check::FullScreen),
            (HAS_VSYNC && plan.shows_system(SystemElement::VSync)).then_some(Check::VSync),
            plan.shows_system(SystemElement::LockCursor)
                .then_some(Check::LockCursor),
            plan.shows_option(OptionsControlKey::OriginalShape)
                .then_some(Check::OriginalShape),
            plan.shows_option(OptionsControlKey::RenderInterpolation)
                .then_some(Check::RenderInterpolation),
        ];
        wide_boxes(row, boxes.into_iter().flatten(), display, y);

        let y = wide_heading(row, Category::Interface, middle, WIDE_TOP);
        slider(row, Slider::Scroll, middle, y, 181);
        let boxes = [Check::Tooltips, Check::TargetLines, Check::ShowHidden];
        let end = wide_boxes(
            row,
            boxes.into_iter().chain(pinned_mouse_controls(plan)),
            middle,
            y + WIDE_ROW_H,
        );
        let mut queues = queue_controls(plan).peekable();
        if queues.peek().is_some() {
            let y = wide_heading(row, Category::Gameplay, middle, end + WIDE_SECTION_GAP);
            wide_boxes(row, queues, middle, y);
        }

        let mut y = wide_heading(row, Category::Audio, audio, WIDE_TOP);
        if HAS_AUDIO_OUTPUT && plan.shows_system(SystemElement::AudioOutput) {
            combo(row, Combo::AudioOutput, audio, y);
            y += WIDE_ROW_H;
        }
        for id in [Slider::Score, Slider::Sound, Slider::Voice] {
            slider(row, id, audio, y, 181);
            y += WIDE_ROW_H;
        }
    }
}

/// `category`'s heading over a column at `x`; where its first row starts.
fn wide_heading(row: &mut impl FnMut(Control, RectPx), category: Category, x: i32, y: i32) -> i32 {
    row(
        Control::Label(PageLabel::Section(category)),
        RectPx::new(x, y, WIDE_COLUMN_W, 17),
    );
    y + WIDE_HEADING_H
}

/// `boxes` down a column at `x`, clear of the row above; where they end.
fn wide_boxes(
    row: &mut impl FnMut(Control, RectPx),
    boxes: impl IntoIterator<Item = Check>,
    x: i32,
    y: i32,
) -> i32 {
    let mut y = y + WIDE_BOX_GAP;
    for id in boxes {
        row(
            Control::Setting(Setting::Checkbox(id)),
            RectPx::new(x, y, WIDE_COLUMN_W, 17),
        );
        y += WIDE_BOX_H;
    }
    y
}

fn section(row: &mut impl FnMut(Control, RectPx), category: Category, y: i32) {
    row(
        Control::Label(PageLabel::Section(category)),
        RectPx::new(36, y, 240, 17),
    );
}

fn heading(row: &mut impl FnMut(Control, RectPx), key: &'static str, y: i32) {
    row(
        Control::Label(PageLabel::Localized(key)),
        RectPx::new(46, y, 240, 17),
    );
}

fn check(row: &mut impl FnMut(Control, RectPx), id: Check, x: i32, y: i32) {
    check_with_width(row, id, x, y, 208);
}

fn check_with_width(row: &mut impl FnMut(Control, RectPx), id: Check, x: i32, y: i32, width: i32) {
    row(
        Control::Setting(Setting::Checkbox(id)),
        RectPx::new(x + 7, y, width, 17),
    );
}

/// The active profile governs the whole page. Keep it above every section.
fn profile_selector(row: &mut impl FnMut(Control, RectPx), x: i32, right: i32) {
    const WIDTH: i32 = 207;
    let description = x + WIDTH + 14;
    row(
        Control::Setting(Setting::List(Combo::Profile)),
        RectPx::new(x, 13, WIDTH, COMBO_FACE_H),
    );
    row(
        Control::Label(PageLabel::ProfileDescription),
        RectPx::new(description, 13, right - description, COMBO_FACE_H),
    );
}

fn combo(row: &mut impl FnMut(Control, RectPx), id: Combo, x: i32, y: i32) {
    let setting = Setting::List(id);
    row(
        Control::Label(PageLabel::Caption(setting)),
        RectPx::new(x, y, 180, 17),
    );
    row(
        Control::Setting(setting),
        RectPx::new(x, y + 21, OPTIONS_COMBO_W, COMBO_FACE_H),
    );
}

pub(super) fn shows_value(id: Slider) -> bool {
    matches!(
        id,
        Slider::HouseColorStrength | Slider::WheelZoomStep | Slider::WheelZoomSmoothness
    ) || id.plaque_reserve() != 0
}

fn slider(row: &mut impl FnMut(Control, RectPx), id: Slider, x: i32, y: i32, width: i32) {
    let setting = Setting::Slider(id);
    if id == Slider::EvaNotificationCompensation {
        // Place the caption above the track and the rate value label directly
        // below the track, left-aligned, while keeping the authored 181x22 art.
        row(
            Control::Label(PageLabel::Caption(setting)),
            RectPx::new(x, y, 200, 17),
        );
        row(Control::Setting(setting), RectPx::new(x, y + 21, width, 22));
        row(
            Control::Label(PageLabel::Step(id)),
            RectPx::new(x, y + 46, width, 17),
        );
        return;
    }
    let label_w = if shows_value(id) { width } else { width - 62 };
    row(
        Control::Label(PageLabel::Caption(setting)),
        RectPx::new(x, y, label_w, 17),
    );
    if !shows_value(id) {
        row(
            Control::Label(PageLabel::Step(id)),
            RectPx::new(x + label_w, y, 62, 17),
        );
    }
    row(Control::Setting(setting), RectPx::new(x, y + 21, width, 22));
}
