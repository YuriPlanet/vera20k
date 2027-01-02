//! Text draw helpers for the skirmish shell renderer.
//!
//! Owns localized labels, text rect conversion, modal/listbox text,
//! status help text, and start-marker number labels.

use crate::app::frontend::main_menu_shell_render::shell_reveal_path_a;
use crate::app::frontend::shell_art::ShellArt;
use crate::i18n::{tr, tr_count, tr_fill};
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::{BitFont, TextRaster};
use crate::render::shell_paint::{self, PaintLabel};
use crate::render::shell_text::{ScissorRect, ShellTextDraw, TextRect};
use crate::skirmish_launch::{LaunchCountry, LaunchStartPosition};
use crate::ui::shell::geom::{ShellAlign, ShellScale};
use crate::ui::shell::static_reveal::StaticPaint;
use crate::ui::skirmish_shell::{
    COMBO_FACE_H, COMBO_TEXT_LEFT_INSET, ChooseMapModalLayout, RandomMapSetupLayout, RectPx,
    SkirmishAiRowType, SkirmishCheckboxId, SkirmishComboId, SkirmishComboItem,
    SkirmishCountryChoice, SkirmishShellLayout, combo_text_rect,
};

use super::gui_paint::{
    ButtonArt, CellRow, FrameArt, GuiStyle, HostRows, paint_gui_into, paint_gui_with,
};
use super::{
    COMBODROPWIN_TEXT_TRUNCATION_SCROLLBAR_RESERVE_PX, SHELL_CONTROL_TEXT_DEPTH,
    SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F, SHELL_LABEL_TEXT_RGB,
};
use crate::app::types::ImeState;
use crate::app::maps::Maps;
use crate::app::strings::Strings;
use crate::assets::csf_file::CsfFile;
use crate::render::hud_paint::{HudPaint, Material};
use crate::ui::shell::controller::DialogController;
use crate::ui::skirmish_shell::SkirmishShellState;

pub fn checkbox_label(id: SkirmishCheckboxId) -> (&'static str, &'static str) {
    match id {
        SkirmishCheckboxId::ShortGame0x54e => ("GUI:ShortGame", "Short Game"),
        SkirmishCheckboxId::McvRepacks0x693 => ("GUI:MCVRepacks", "MCV Repacks"),
        SkirmishCheckboxId::CratesAppear0x696 => ("GUI:CratesAppear", "Crates Appear"),
        SkirmishCheckboxId::SuperWeapons0x69a => ("GUI:SuperWeaponsAllowed", "Super Weapons"),
        SkirmishCheckboxId::BuildOffAlly0x69d => ("GUI:BuildOffAlly", "Build Off Ally"),
    }
}

fn team_label_spec(team: i32) -> (&'static str, &'static str) {
    match team {
        0 => ("LETTER_A", "A"),
        1 => ("LETTER_B", "B"),
        2 => ("LETTER_C", "C"),
        3 => ("LETTER_D", "D"),
        _ => ("GUI:NoneAsSymbols", "None"),
    }
}

pub fn team_label(strings: &Strings, team: i32) -> String {
    room_team_label(team).unwrap_or_else(|| {
        let (key, fallback) = team_label_spec(team);
        strings.label(key, fallback)
    })
}

/// A VERA room's teams past gamemd's A to D, as the lobby names them: the
/// alphabet's next letters.
fn room_team_label(team: i32) -> Option<String> {
    let team = u32::try_from(team)
        .ok()
        .filter(|team| *team >= u32::from(crate::skirmish_launch::NATIVE_TEAMS))?;
    Some(
        char::from_u32(u32::from(b'A') + team)
            .filter(char::is_ascii_uppercase)
            .map_or_else(|| (team + 1).to_string(), String::from),
    )
}

pub fn combo_item_label(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    item: SkirmishComboItem,
) -> String {
    match item {
        SkirmishComboItem::AiType(row_type) => {
            let (key, fallback) = row_type.label();
            strings.label(key, fallback)
        }
        SkirmishComboItem::Country(SkirmishCountryChoice::Random) => {
            strings.label("GUI:RandomAsSymbols", "Random")
        }
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(country)) => {
            country_label(rules, strings.table(), country)
        }
        // The network rooms' own word (`shell_network_setup::view`).
        SkirmishComboItem::Country(SkirmishCountryChoice::Observer) => {
            strings.label("GUI:Observer", "Observer")
        }
        SkirmishComboItem::ColorSentinel(_) => {
            // The source-line immediate `0x20A` is not a string id; the
            // adjacent load supplies `GUI:RandomAsSymbols` to the color combo.
            strings.label("GUI:RandomAsSymbols", "Random")
        }
        SkirmishComboItem::Color(_) => String::new(),
        SkirmishComboItem::Start(start) => match start {
            LaunchStartPosition::Auto => strings.label("GUI:RandomAsSymbols", "Random"),
            LaunchStartPosition::Position(idx) => (idx + 1).to_string(),
        },
        SkirmishComboItem::Team(team) => team_label(strings, team),
        SkirmishComboItem::TeamTool { tool, refusal } => {
            crate::ui::team_tools::team_tool_text(tool, refusal)
        }
        SkirmishComboItem::TeamHeading => crate::ui::team_tools::presets_heading(),
        SkirmishComboItem::SeatAction { action, .. } => {
            crate::ui::team_tools::seat_action_text(action)
        }
        SkirmishComboItem::ProfileChoice(_) => String::new(),
        SkirmishComboItem::CustomizeProfiles => tr("VERA:ProfileMenuCustomize"),
        SkirmishComboItem::CopilotOff => tr("VERA:CopilotOff"),
        SkirmishComboItem::CopilotAutomation(on) => format!(
            "{}: {}",
            tr("VERA:AllowAutomation"),
            tr(if on {
                "VERA:ProfileValueOn"
            } else {
                "VERA:ProfileValueOff"
            })
        ),
        SkirmishComboItem::CopilotChoice(_) => String::new(),
    }
}

/// Country UIName from the retained HouseType reader (511850), resolved by
/// the fixed CSF catalog as native4E3A00 uses it. A missing raw UIName remains
/// empty; the country catalog decides whether that row is eligible.
pub fn country_label(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    csf: Option<&CsfFile>,
    country: LaunchCountry,
) -> String {
    if let Some(rules) = rules {
        let Some(id) = rules.country_name(country.index()) else {
            return String::new();
        };
        let (key, _) = rules.country_display_name_sources(id);
        return key
            .and_then(|key| csf.and_then(|csf| csf.get(key)))
            .unwrap_or("")
            .to_owned();
    }
    String::new()
}

/// Retail provenance: disabled `OwnerDraw_Button_00612B70` replaces the normal
/// yellow label with its disabled color at `0x00612F5F`
/// ([`crate::render::shell_paint::SHELL_TEXT_RGB_DISABLED`]).
pub fn button_label_color_for_disabled(disabled: bool) -> [f32; 3] {
    if disabled {
        crate::render::shell_paint::SHELL_TEXT_RGB_DISABLED
    } else {
        SHELL_LABEL_TEXT_RGB
    }
}

pub fn combo_face_text_color(disabled: bool) -> [f32; 3] {
    if disabled {
        SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F
    } else {
        SHELL_LABEL_TEXT_RGB
    }
}

/// The owner-draw button's caption rect: the `0x612B70` type-1 offsets stay
/// authored, so `scale` maps the button's device rect back for them and stretches
/// the result. `RETAIL_SCALE` reproduces the plain offsets.
pub fn button_label_rect_px(rect: RectPx, pressed: bool, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        crate::app::frontend::shell_pass::owner_draw_button_label_rect(rect, pressed)
    })
}

/// [`TextRect::of`], under the name `gui_paint` calls it by.
pub fn rect_to_text_rect(rect: RectPx) -> TextRect {
    TextRect::of(rect)
}

pub fn combo_dropdown_text_fit_width(content: RectPx, scale: ShellScale) -> u32 {
    // As on the combo face: the truncation test runs on gamemd's glyph metrics,
    // so the stretched row's width goes back to the units the caption draws in.
    let reserve =
        (COMBODROPWIN_TEXT_TRUNCATION_SCROLLBAR_RESERVE_PX as f32 * scale.factor()) as i32;
    ((content.w - reserve).max(0) as f32 / scale.factor())
        .round()
        .max(0.0) as u32
}

pub fn combo_face_text_fit_width(rect: RectPx, scale: ShellScale) -> u32 {
    // The truncation test runs on gamemd's glyph metrics, so the stretched face's
    // width is taken back to the units the caption is centred in.
    let text = combo_text_rect(rect, scale);
    (text.w as f32 / scale.factor()).round().max(0.0) as u32
}

pub fn combo_face_text_draw_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        RectPx::new(
            rect.x + COMBO_TEXT_LEFT_INSET,
            rect.y,
            (rect.w - COMBO_TEXT_LEFT_INSET).max(0),
            COMBO_FACE_H,
        )
    })
}

/// An owner-drawn label in `fit_width`: squeezed until it fits
/// ([`BitFont::fit_line`]) and cut only as far as the tightest squeeze still
/// leaves over. `draw` gets the text while the font draws at that squeeze.
pub fn fit_owner_draw_label<R>(
    font: &BitFont,
    label: &str,
    fit_width: u32,
    draw: impl FnOnce(&str) -> R,
) -> R {
    font.fitted(font.fit_line(label, fit_width), |font| {
        draw(&font.truncate_to_width(label, fit_width))
    })
}

fn rects_intersect(a: RectPx, b: RectPx) -> bool {
    a.w > 0
        && a.h > 0
        && b.w > 0
        && b.h > 0
        && a.x < b.x + b.w
        && a.x + a.w > b.x
        && a.y < b.y + b.h
        && a.y + a.h > b.y
}

pub(in crate::app::frontend) fn text_covered_by_overlay(rect: RectPx, overlays: &[RectPx]) -> bool {
    overlays
        .iter()
        .any(|overlay| rects_intersect(rect, *overlay))
}

/// The texts `0x102` holds for its heading, game type and map name statics
/// (`0x006AEC86`, `0x006AEC8D`; again after Use Map, `0x006ADA99`); its SHOW
/// completion hands them to [`crate::ui::skirmish_shell::SkirmishStatics`].
pub fn skirmish_right_panel_label_strings(
    shell: &SkirmishShellState,
    maps: &Maps,
    strings: &Strings,
) -> (String, String, String) {
    let title = strings.label("GUI:SkirmishGame", "Skirmish Game");
    let game_type = shell
        .selected_mode()
        .resolve(maps.modes())
        .map(|mode| strings.label(&mode.ui_name_key, &mode.ui_name_key))
        .unwrap_or_else(|| strings.label("GUI:Battle", "Battle"));
    let map_label = skirmish_selected_map_name(shell, maps)
        .map_or_else(|| strings.label("GUI:None", "None"), str::to_owned);
    (title, game_type, map_label)
}

pub fn skirmish_selected_map_name<'a>(
    shell: &SkirmishShellState,
    maps: &'a Maps,
) -> Option<&'a str> {
    maps.catalog()
        .shell_maps()
        .get(shell.selected_map_idx())
        .map(|map| map.display_name.as_str())
}

/// A kind-1 static's label: the Path-A reveal of its text in its window
/// (kind-1 paint passes the window's horizontal alignment only,
/// `0x00615A81`).
pub fn static_label(
    shown: StaticPaint<'_>,
    rect: RectPx,
    align: ShellAlign,
) -> PaintLabel<'static> {
    PaintLabel {
        text: shown.text.to_owned().into(),
        rect,
        align,
        rgb: SHELL_LABEL_TEXT_RGB,
        path_a_reveal: Some(shell_reveal_path_a(shown.window)),
    }
}

/// A status line's label, top-left in its window and running on along the
/// bar (`status_text_rect`); nothing while it is hidden or blank.
pub fn status_line_label(
    shown: Option<StaticPaint<'_>>,
    window: RectPx,
) -> Option<PaintLabel<'static>> {
    let rect = crate::ui::shell::layout::status_text_rect(window);
    shown
        .filter(|shown| !shown.text.is_empty())
        .map(|shown| static_label(shown, rect, ShellAlign::NONE))
}

/// Paint `0x102`'s kind-1 statics for this recomposition. While a slide runs
/// it blits the top panel over the heading, game type and map name; the
/// status line keeps what it painted when the dialog showed.
pub fn paint_skirmish_statics(
    skirmish_shell_state: &mut SkirmishShellState,
    layout: &SkirmishShellLayout,
    sliding: bool,
) -> Vec<PaintLabel<'static>> {
    let shown = skirmish_shell_state
        .statics_mut()
        .paint(crate::util::time::Instant::now(), sliding);
    use crate::ui::skirmish_shell::{GAME_TYPE_STATIC, MAP_LABEL_STATIC, TITLE_STATIC};
    [
        (shown.heading, layout.static_rect(TITLE_STATIC)),
        (shown.game_type, layout.static_rect(GAME_TYPE_STATIC)),
        (shown.map_label, layout.static_rect(MAP_LABEL_STATIC)),
    ]
    .into_iter()
    .filter_map(|(shown, rect)| shown.map(|shown| static_label(shown, rect, ShellAlign::H_CENTER)))
    .chain(status_line_label(shown.status_line, layout.status_help))
    .collect()
}

/// A family dialog's heading and status line for this recomposition
/// ([`crate::ui::shell::static_reveal::DialogStatics::paint`]).
pub fn dialog_statics_labels(
    statics: &mut crate::ui::shell::static_reveal::DialogStatics,
    title: RectPx,
    status_line: RectPx,
    sliding: bool,
) -> Vec<PaintLabel<'static>> {
    let shown = statics.paint(crate::util::time::Instant::now(), sliding);
    shown
        .heading
        .map(|shown| static_label(shown, title, ShellAlign::PANEL_TITLE))
        .into_iter()
        .chain(status_line_label(shown.status_line, status_line))
        .collect()
}

/// The dialog's text: the kind-1 statics (`statics`, from
/// [`paint_skirmish_statics`]) and the widgets' texts, the name box's among
/// them (`widgets`, [`super::gui_paint`]).
pub fn build_shell_text_draws(
    bit_font: &BitFont,
    layout: &SkirmishShellLayout,
    statics: &[PaintLabel<'_>],
    widgets: Vec<ShellTextDraw>,
) -> Vec<ShellTextDraw> {
    let mut shell_draws = shell_paint::paint_labels_at_depth_scaled(
        bit_font,
        statics,
        SHELL_CONTROL_TEXT_DEPTH,
        layout.scale.factor(),
    );
    shell_draws.extend(widgets);
    shell_draws
}

/// The combo entries the page's labels answer for: every item a row's list can
/// draw, the country catalog, and the two menus. The Team items come from the
/// same owner as the Team combos ([`crate::ui::skirmish_shell::team_items`]),
/// so a map past gamemd's eight starts labels E..O instead of leaving them
/// blank.
fn label_items(
    shell: &crate::ui::skirmish_shell::SkirmishShellState,
    maps: &[crate::map::scenario_menu::MapMenuEntry],
) -> Vec<SkirmishComboItem> {
    use crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT;
    let ai = [
        SkirmishAiRowType::None,
        SkirmishAiRowType::Easy,
        SkirmishAiRowType::Normal,
        SkirmishAiRowType::Hard,
        SkirmishAiRowType::Vera,
    ]
    .into_iter()
    .chain(shell.bots().row_types())
    .map(SkirmishComboItem::AiType);
    let starts = std::iter::once(LaunchStartPosition::Auto)
        .chain((0..SKIRMISH_MAX_SLOT_COUNT as u8).map(LaunchStartPosition::Position))
        .map(SkirmishComboItem::Start);
    let teams = crate::ui::skirmish_shell::team_items(shell, maps);
    // VERA's Quick Team Setup and Bulk Seat Actions: their items as the
    // rows stand now, a greyed one with why.
    let menus = [
        SkirmishComboId::TeamMenu,
        SkirmishComboId::SeatMenu,
        SkirmishComboId::ProfileMenu,
        SkirmishComboId::CopilotMenu,
    ]
    .into_iter()
    .flat_map(|menu| crate::ui::skirmish_shell::combo_items(shell, maps, menu));
    ai.into_iter()
        .chain(shell.country_catalog().items().iter().copied())
        // VERA: the player's own list ends with Observer.
        .chain([SkirmishComboItem::Country(SkirmishCountryChoice::Observer)])
        .chain([SkirmishComboItem::ColorSentinel(-2)])
        .chain(starts)
        .chain(teams)
        .chain(menus)
        .collect()
}

/// A bot row's word (RFC 0001 6j): its file name without `.wasm`.
fn bot_label(shell: &crate::ui::skirmish_shell::SkirmishShellState, n: u8) -> String {
    let name = shell
        .bots()
        .get(n)
        .map_or("", |bot| strip_wasm_suffix(&bot.file));
    crate::i18n::tr_fill("VERA:BotChoice", &[("name", &name)])
}

fn strip_wasm_suffix(file: &str) -> &str {
    file.len()
        .checked_sub(5)
        .filter(|&n| file.get(n..).is_some_and(|ext| ext.eq_ignore_ascii_case(".wasm")))
        .map_or(file, |n| &file[..n])
}

/// The words `0x102`'s widgets show ([`crate::ui::skirmish_shell::page::sync`]).
pub fn skirmish_labels(
    shell: &SkirmishShellState,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
) -> crate::ui::skirmish_shell::page::SkirmishLabels {
    let entries = maps.catalog().shell_maps();
    let copilot_files = shell.copilot_files();
    let selected_copilot = shell.selected_copilot();
    let items = label_items(shell, entries)
        .into_iter()
        .map(|item| {
            let label = match item {
                SkirmishComboItem::AiType(SkirmishAiRowType::Bot(n)) => bot_label(shell, n),
                SkirmishComboItem::ProfileChoice(idx) => shell
                    .profile_choices()
                    .get(idx)
                    .map(|choice| {
                        if choice.active {
                            format!("* {}", choice.label)
                        } else {
                            choice.label.clone()
                        }
                    })
                    .unwrap_or_default(),
                SkirmishComboItem::CopilotOff => {
                    let off = tr("VERA:CopilotOff");
                    if selected_copilot.is_empty() {
                        format!("* {off}")
                    } else {
                        off
                    }
                }
                SkirmishComboItem::CopilotChoice(idx) => copilot_files
                    .get(idx)
                    .map(|&file| {
                        let name = crate::bot_files::copilot_display_label(file, &copilot_files);
                        if file.eq_ignore_ascii_case(selected_copilot) {
                            format!("* {name}")
                        } else {
                            name
                        }
                    })
                    .unwrap_or_default(),
                item => combo_item_label(rules, strings, item),
            };
            (item, label)
        })
        .collect();
    let active_profile = shell
        .active_profile_label()
        .map(str::to_owned)
        .unwrap_or_else(|| tr("VERA:ProfileNameDefault"));
    let active_copilot = if selected_copilot.is_empty() {
        tr("VERA:CopilotOff")
    } else {
        crate::bot_files::copilot_display_label(selected_copilot, &copilot_files)
    };
    crate::ui::skirmish_shell::page::SkirmishLabels {
        items,
        random_country: strings.label("GUI:RandomEx", "Random"),
        menus: [
            tr(crate::ui::team_tools::TEAM_MENU_KEY),
            tr(crate::ui::team_tools::SEAT_MENU_KEY),
            crate::i18n::tr_fill("VERA:ProfileMenuCaption", &[("name", &active_profile)]),
            crate::i18n::tr_fill("VERA:CopilotMenuCaption", &[("name", &active_copilot)]),
        ],
        // VERA captions the map button "Choose Map", as its room does
        // (`SetupDialog::button_label`): retail's "Customize Battle" reads as
        // the settings Game Options keeps.
        buttons: [
            ("GUI:StartGame", "Start Game"),
            ("VERA:ChooseMap", ""),
            (
                crate::ui::skirmish_shell::game_options::GAME_OPTIONS_LABEL,
                "Game Options",
            ),
            ("VERA:Setups", ""),
            ("VERA:SwitchLayout", ""),
            ("GUI:Back", "Back"),
        ]
        .map(|(key, fallback)| strings.label(key, fallback)),
        headings: [
            ("GUI:Players", "Players"),
            ("GUI:Side", "Side"),
            ("GUI:Color", "Color"),
            ("GUI:StartPosition", "Start"),
            ("GUI:Team", "Team"),
            ("GUI:GameSpeed", "Game Speed"),
            ("GUI:Credits", "Credits"),
            ("GUI:UnitCount", "Unit Count"),
        ]
        .map(|(key, fallback)| strings.label(key, fallback)),
        checkboxes: [
            SkirmishCheckboxId::ShortGame0x54e,
            SkirmishCheckboxId::McvRepacks0x693,
            SkirmishCheckboxId::CratesAppear0x696,
            SkirmishCheckboxId::SuperWeapons0x69a,
            SkirmishCheckboxId::BuildOffAlly0x69d,
        ]
        .map(|id| {
            let (key, fallback) = checkbox_label(id);
            strings.label(key, fallback)
        }),
    }
}

/// The random-map dialog `0x105`'s widgets
/// ([`crate::ui::skirmish_shell::random_map_page`]) with their words, an
/// open list over the dialog, then its heading and status line.
pub fn random_map_paint(
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: &crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas,
    layout: &RandomMapSetupLayout,
    sliding: bool,
) -> Option<HudPaint> {
    random_map_paint_with_atlas(
        ime,
        bit_font,
        shell_art,
        shell,
        dialogs,
        rules,
        strings,
        Some(atlas),
        layout,
        sliding,
    )
}

fn random_map_paint_with_atlas(
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: Option<&crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas>,
    layout: &RandomMapSetupLayout,
    sliding: bool,
) -> Option<HudPaint> {
    use crate::ui::skirmish_shell::random_map_page;
    use crate::ui::skirmish_shell::{RandomMapSetupControl as C, SetupCombo};
    // DrawFill (0x00643470) uses the DarkRed scheme for the dialog outline.
    let progress_outline = {
        use crate::rules::color_scheme::{hsv_to_rgb, scheme_entry_by_name, scheme_hsv_by_entry};
        rules.and_then(|rules| {
            let schemes = &rules.color_schemes;
            let index = scheme_entry_by_name(schemes, "DarkRed")?;
            Some(hsv_to_rgb(scheme_hsv_by_entry(schemes, index)?).map(|v| f32::from(v) / 255.0))
        })
    };
    let modal = shell.random_map_setup_modal_mut()?;
    // The heading and status line, revealed from the entry slide's end.
    let statics = dialog_statics_labels(
        &mut modal.statics,
        layout.title,
        layout.status_help,
        sliding,
    );
    let modal = &*modal;
    let controller = &mut *dialogs;
    let root = random_map_page::sync_page(controller, modal, layout)?;
    let csf = strings.table();
    random_map_page::show_texts(controller, modal, sliding, &|key, fallback| {
        crate::i18n::label(csf, key, fallback)
    });
    let modal = shell.random_map_setup_modal()?;
    let combo = |id: i32| {
        let control = match id {
            0x405 => C::MapType0x405,
            0x3EA => C::Time0x3ea,
            0x407 => C::Theater0x407,
            0x406 => C::Size0x406,
            0x408 => C::Resources0x408,
            _ => return None,
        };
        SetupCombo::from_control(control)
    };
    let rows_of = |id| {
        let items = modal.combo_items(combo(id)?).iter();
        Some(
            items
                .map(|item| (strings.label(item.key, item.fallback), u32::MAX))
                .collect(),
        )
    };
    // Surprise Me and Generate are owner-draw type 3 (MNBTTN), captions
    // centred on the whole button; VERA's choice rows and tabs are framed
    // plates; Ares' Urban Areas button shows as its box.
    let art_of = |id: i32| match id {
        0x621 | 0x620 => Some(ButtonArt::ModalCentred),
        5000 => Some(ButtonArt::CheckboxFace),
        0x7420..0x7427 => Some(match modal.extras_row((id - 0x7420) as usize) {
            Some(_) => ButtonArt::Plate,
            None => ButtonArt::Host,
        }),
        // VERA's tab strip: framed plates like the choice rows.
        0x7460..0x7466 => Some(ButtonArt::Plate),
        _ => None,
    };
    let frame_of = |id: i32| {
        if id != i32::from(RandomMapSetupLayout::PROGRESS_BAR) {
            return None;
        }
        let outline = progress_outline;
        Some(match atlas.and_then(|atlas| atlas.random_map_progress) {
            Some(shape) => FrameArt::RandomMapProgress {
                shape,
                outline,
                percent: modal.progress_percent,
            },
            None => FrameArt::Progress {
                rgb: outline.unwrap_or(SHELL_LABEL_TEXT_RGB),
                done: u64::from(modal.progress_percent),
                total: 100,
                depth: super::SHELL_DROPDOWN_DEPTH - 0.00014,
            },
        })
    };
    let style = GuiStyle {
        // The right column shows while no slide runs.
        buttons: if sliding {
            ButtonArt::Host
        } else {
            ButtonArt::Panel
        },
        art_of: Some(&art_of),
        rows_of: Some(&rows_of),
        combos: super::gui_paint::ComboArt::Framed,
        frame_of: Some(&frame_of),
        ..Default::default()
    };
    let (open, _) = random_map_page::view(dialogs, modal);
    let list = open.map(|combo| {
        crate::ui::skirmish_shell::random_map_setup_dropdown_rect(
            layout,
            combo.row(),
            modal.combo_items(combo).len(),
        )
    });
    let gui = dialogs.gui();
    let mut paint = HudPaint::default();
    paint_gui_into(
        &mut paint,
        ime,
        bit_font,
        shell_art,
        dialogs,
        rules,
        strings,
        atlas,
        gui,
        root,
        layout.scale,
        list.as_slice(),
        style,
    );
    paint.texts.extend(super::paint_map_dialog_statics(
        bit_font,
        &statics,
        layout.scale,
    ));
    Some(paint)
}

/// Choose Map `0x6B`'s widgets
/// ([`crate::ui::skirmish_shell::choose_map_page`]) with their words and
/// rows, the search box's text, then its heading and status line.
pub fn choose_map_paint(
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: &crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas,
    layout: &ChooseMapModalLayout,
    sliding: bool,
) -> Option<HudPaint> {
    use crate::ui::skirmish_shell::choose_map_page;
    let modal = shell.choose_map_modal_mut()?;
    // The heading and status line, revealed from the entry slide's end; a
    // hidden chooser shows neither.
    let mut statics = match modal.is_hidden() {
        true => Vec::new(),
        false => dialog_statics_labels(
            &mut modal.statics,
            layout.title,
            layout.status_help,
            sliding,
        ),
    };
    let modal = &*modal;
    let controller = &mut *dialogs;
    let root = choose_map_page::sync_page(controller, modal, layout)?;
    choose_map_page::keep_search_caret_in_view(controller, |text| bit_font.text_width(text));
    let csf = strings.table();
    let label = |key: &str, fallback: &str| crate::i18n::label(csf, key, fallback);
    choose_map_page::show_texts(controller, modal, maps.catalog().records(), sliding, &label);
    let shell = &*shell;
    let modal = shell.choose_map_modal()?;
    let rows_of =
        |id| (id == i32::from(choose_map_page::MAP_LIST)).then(|| choose_map_rows(modal, layout));
    let cells_of = |id| {
        (id == i32::from(choose_map_page::MODE_LIST))
            .then(|| browse_cells(maps, strings, bit_font, modal, layout))
    };
    let search_active = !sliding && modal.message_box.is_none() && dialogs.overlay_id().is_none();
    let search_node = dialogs.control(choose_map_page::DIALOG, choose_map_page::MAP_SEARCH);
    let search_focused = search_node.is_some() && dialogs.gui().focus() == search_node;
    let search_hovered = search_node.is_some()
        && dialogs.gui().hovered() == search_node
        && dialogs.gui().popup().is_none();
    let search_empty = map_search_display(ime, &modal.search).is_empty();
    let search_visual =
        choose_map_search_visual(search_active, search_focused, search_hovered, search_empty);
    // Show the placeholder while empty and unfocused; clicking the box hides
    // the hint, lights the inner border, and shows a blinking caret at once.
    let hint_of = |id: i32| {
        (id == i32::from(choose_map_page::MAP_SEARCH) && search_visual.show_hint).then(|| {
            (
                tr(if modal.campaigns_selected() {
                    "VERA:MissionSearchHint"
                } else {
                    "VERA:MapSearchHint"
                }),
                choose_map_page::MAP_SEARCH_INSET.x,
            )
        })
    };
    let focus_of = |node| search_active && search_focused && Some(node) == search_node;
    let caret_of = |node| focus_of(node) && dialogs.caret_visible(node);
    let empty_of = |id: i32| {
        (id == i32::from(choose_map_page::MAP_LIST))
            .then(|| choose_map_empty_text(maps, modal))
            .flatten()
    };
    // Native owner-draw lists keep the composed backing; only the
    // asset-missing fallback fills the search line.
    let backed = super::modals::choose_map_background_entry(atlas, layout).is_some();
    #[cfg(not(any(target_os = "android", target_os = "horizon")))]
    let ime_target = Some(crate::app::types::ImeTarget::ChooseMapSearch);
    #[cfg(any(target_os = "android", target_os = "horizon"))]
    let ime_target = Some(crate::app::types::ImeTarget::Gui);
    let style = GuiStyle {
        // The right column shows while no slide runs.
        buttons: if sliding {
            ButtonArt::Host
        } else {
            ButtonArt::Panel
        },
        rows_of: Some(&rows_of),
        cells_of: Some(&cells_of),
        focus_of: Some(&focus_of),
        caret_of: Some(&caret_of),
        hint_of: Some(&hint_of),
        hint_rgb: Some(search_visual.hint_rgb),
        ime_target,
        edit_fill: (!backed).then_some(super::SHELL_MODAL_PANEL_RGB),
        empty_of: Some(&empty_of),
        ..Default::default()
    };
    let gui = dialogs.gui();
    let mut paint = paint_gui_with(
        ime,
        bit_font,
        shell_art,
        dialogs,
        rules,
        strings,
        atlas,
        gui,
        root,
        layout.scale,
        &[],
        style,
    );
    paint.draw(Material::Controls, |out, _| {
        browse_marks(out, atlas, modal, layout);
    });
    if modal.shows_map_pictures() && !modal.is_hidden() {
        super::map_list::paint(&mut paint, bit_font, strings, atlas, modal, layout, maps);
        let hover = gui.hovered().and_then(|node| gui.id_of(node));
        let status = crate::ui::shell::layout::status_text_rect(layout.status_help);
        if !sliding
            && (hover == Some(choose_map_page::MAP_LIST.into())
                || !statics.iter().any(|label| label.rect == status))
            && let Some(label) = super::map_list::selection_label(modal, maps, status)
        {
            statics.retain(|label| label.rect != status);
            statics.push(label);
        }
    }
    if let Some(ring_rgb) = search_visual.ring_rgb
        && layout.map_search.w > 2
        && layout.map_search.h > 2
    {
        let ring = RectPx::new(
            layout.map_search.x + 1,
            layout.map_search.y + 1,
            layout.map_search.w - 2,
            layout.map_search.h - 2,
        );
        paint.draw(Material::Controls, |out, _| {
            super::chrome::push_rect_outline(
                out,
                atlas,
                ring,
                ring_rgb,
                super::SHELL_EDIT_FRAME_DEPTH - 0.00002,
            );
        });
    }
    paint.texts.extend(super::paint_map_dialog_statics(
        bit_font,
        &statics,
        layout.scale,
    ));
    Some(paint)
}

/// The left column keeps the selected game's name beside its folded group.
/// Clip each cell separately so neither text nor a long mod name covers the arrow.
fn browse_cells(
    maps: &Maps,
    strings: &Strings,
    font: &BitFont,
    modal: &crate::ui::skirmish_shell::ChooseMapModalState,
    layout: &ChooseMapModalLayout,
) -> Vec<CellRow> {
    use crate::ui::skirmish_shell::{
        FAVORITES_ROW, ONLINE_MAPS_ROW, RANDOM_MAPS_ROW, map_browser::*,
    };

    let geometry = modal.mode_geometry(layout);
    let visible = modal.mode_top_index..modal.mode_top_index + geometry.visible_rows;
    let selected = modal.selected_mode_row();
    let label = |row: crate::ui::skirmish_shell::SkirmishModeSelection| match row.id {
        CHOICE => tr("VERA:CommandersChoice"),
        ALL => tr("VERA:BrowseAllMaps"),
        FAVORITES_ROW => tr("VERA:Favorites"),
        RANDOM_MAPS_ROW => tr("VERA:RandomMaps"),
        CAMPAIGNS => tr("VERA:ChooseCampaigns"),
        GAME_TYPES => tr("VERA:BrowseGameTypes"),
        ONLINE_MAPS_ROW => tr("VERA:OnlineMaps"),
        _ => {
            if let Some(key) = row.online_category_label() {
                tr(key)
            } else {
                row.resolve(maps.modes()).map_or_else(String::new, |mode| {
                    strings.label(&mode.ui_name_key, &mode.ui_name_key)
                })
            }
        }
    };
    let align = ShellAlign::V_CENTER | ShellAlign::SINGLE_LINE;
    let w = layout.scale.base_rect(geometry.content).w;
    modal
        .mode_rows()
        .iter()
        .enumerate()
        .map(|(index, &row)| {
            let mut cells = CellRow::default();
            if !visible.contains(&index) {
                return cells;
            }
            let text = label(row);
            let group = modal.group_open(row.id);
            let indent =
                if row.online_category_label().is_some() || modal.game_types().contains(&row) {
                    21
                } else {
                    8
                };
            let right = w - if group.is_some() { 24 } else { 6 };
            if group == Some(false) && selected == Some(index) && row != modal.selected_mode {
                let value = label(modal.selected_mode);
                let available = right - indent;
                let label_w = font.text_width(&text) as i32;
                let value_w = font.text_width(&value) as i32;
                if label_w + value_w + 7 <= available {
                    cells.text(indent, label_w + 2, &text, align, SHELL_LABEL_TEXT_RGB);
                    cells.text(
                        indent + label_w + 6,
                        available - label_w - 6,
                        &value,
                        align | ShellAlign::H_RIGHT,
                        [1.0; 3],
                    );
                } else {
                    cells.text(indent, available, &value, align, [1.0; 3]);
                }
            } else {
                cells.text(indent, right - indent, &text, align, SHELL_LABEL_TEXT_RGB);
            }
            cells
        })
        .collect()
}

/// Draw the arrows in the list's content area, including on bitmap fonts
/// without triangle glyphs. They share each row's whole click target.
fn browse_marks(
    out: &mut Vec<SpriteInstance>,
    atlas: &crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas,
    modal: &crate::ui::skirmish_shell::ChooseMapModalState,
    layout: &ChooseMapModalLayout,
) {
    let geometry = modal.mode_geometry(layout);
    let scale = layout.scale.factor();
    let px = |n: i32| (n as f32 * scale).round() as i32;
    let mut fill = |rect, color| {
        super::chrome::push_solid_rect(
            out,
            atlas,
            rect,
            color,
            super::SHELL_CONTROL_DEPTH - 0.00002,
        )
    };
    for (i, mode) in modal
        .mode_rows()
        .iter()
        .skip(modal.mode_top_index)
        .take(geometry.visible_rows)
        .enumerate()
    {
        let Some(open) = modal.group_open(mode.id) else {
            continue;
        };
        let row = geometry.row(i);
        if mode.id == crate::ui::skirmish_shell::map_browser::GAME_TYPES && i > 0 {
            fill(
                RectPx::new(row.x + px(8), row.y, row.w - px(16), 1),
                [0.50, 0.32, 0.18],
            );
        }
        let x = row.x + row.w - px(14);
        let y = row.y + row.h / 2;
        for k in 0..5 {
            let offset = px(k - 2);
            let width = px(k - 1) - offset;
            let d = px(4 - k);
            let rect = if open {
                RectPx::new(x - d, y + offset, 2 * d + 1, width)
            } else {
                RectPx::new(x + offset, y - d, width, 2 * d + 1)
            };
            fill(rect, SHELL_LABEL_TEXT_RGB);
        }
    }
}

/// The GUI still owns the frame, selection and scrollbar for picture rows.
fn choose_map_rows(
    modal: &crate::ui::skirmish_shell::ChooseMapModalState,
    layout: &ChooseMapModalLayout,
) -> HostRows {
    if modal.shows_map_pictures() {
        return Vec::new();
    }
    let count = modal.map_row_count();
    let top = modal.map_top_index;
    let shown = modal.map_geometry(layout).visible_rows;
    let name = |row: usize| -> Option<String> {
        // The Random Maps folder lists its saved seeds by description.
        if let Some(seed) = modal.saved_seed_at(row) {
            let name = seed.description.display_text();
            return Some(if seed.players > 0 {
                format!("[{}] {name}", seed.players)
            } else {
                name
            });
        }
        modal.row_labels.as_ref()?.get(row).cloned()
    };
    (0..count)
        .map(|row| {
            let shown = (top..top + shown).contains(&row);
            if shown
                && let Some(mission) = modal.mission_row(row)
            {
                let color = if mission.pick.is_none() {
                    0x00ff_ffff
                } else {
                    u32::MAX
                };
                return (mission.label.clone(), color);
            }
            (
                shown.then(|| name(row)).flatten().unwrap_or_default(),
                u32::MAX,
            )
        })
        .collect()
}

/// VERA: why an empty Online Maps or Favorites list is empty, which it
/// shows down the list.
fn choose_map_empty_text(
    maps: &Maps,
    modal: &crate::ui::skirmish_shell::ChooseMapModalState,
) -> Option<String> {
    if modal.map_row_count() > 0 {
        None
    } else if modal.campaigns_selected() {
        Some(tr("VERA:NoMissionsFound"))
    } else if modal.filters.active() || !modal.search.is_empty() {
        Some(tr("VERA:OnlineMapsEmpty"))
    } else if modal.selected_mode.id == crate::ui::skirmish_shell::map_browser::CHOICE {
        Some(
            if modal.preloads_online_maps() {
                maps.library().empty_online_maps_text()
            } else {
                tr("VERA:OnlineMapsEmpty")
            },
        )
    } else if modal.random_maps_selected() && modal.search.is_empty() {
        Some(tr("VERA:NoRandomMaps"))
    } else if modal.online_maps_selected() {
        Some(maps.library().empty_online_maps_text())
    } else if modal.favorites_selected() && modal.search.is_empty() {
        Some(tr(if modal.favorites.is_empty() {
            "VERA:NoFavorites"
        } else {
            "VERA:NoFavoritesHere"
        }))
    } else {
        None
    }
}

/// Visual state of Choose Map's search box: placeholder visibility, hint
/// colour, and inner bevel highlight colour for idle, hovered, and focused
/// states.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ChooseMapSearchVisual {
    show_hint: bool,
    hint_rgb: [f32; 3],
    ring_rgb: Option<[f32; 3]>,
}

const CHOOSE_MAP_SEARCH_HINT_RGB: [f32; 3] = [0.76, 0.68, 0.24];
const CHOOSE_MAP_SEARCH_HOVER_HINT_RGB: [f32; 3] = [0.92, 0.84, 0.34];
const CHOOSE_MAP_SEARCH_HOVER_RING_RGB: [f32; 3] = [0.76, 0.68, 0.24];
const CHOOSE_MAP_SEARCH_FOCUS_RING_RGB: [f32; 3] = [0.95, 0.86, 0.28];

fn choose_map_search_visual(
    search_active: bool,
    focused: bool,
    hovered: bool,
    empty: bool,
) -> ChooseMapSearchVisual {
    let focused = search_active && focused;
    let hovered = search_active && hovered;
    ChooseMapSearchVisual {
        show_hint: empty && !focused,
        hint_rgb: if hovered {
            CHOOSE_MAP_SEARCH_HOVER_HINT_RGB
        } else {
            CHOOSE_MAP_SEARCH_HINT_RGB
        },
        ring_rgb: if focused {
            Some(CHOOSE_MAP_SEARCH_FOCUS_RING_RGB)
        } else if hovered {
            Some(CHOOSE_MAP_SEARCH_HOVER_RING_RGB)
        } else {
            None
        },
    }
}

/// The committed query plus the currently composed IME text, for display
/// only; filtering still uses the committed query.
pub fn map_search_display(ime: &ImeState, search: &str) -> String {
    #[cfg(not(any(target_os = "android", target_os = "horizon")))]
    let composition = ime.composition(crate::app::types::ImeTarget::ChooseMapSearch);
    // Android/Horizon: the search line is the focused GUI edit (`ImeTarget::Gui`).
    #[cfg(any(target_os = "android", target_os = "horizon"))]
    let composition = ime.open_composition();
    let composition = composition
        .map(|(text, _)| String::from_utf16_lossy(text))
        .unwrap_or_default();
    format!("{search}{composition}")
}

/// Where the search caret goes: after the text, inside the box. `None`
/// while the box is empty and shows its hint.
pub fn map_search_caret_rect(
    font: &BitFont,
    search: &str,
    map_search: RectPx,
    scale: ShellScale,
) -> Option<RectPx> {
    if search.is_empty() {
        return None;
    }
    let inset = crate::ui::skirmish_shell::choose_map_page::MAP_SEARCH_INSET;
    Some(super::gui_paint::search_line_tail(font, search, map_search, inset, scale).1)
}

pub fn push_start_marker_labels(
    out: &mut Vec<SpriteInstance>,
    bit_font: &BitFont,
    projected_positions: &[(i32, i32)],
    scale: ShellScale,
    depth: f32,
) {
    for (idx, &(x, y)) in projected_positions.iter().enumerate() {
        let label = (idx + 1).to_string();
        let (label_x, label_y) = start_marker_label_origin(x, y, scale);
        out.extend(bit_font.build_text(
            &label,
            label_x as f32,
            label_y as f32,
            scale.factor(),
            depth,
            SHELL_LABEL_TEXT_RGB,
            [0.0, 0.0],
        ));
    }
}

/// The authored offset of the marker number from its anchor.
const START_MARKER_LABEL_OFFSET_X: i32 = -2;
const START_MARKER_LABEL_OFFSET_Y: i32 = -6;

/// The number sits on the marker's authored offset and draws at the preview's
/// glyph scale, so it stays with the marker it labels.
pub fn start_marker_label_origin(
    anchor_x: i32,
    anchor_y: i32,
    scale: ShellScale,
) -> (i32, i32) {
    (
        anchor_x + (START_MARKER_LABEL_OFFSET_X as f32 * scale.factor()).round() as i32,
        anchor_y + (START_MARKER_LABEL_OFFSET_Y as f32 * scale.factor()).round() as i32,
    )
}

/// Chrome is drawn before text in this renderer: cut a message box's
/// rectangle out of the text already queued so it cannot paint through the
/// box's panel. Both `dialog` and every queued `ShellTextDraw::scissor` must
/// share the same `raster` pixel space (`ScissorRect::of`).
pub fn exclude_text_under(out: &mut Vec<ShellTextDraw>, dialog: RectPx, raster: TextRaster) {
    if dialog.w <= 0 || dialog.h <= 0 {
        return;
    }
    let left = raster.origin[0] + dialog.x as f32 * raster.scale;
    let top = raster.origin[1] + dialog.y as f32 * raster.scale;
    let dx0 = left.round() as i64;
    let dy0 = top.round() as i64;
    let dx1 = (left + dialog.w as f32 * raster.scale).round() as i64;
    let dy1 = (top + dialog.h as f32 * raster.scale).round() as i64;
    if dx1 <= dx0 || dy1 <= dy0 {
        return;
    }
    let underlying = std::mem::take(out);
    for draw in underlying {
        let clip = draw.scissor;
        if clip.w == 0 || clip.h == 0 {
            continue;
        }
        let x0 = i64::from(clip.x);
        let y0 = i64::from(clip.y);
        let x1 = x0 + i64::from(clip.w);
        let y1 = y0 + i64::from(clip.h);
        let cut_x0 = dx0.clamp(x0, x1);
        let cut_x1 = dx1.clamp(x0, x1);
        let cut_y0 = dy0.clamp(y0, y1);
        let cut_y1 = dy1.clamp(y0, y1);
        if cut_x0 == cut_x1 || cut_y0 == cut_y1 {
            out.push(draw);
            continue;
        }
        for (left, top, right, bottom) in [
            (x0, y0, x1, cut_y0),
            (x0, cut_y1, x1, y1),
            (x0, cut_y0, cut_x0, cut_y1),
            (cut_x1, cut_y0, x1, cut_y1),
        ] {
            if right > left && bottom > top {
                out.push(ShellTextDraw {
                    instances: draw.instances.clone(),
                    scissor: ScissorRect {
                        x: left as u32,
                        y: top as u32,
                        w: (right - left) as u32,
                        h: (bottom - top) as u32,
                    },
                });
            }
        }
    }
}

/// The body and first button of Use Map's box. The download and random-map
/// failure texts are VERA's own; the retail string table has none.
pub fn choose_map_prompt_labels(
    maps: &Maps,
    strings: &Strings,
    prompt: &crate::ui::skirmish_shell::ChooseMapPrompt,
    modal: &crate::ui::skirmish_shell::ChooseMapModalState,
) -> (String, String) {
    use crate::ui::skirmish_shell::ChooseMapPromptKind;
    let record = prompt
        .selection
        .record_index
        .and_then(|index| maps.catalog().records().get(index));
    let online = record.and_then(|record| {
        let map = maps.library().online_map(record)?;
        Some((map.name.as_str(), record.player_capacity, map.byte_length))
    });
    // The map's name fills in last, so a `{...}` in it stays as written.
    let body = match (prompt.kind, online) {
        // A downloaded map's row is the saved file's, no longer the library's.
        (ChooseMapPromptKind::Downloaded, _) => match record {
            Some(record) => tr_fill("VERA:MapDownloaded", &[("name", &record.display_name)]),
            None => tr("VERA:MapDownloadedUnnamed"),
        },
        (ChooseMapPromptKind::Download, Some((name, players, bytes))) => tr_count(
            "VERA:DownloadMap",
            players,
            &[("size", &bytes.div_ceil(1024)), ("name", &name)],
        ),
        (ChooseMapPromptKind::Downloading, Some((name, ..))) => {
            match maps.library().download_progress() {
                Some((received, length)) => tr_fill(
                    "VERA:DownloadingMapPercent",
                    &[
                        ("percent", &(received.min(length) * 100 / length.max(1))),
                        ("name", &name),
                    ],
                ),
                None => tr_fill("VERA:DownloadingMap", &[("name", &name)]),
            }
        }
        (ChooseMapPromptKind::DownloadFailed, Some((name, ..))) => {
            tr_fill("VERA:MapDownloadFailed", &[("name", &name)])
        }
        (ChooseMapPromptKind::SaveFailed, Some((name, ..))) => {
            tr_fill("VERA:MapSaveFailed", &[("name", &name)])
        }
        (ChooseMapPromptKind::RandomMapFailed, _) => tr("VERA:RandomMapSaveFailed"),
        (ChooseMapPromptKind::EjectPlayers, _) => modal
            .seat_change_notice()
            .unwrap_or_else(|| strings.label("GUI:EjectPlayers", "This map will remove players.")),
        _ => strings.label("GUI:EjectAIPlayers", "GUI:EjectAIPlayers"),
    };
    let ok = match prompt.kind {
        ChooseMapPromptKind::EjectAi
        | ChooseMapPromptKind::EjectPlayers
        | ChooseMapPromptKind::Downloaded
        | ChooseMapPromptKind::RandomMapFailed => strings.label("GUI:Ok", "OK"),
        _ => tr("VERA:Download"),
    };
    (body, ok)
}

#[cfg(all(test, tests_app_frontend_render))]
mod tests {
    use super::*;
    use crate::ui::skirmish_shell::random_map_setup_dropdown_rect;

    /// `0x105` hides a text an open list touches; that is exact only while
    /// every list ends in the gap between rows.
    #[test]
    fn every_random_map_list_covers_the_texts_under_it_whole() {
        for (width, height) in [(640, 480), (800, 600), (1024, 768)] {
            let layout = crate::ui::skirmish_shell::compute_random_map_setup_layout(width, height);
            // The Players window has the runtime growth (226 wide) the
            // combos do not have yet (225), so its value text runs one
            // column past the lists.
            let mut players_value = vera20k_gui::shell::trackbar::value_text_rect(
                layout.control_rects[5],
                crate::ui::shell::geom::RETAIL_SCALE,
            );
            players_value.w -= 1;
            let texts: Vec<RectPx> = (0..5)
                .map(|row| {
                    combo_text_rect(
                        layout.control_rects[row],
                        crate::ui::shell::geom::RETAIL_SCALE,
                    )
                })
                .chain([players_value])
                .collect();
            for combo in crate::ui::skirmish_shell::SETUP_COMBO_ROWS {
                let list = random_map_setup_dropdown_rect(
                    &layout,
                    combo.row(),
                    crate::ui::skirmish_shell::setup_combo_items(combo, false).len(),
                );
                for text in &texts {
                    let inside = text.x >= list.x
                        && text.y >= list.y
                        && text.x + text.w <= list.x + list.w
                        && text.y + text.h <= list.y + list.h;
                    assert!(
                        !text_covered_by_overlay(*text, &[list]) || inside,
                        "{width}x{height}: {combo:?}'s list {list:?} cuts {text:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn open_random_map_list_hides_ares_urban_areas_caption_without_popup_repaint() {
        use crate::ui::skirmish_shell::random_map_page;
        use crate::ui::skirmish_shell::{RandomMapSetupModalState, SETUP_COMBO_ROWS};

        let font = crate::render::bit_font::tests::make_vector_test_font();
        let layout = crate::ui::skirmish_shell::compute_random_map_setup_layout(800, 600);
        let mut modal = RandomMapSetupModalState::open(
            crate::map::rmg::RmgOptions {
                seed: 0x1234,
                ..Default::default()
            },
            None,
            false,
        );
        modal.ares = true;
        let urban_rect =
            crate::ui::skirmish_shell::checkbox_text_rect(layout.rect(5000), layout.scale);
        let combo = SETUP_COMBO_ROWS
            .into_iter()
            .find(|&combo| {
                let list = random_map_setup_dropdown_rect(
                    &layout,
                    combo.row(),
                    modal.combo_items(combo).len(),
                );
                text_covered_by_overlay(urban_rect, &[list])
            })
            .expect("at least one Ares random-map list covers the Urban Areas caption");
        let hits_urban = |draw: &ShellTextDraw| {
            let x = urban_rect.x as f32;
            let y = urban_rect.y as f32;
            let r = (urban_rect.x + urban_rect.w) as f32;
            let b = (urban_rect.y + urban_rect.h) as f32;
            draw.instances.iter().any(|glyph| {
                glyph.position[0] >= x
                    && glyph.position[0] < r
                    && glyph.position[1] >= y
                    && glyph.position[1] < b
            })
        };

        let mut shell = SkirmishShellState::default();
        shell.set_random_map_setup_modal(Some(modal));
        let mut dialogs = DialogController::default();
        let ime = ImeState::default();
        let shell_art = ShellArt::default();
        let strings = Strings::new(None);

        // With no list open, the Ares Urban Areas caption is painted normally.
        let closed = random_map_paint_with_atlas(
            &ime,
            &font,
            &shell_art,
            &mut shell,
            &mut dialogs,
            None,
            &strings,
            None,
            &layout,
            false,
        )
        .expect("random map dialog paints");
        assert!(
            closed.texts.iter().any(hits_urban),
            "expected Urban Areas caption to paint when no list is open"
        );

        // Open the overlapping combo list through the page's pointer handler.
        let face = layout.control_rects[combo.row()];
        let modal = shell.random_map_setup_modal_mut().unwrap();
        let _ = random_map_page::pointer(
            &mut dialogs,
            modal,
            &layout,
            crate::ui::skirmish_shell::page::Pointer::Down,
            face.x + face.w - 4,
            face.y + 4,
        );
        let _ = random_map_page::pointer(
            &mut dialogs,
            modal,
            &layout,
            crate::ui::skirmish_shell::page::Pointer::Up,
            face.x + face.w - 4,
            face.y + 4,
        );
        assert_eq!(random_map_page::view(&dialogs, modal).0, Some(combo));

        let open = random_map_paint_with_atlas(
            &ime,
            &font,
            &shell_art,
            &mut shell,
            &mut dialogs,
            None,
            &strings,
            None,
            &layout,
            false,
        )
        .expect("random map dialog paints with open list");
        assert!(
            !open.texts.iter().any(hits_urban),
            "Urban Areas caption must be hidden under an open list"
        );
        assert!(
            !open.popup_texts.iter().any(hits_urban),
            "Urban Areas caption must not be repainted into popup_texts over an open list"
        );
    }

    #[test]
    fn text_under_validation_dialog_is_suppressed_like_dropdown_text() {
        let dialog = RectPx::new(220, 239, 360, 122);
        let covered_combo_text = RectPx::new(260, 260, 100, 24);
        let clear_combo_text = RectPx::new(25, 71, 129, 24);

        assert!(text_covered_by_overlay(covered_combo_text, &[dialog]));
        assert!(!text_covered_by_overlay(clear_combo_text, &[dialog]));
    }

    #[test]
    fn adjacent_rects_do_not_count_as_dropdown_coverage() {
        let dropdown = RectPx::new(10, 20, 100, 50);
        let above = RectPx::new(10, 0, 100, 20);
        let below = RectPx::new(10, 70, 100, 20);

        assert!(!text_covered_by_overlay(above, &[dropdown]));
        assert!(!text_covered_by_overlay(below, &[dropdown]));
    }

    #[test]
    fn team_label_uses_native_sentinel_values() {
        assert_eq!(team_label_spec(-2), ("GUI:NoneAsSymbols", "None"));
        assert_eq!(team_label_spec(0), ("LETTER_A", "A"));
        assert_eq!(team_label_spec(1), ("LETTER_B", "B"));
        assert_eq!(team_label_spec(2), ("LETTER_C", "C"));
        assert_eq!(team_label_spec(3), ("LETTER_D", "D"));
    }

    #[test]
    fn room_teams_past_d_take_the_lobby_letters() {
        assert_eq!(room_team_label(-2), None);
        assert_eq!(room_team_label(3), None);
        assert_eq!(room_team_label(4).as_deref(), Some("E"));
        assert_eq!(room_team_label(14).as_deref(), Some("O"));
    }

    fn map_entry_with_starts(start_count: usize) -> crate::map::scenario_menu::MapMenuEntry {
        crate::map::scenario_menu::MapMenuEntry {
            file_name: "map.mmx".to_string(),
            display_name: "map.mmx".to_string(),
            author: None,
            preview: Default::default(),
            multiplayer_start_waypoints: (0..start_count)
                .map(|index| crate::map::waypoints::Waypoint {
                    index: index as u32,
                    rx: index as u16,
                    ry: index as u16,
                })
                .collect(),
            player_capacity: start_count as i32,
            preview_source_bounds: None,
        }
    }

    #[test]
    fn team_labels_cover_every_item_the_team_combo_offers() {
        let shell = crate::ui::skirmish_shell::SkirmishShellState::default();
        let maps = [map_entry_with_starts(13)];
        let offered =
            crate::ui::skirmish_shell::combo_items(&shell, &maps, SkirmishComboId::Team(0));
        assert!(
            offered.contains(&SkirmishComboItem::Team(14)),
            "a map past gamemd's eight starts runs teams to O"
        );
        let labels = label_items(&shell, &maps);
        let teams: Vec<_> = labels
            .into_iter()
            .filter(|item| matches!(item, SkirmishComboItem::Team(_)))
            .collect();
        assert_eq!(
            teams, offered,
            "the Team column's labels must name every item its list offers"
        );
    }

    #[test]
    fn combo_face_text_color_uses_disabled_source_for_inactive_siblings() {
        let shell = crate::ui::skirmish_shell::SkirmishShellState::default();

        assert_eq!(combo_face_text_color(false), SHELL_LABEL_TEXT_RGB);
        assert_eq!(
            combo_face_text_color(true),
            SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F
        );
        // A sibling face greys with its row's combo (`gui_paint` paints a
        // disabled combo's caption in the disabled source).
        let sibling = |row| {
            let side = crate::ui::skirmish_shell::SkirmishComboId::Side(row);
            combo_face_text_color(!crate::ui::skirmish_shell::combo_enabled(&shell, &[], side))
        };
        assert_eq!(sibling(1), SHELL_LABEL_TEXT_RGB);
        assert_eq!(sibling(2), SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F);
    }

    #[test]
    fn owner_draw_label_truncates_non_bmp_by_utf16_code_unit() {
        let font = crate::render::bit_font::tests::make_test_font(&[(b'a' as u16, 6)], 4);

        let label = fit_owner_draw_label(&font, "a😀", 13, str::to_owned);

        assert_eq!(label, "a\u{fffd}");
        assert_ne!(label, "a");
        assert!(font.text_width(&label) <= 13);
    }

    fn text_draw_for(rect: RectPx, raster: TextRaster) -> ShellTextDraw {
        ShellTextDraw {
            instances: vec![SpriteInstance::default()],
            scissor: ScissorRect::of(TextRect::of(rect), raster),
        }
    }

    #[test]
    fn exclude_text_under_projects_dialog_through_scaled_and_offset_raster() {
        let raster = TextRaster {
            scale: 2.0,
            origin: [40.0, 20.0],
            camera: [0.0, 0.0],
        };
        let dialog = RectPx::new(100, 100, 200, 100);
        // Entirely covered by dialog in logical coordinates (and thus in window pixels).
        let covered = RectPx::new(120, 120, 100, 20);
        // Spans horizontally across the dialog's left and right edges.
        let spanning = RectPx::new(60, 140, 280, 20);
        // Completely outside the dialog.
        let disjoint = RectPx::new(20, 20, 50, 20);

        let mut draws = vec![
            text_draw_for(covered, raster),
            text_draw_for(spanning, raster),
            text_draw_for(disjoint, raster),
        ];
        exclude_text_under(&mut draws, dialog, raster);

        let scissors: Vec<(u32, u32, u32, u32)> = draws
            .iter()
            .map(|d| (d.scissor.x, d.scissor.y, d.scissor.w, d.scissor.h))
            .collect();
        // Dialog in window pixels: x = 40 + 100*2 = 240..640, y = 20 + 100*2 = 220..420.
        // Spanning row in window pixels: x = 160..720, y = 300..340 -> left 160..240, right 640..720.
        // Disjoint row in window pixels: x = 80..180, y = 60..100 -> untouched.
        assert_eq!(
            scissors,
            vec![(160, 300, 80, 40), (640, 300, 80, 40), (80, 60, 100, 40),]
        );
    }

    #[test]
    fn exclude_text_under_handles_fractional_scale_negative_origin_and_enclosing_rect() {
        // Non-integer projection: left = 10.3 + 1 * 1.5 = 11.8 -> 12,
        // right = 11.8 + 3 * 1.5 = 16.3 -> 16 (matches ScissorRect::of).
        let fractional = TextRaster {
            scale: 1.5,
            origin: [10.3, 5.4],
            camera: [0.0, 0.0],
        };
        let dialog = RectPx::new(1, 1, 3, 3);
        let mut draws = vec![text_draw_for(dialog, fractional)];
        exclude_text_under(&mut draws, dialog, fractional);
        assert!(draws.is_empty());

        // Negative raster origin (as SidebarFrame::layout_origin can produce):
        // dialog x = 10, w = 50 at origin -20.0, scale 1.0 -> [-10, 40),
        // cutting only [0, 40) from [0, 100) and leaving [40, 100) intact.
        let neg_origin = TextRaster {
            scale: 1.0,
            origin: [-20.0, 0.0],
            camera: [0.0, 0.0],
        };
        let mut overhanging = vec![text_draw_for(
            RectPx::new(0, 0, 100, 20),
            TextRaster::NATIVE,
        )];
        exclude_text_under(&mut overhanging, RectPx::new(10, 0, 50, 20), neg_origin);
        let scissors: Vec<(u32, u32, u32, u32)> = overhanging
            .iter()
            .map(|d| (d.scissor.x, d.scissor.y, d.scissor.w, d.scissor.h))
            .collect();
        assert_eq!(scissors, vec![(40, 0, 60, 20)]);

        // A large text rect enclosing a smaller dialog splits into 4 strips
        // (top, bottom, left, right), and an empty dialog is a no-op.
        let mut enclosing = vec![text_draw_for(
            RectPx::new(0, 0, 100, 100),
            TextRaster::NATIVE,
        )];
        exclude_text_under(
            &mut enclosing,
            RectPx::new(20, 30, 0, 10),
            TextRaster::NATIVE,
        );
        assert_eq!(enclosing.len(), 1);
        exclude_text_under(
            &mut enclosing,
            RectPx::new(20, 30, 40, 20),
            TextRaster::NATIVE,
        );
        let quads: Vec<(u32, u32, u32, u32)> = enclosing
            .iter()
            .map(|d| (d.scissor.x, d.scissor.y, d.scissor.w, d.scissor.h))
            .collect();
        assert_eq!(
            quads,
            vec![
                (0, 0, 100, 30),
                (0, 50, 100, 50),
                (0, 30, 20, 20),
                (60, 30, 40, 20),
            ]
        );
    }

    #[test]
    fn choose_map_search_visual_responds_to_hover_focus_and_inactive_overlays() {
        let idle = choose_map_search_visual(true, false, false, true);
        assert!(idle.show_hint);
        assert_eq!(idle.hint_rgb, CHOOSE_MAP_SEARCH_HINT_RGB);
        assert_eq!(idle.ring_rgb, None);

        let hovered = choose_map_search_visual(true, false, true, true);
        assert!(hovered.show_hint);
        assert_eq!(hovered.hint_rgb, CHOOSE_MAP_SEARCH_HOVER_HINT_RGB);
        assert_eq!(hovered.ring_rgb, Some(CHOOSE_MAP_SEARCH_HOVER_RING_RGB));

        let focused_empty = choose_map_search_visual(true, true, true, true);
        assert!(!focused_empty.show_hint);
        assert_eq!(focused_empty.ring_rgb, Some(CHOOSE_MAP_SEARCH_FOCUS_RING_RGB));

        let blurred_with_text = choose_map_search_visual(true, false, false, false);
        assert!(!blurred_with_text.show_hint);
        assert_eq!(blurred_with_text.ring_rgb, None);

        // Sliding or an open prompt box suppresses focus and hover chrome.
        let under_prompt = choose_map_search_visual(false, true, true, true);
        assert!(under_prompt.show_hint);
        assert_eq!(under_prompt.ring_rgb, None);
    }
}
