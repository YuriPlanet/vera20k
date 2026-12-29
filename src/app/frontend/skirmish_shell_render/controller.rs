//! Switch input diagnostics, painted with the shell's own control art: the
//! keyboard page's background and right panel, its MNBTTN buttons, its native
//! list box and its group and sunken frames. Its layout also owns the pointer
//! hit targets.
use super::chrome::{
    push_ownerdraw_two_pixel_bevel_frame, push_rect_outline, push_right_panel_button_shp,
    push_solid_rect,
};
use super::controls::list_view_controls;
use super::gui_paint::{
    FrameArt, SideButtons, TextLook, button_text_rect, push_frame, push_side_button,
};
use super::in_game_shell::{
    self, InGameShellFrame, InGameShellGeometry, ShellFrameArt, ShellFrameCursor,
};
use super::{
    OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68, OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7,
    OWNERDRAW_SELECTED_RGB_FROM_DAT_00AC4604_PACKED_000000FF, SHELL_CONTROL_DEPTH,
    SHELL_CONTROL_TEXT_DEPTH, SHELL_LABEL_TEXT_RGB, SHELL_MODAL_PANEL_RGB,
};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_cursor::ShellCursorContext;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::input::controller::{
    ControllerPage, Layout, MAPPING_VISIBLE, Tab, action_label, keyboard_link,
};
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::i18n::tr;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::{BitFont, TextWeight};
use crate::render::shell_paint::{self, ModalButton, ModalDepths};
use crate::render::shell_text::{ShellTextDraw, TextRect, draw_in_rect_scaled};
use crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas;
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::geom::{RectPx, ShellAlign};
use crate::ui::shell::keyboard::KeyboardState;
use crate::ui::shell::pause_menu::PauseMenuButtonState;
use vera20k_gui::shell::list::{ListMetrics, ShellListGeometry};
use winit::platform::horizon::{ACTIONS, BUTTONS};

struct Paint<'a> {
    layout: Layout,
    atlas: &'a SkirmishShellChromeAtlas,
    font: &'a BitFont,
    controls: Vec<SpriteInstance>,
    texts: Vec<ShellTextDraw>,
}

impl Paint<'_> {
    fn rect(&mut self, rect: RectPx, rgb: [f32; 3], depth: f32) {
        push_solid_rect(&mut self.controls, self.atlas, rect, rgb, depth);
    }

    fn text(&mut self, rect: RectPx, text: &str, color: [f32; 3], align: ShellAlign) {
        self.texts.push(draw_in_rect_scaled(
            self.font,
            text,
            TextRect::of(rect),
            color,
            align | ShellAlign::SINGLE_LINE | ShellAlign::V_CENTER,
            [0.0; 2],
            SHELL_CONTROL_TEXT_DEPTH,
            self.layout.scale.factor(),
        ));
    }

    /// An owner-draw type-3 button (MNBTTN) with the in-game dialogs' type-2
    /// caption, as the keyboard page's Assign and Reset All.
    fn button(&mut self, rect: RectPx, label: &str, pressed: bool) {
        let button = ModalButton {
            rect,
            pressed,
            enabled: true,
        };
        self.controls.extend(shell_paint::paint_modal_sprites(
            None,
            super::type3_button_frames(self.atlas),
            rect,
            &[button],
            self.layout.scale,
            ModalDepths {
                background: SHELL_CONTROL_DEPTH,
                button: SHELL_CONTROL_DEPTH,
                text: SHELL_CONTROL_TEXT_DEPTH,
            },
        ));
        self.text(
            button_text_rect(rect, pressed),
            label,
            SHELL_LABEL_TEXT_RGB,
            ShellAlign::H_CENTER,
        );
    }

    /// A framed plate with a centred caption, for the buttons the MNBTTN art
    /// is wider than.
    fn plate(&mut self, rect: RectPx, label: &str) {
        self.rect(rect, SHELL_MODAL_PANEL_RGB, SHELL_CONTROL_DEPTH);
        push_ownerdraw_two_pixel_bevel_frame(
            &mut self.controls,
            self.atlas,
            rect,
            SHELL_CONTROL_DEPTH,
        );
        self.text(rect, label, SHELL_LABEL_TEXT_RGB, ShellAlign::H_CENTER);
    }

    fn testing(&mut self, page: &ControllerPage) {
        let l = self.layout;
        for (index, (id, label)) in BUTTONS.iter().enumerate() {
            let rect = l.test_button(index);
            let mask = 1 << id;
            let held = page.sample.held & mask != 0;
            // The art itself shows the press; the caption under it keeps the
            // edge the sample carried.
            self.button(rect, label, held);
            let edge = if held || (page.pressed & mask != 0 && page.released & mask == 0) {
                Some(("VERA:PadPressed", SHELL_LABEL_TEXT_RGB))
            } else if page.released & mask != 0 {
                Some((
                    "VERA:PadReleased",
                    OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7,
                ))
            } else {
                None
            };
            if let Some((status, color)) = edge {
                self.text(
                    RectPx::new(rect.x, rect.y + rect.h, rect.w, 20),
                    &tr(status),
                    color,
                    ShellAlign::H_CENTER,
                );
            }
        }
    }

    fn mapping(&mut self, page: &ControllerPage, strings: &Strings) {
        let l = self.layout;
        // The list's own frame and scrollbar, as the keyboard page's command
        // list; the two columns are its rows, laid out by the page.
        let geometry = ShellListGeometry::with_visible_rows(
            l.list(),
            ACTIONS.len(),
            MAPPING_VISIBLE,
            page.scroll_top,
            ListMetrics::scaled(l.scale),
        );
        list_view_controls(
            &mut self.controls,
            self.atlas,
            geometry,
            (None, page.scroll_top, None),
            l.scale,
        );
        let first = page.scroll_top + 1;
        let last = (page.scroll_top + MAPPING_VISIBLE).min(ACTIONS.len());
        self.text(
            l.range(),
            &format!("{first}-{last} / {}", ACTIONS.len()),
            SHELL_LABEL_TEXT_RGB,
            ShellAlign::H_RIGHT,
        );
        let padding = (4.0 * l.scale.factor()).round() as i32;
        let key_width = l.row(0).w * 2 / 5;
        for position in 0..MAPPING_VISIBLE {
            let index = page.scroll_top + position;
            if index >= ACTIONS.len() {
                break;
            }
            let rect = l.row(position);
            if index == page.selected {
                self.rect(
                    rect,
                    OWNERDRAW_SELECTED_RGB_FROM_DAT_00AC4604_PACKED_000000FF,
                    SHELL_CONTROL_DEPTH - 0.00001,
                );
            }
            self.text(
                RectPx::new(
                    rect.x + padding,
                    rect.y,
                    rect.w - key_width - 2 * padding,
                    rect.h,
                ),
                &action_label(index, strings),
                SHELL_LABEL_TEXT_RGB,
                ShellAlign::NONE,
            );
            let binding = if index == page.selected && page.recording() {
                tr("VERA:PadListening")
            } else {
                page.settings
                    .binding(index)
                    .map_or_else(|| tr("VERA:PadUnbound"), |chord| chord.to_string())
            };
            self.text(
                RectPx::new(
                    rect.x + rect.w - key_width,
                    rect.y,
                    key_width - padding,
                    rect.h,
                ),
                &binding,
                SHELL_LABEL_TEXT_RGB,
                ShellAlign::H_RIGHT,
            );
        }
    }

    fn sticks(&mut self, page: &ControllerPage) {
        let l = self.layout;
        let white = self.atlas.white_pixel;
        let look = TextLook {
            align: ShellAlign::NONE,
            glyph: l.scale.factor(),
            rgb: SHELL_LABEL_TEXT_RGB,
        };
        for (stick, side) in ["VERA:PadLeftStick", "VERA:PadRightStick"]
            .into_iter()
            .enumerate()
        {
            let group = l.stick_box(stick);
            let x = 95 + stick as i32 * 265;
            let caption = tr(side);
            push_frame(
                &mut self.controls,
                &mut self.texts,
                self.font,
                white,
                group,
                FrameArt::Group,
                Some((&caption, true)),
                look,
                l.scale,
                TextWeight::Bold,
            );
            if stick == page.selected {
                push_rect_outline(
                    &mut self.controls,
                    self.atlas,
                    group,
                    SHELL_LABEL_TEXT_RGB,
                    SHELL_CONTROL_DEPTH - 0.00002,
                );
            }
            let [raw_x, raw_y] = page.sample.sticks[stick];
            let [filtered_x, filtered_y] = [
                page.settings.filter(stick, raw_x),
                page.settings.filter(stick, raw_y),
            ];
            let raw = |axis| (f64::from(axis) / 32767.0).clamp(-1.0, 1.0);
            let (cx, cy, radius) = (x + 125, 232, 74);
            let scope = l.rect(cx - radius, cy - radius, 2 * radius, 2 * radius);
            push_frame(
                &mut self.controls,
                &mut self.texts,
                self.font,
                white,
                scope,
                FrameArt::Plain { outer_light: true },
                None,
                look,
                l.scale,
                TextWeight::Regular,
            );
            let dark = OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68;
            self.rect(
                l.rect(cx - radius, cy, 2 * radius, 1),
                dark,
                SHELL_CONTROL_DEPTH,
            );
            self.rect(
                l.rect(cx, cy - radius, 1, 2 * radius),
                dark,
                SHELL_CONTROL_DEPTH,
            );
            let dz = i32::from(page.settings.dead_zones[stick]) * radius / 100;
            if dz > 0 {
                self.rect(
                    l.rect(cx - dz, cy - dz, dz * 2, dz * 2),
                    SHELL_MODAL_PANEL_RGB,
                    SHELL_CONTROL_DEPTH - 0.00001,
                );
            }
            let marker = |sx: f64, sy: f64, size: i32| {
                let dx = (sx * f64::from(radius - 5)).round() as i32;
                let dy = (sy * f64::from(radius - 5)).round() as i32;
                l.rect(cx + dx - size / 2, cy - dy - size / 2, size, size)
            };
            self.rect(
                marker(raw(raw_x), raw(raw_y), 12),
                OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7,
                SHELL_CONTROL_DEPTH - 0.00003,
            );
            self.rect(
                marker(filtered_x, filtered_y, 7),
                SHELL_LABEL_TEXT_RGB,
                SHELL_CONTROL_DEPTH - 0.00004,
            );
            for (row, (key, ax, ay, color)) in [
                (
                    "VERA:PadRaw",
                    raw(raw_x),
                    raw(raw_y),
                    OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7,
                ),
                (
                    "VERA:PadFiltered",
                    filtered_x,
                    filtered_y,
                    SHELL_LABEL_TEXT_RGB,
                ),
                (
                    "VERA:PadPeak",
                    raw(page.peak[stick][0]),
                    raw(page.peak[stick][1]),
                    OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let label = format!(
                    "{}   X {:+.0}%   Y {:+.0}%",
                    tr(key),
                    ax * 100.0,
                    ay * 100.0
                );
                self.text(
                    l.rect(x, 316 + row as i32 * 20, 250, 20),
                    &label,
                    color,
                    ShellAlign::H_CENTER,
                );
            }
            self.plate(l.dead_zone(stick, -1), "\u{2212}");
            self.text(
                l.rect(x + 86, 384, 78, 26),
                &format!("{}%", page.settings.dead_zones[stick]),
                SHELL_LABEL_TEXT_RGB,
                ShellAlign::H_CENTER,
            );
            self.plate(l.dead_zone(stick, 1), "+");
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    screen: &GameScreen,
    keyboard_dialog: Option<&KeyboardState>,
    shell_layout: &ShellLayout,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    match_presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
    cursor_ctx: ShellCursorContext,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    shell: Option<InGameShellGeometry>,
    page: &ControllerPage,
    strings: &Strings,
) -> anyhow::Result<()> {
    let (width, height, shell_side2_y) = shell.as_ref().map_or(
        (
            renderer.window_chrome_width(screen) as i32,
            renderer.window_chrome_height(screen) as i32,
            None,
        ),
        |shell| (shell.width, shell.height, Some(shell.layout.side2.y)),
    );
    let layout = Layout::new(width, height, shell_side2_y);
    let Some(atlas) = shell_art.skirmish_chrome() else {
        return Ok(());
    };
    // The keyboard page's own frame: its heading, right panel and Back.
    let Some(keyboard) = crate::app::input::keyboard::layout(
        platform,
        renderer,
        screen,
        shell_layout,
        keyboard_dialog,
        sim_runtime,
        input,
        match_presentation,
        menus,
        rules,
        settings,
    ) else {
        return Ok(());
    };
    let mut paint = Paint {
        layout,
        atlas,
        font: &renderer.bit_font,
        controls: Vec::new(),
        texts: Vec::new(),
    };
    // The family page's right-panel title, and the dialog's own heading.
    paint.text(
        keyboard.title,
        &tr("VERA:PadTitle"),
        SHELL_LABEL_TEXT_RGB,
        ShellAlign::PANEL_TITLE,
    );
    let tab_label = match page.tab {
        Tab::Test => "VERA:PadTest",
        Tab::Mapping => "VERA:PadMapping",
        Tab::Sticks => "VERA:PadSticks",
    };
    paint.text(
        keyboard.labels[3].1,
        &format!("{} - {}", tr("VERA:PadTitle"), tr(tab_label)),
        SHELL_LABEL_TEXT_RGB,
        ShellAlign::H_CENTER,
    );
    match page.tab {
        Tab::Test => paint.testing(page),
        Tab::Mapping => paint.mapping(page, strings),
        Tab::Sticks => paint.sticks(page),
    }
    let hint = if page.recording() {
        tr("VERA:PadCapture")
    } else if let Some(notice) = page.notice.as_ref() {
        notice.clone()
    } else {
        let label = match page.tab {
            Tab::Test => "VERA:PadTestHint",
            Tab::Mapping => "VERA:PadMappingHint",
            Tab::Sticks => "VERA:PadStickHint",
        };
        tr(label)
    };
    paint.text(layout.hint(), &hint, SHELL_LABEL_TEXT_RGB, ShellAlign::NONE);
    let reset = if page.tab == Tab::Sticks {
        "VERA:PadResetPeak"
    } else {
        "VERA:PadDefaults"
    };
    for (index, key) in [reset, "VERA:PadSave"].into_iter().enumerate() {
        paint.button(layout.footer(index), &tr(key), false);
    }
    let mut side = None;
    let mut art = if let Some(shell) = shell.as_ref() {
        let Some(sidebar) =
            crate::app::presentation::sidebar_render::current_sidebar_chrome_parts(
                sim_runtime,
                match_presentation,
                rules,
            )
        else {
            return Ok(());
        };
        side = Some(SideButtons {
            frames: sidebar.in_game_shell.buttons,
            theme: crate::app::presentation::sidebar_render::current_sidebar_theme_parts(
                sim_runtime,
                match_presentation,
                rules,
            ),
            clip: RectPx::new(0, 0, width, height),
        });
        in_game_shell::background_instances(
            renderer,
            shell_art,
            shell_layout,
            sim_runtime,
            match_presentation,
            rules,
            settings,
            sidebar,
            shell,
        )
    } else {
        super::launcher_options::launcher_background_instances(
            atlas,
            width as u32,
            height as u32,
            layout.scale,
        )
    };
    // The right panel's column: the three page tabs stacked top-to-bottom,
    // followed by the keyboard page's button above Back at the bottom.
    let mut right_buttons: Vec<(RectPx, String, bool)> = Tab::ALL
        .into_iter()
        .zip(["VERA:PadTest", "VERA:PadMapping", "VERA:PadSticks"])
        .enumerate()
        .map(|(index, (tab, key))| (layout.tab(keyboard, index), tr(key), page.tab == tab))
        .collect();
    right_buttons.push((keyboard_link(keyboard), tr("VERA:PadKeyboard"), false));
    right_buttons.push((keyboard.back, tr("VERA:PadBack"), false));
    for (rect, label, active) in right_buttons {
        if let Some(side) = side {
            push_side_button(
                &mut art,
                &mut paint.texts,
                paint.font,
                side,
                rect,
                Some(&label),
                PauseMenuButtonState {
                    pressed: active,
                    highlighted: active,
                    enabled: true,
                },
                layout.scale.factor(),
            );
        } else {
            push_right_panel_button_shp(
                &mut paint.controls,
                atlas,
                rect,
                vera20k_gui::shell::button::ButtonVisual {
                    pressed: active,
                    highlighted: active,
                },
                false,
                SHELL_CONTROL_DEPTH,
            );
            paint.text(
                button_text_rect(rect, active),
                &label,
                SHELL_LABEL_TEXT_RGB,
                ShellAlign::H_CENTER,
            );
        }
    }
    in_game_shell::render_shell_frame(
        platform,
        renderer,
        shell_art,
        screen,
        None,
        shell_layout,
        sim_runtime,
        input,
        match_presentation,
        menus,
        rules,
        settings,
        encoder,
        destination,
        InGameShellFrame {
            art,
            controls: paint.controls,
            texts: paint.texts,
            label: "Switch Controller",
        },
        if shell.is_some() {
            ShellFrameArt::Sidebar
        } else {
            ShellFrameArt::Launcher
        },
        Default::default(),
        ShellFrameCursor::Visible(cursor_ctx),
    )?;
    Ok(())
}
