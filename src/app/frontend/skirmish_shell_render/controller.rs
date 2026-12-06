//! Switch input diagnostics. Its layout also owns the pointer hit targets.
use super::chrome::push_solid_rect;
use super::in_game_shell::{self, InGameShellFrame, ShellFrameArt, ShellFrameCursor};
use crate::app::frontend::state::FrontendState;
use crate::app::input::controller::{ControllerPage, Layout, Tab, action_label};
use crate::app::match_runtime::state::MatchState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::i18n::tr;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::shell_text::{ShellTextDraw, TextRect, draw_in_rect_scaled};
use crate::ui::shell::geom::{RectPx, ShellAlign};
use winit::platform::horizon::{ACTIONS, BUTTONS};

const BORDER: [f32; 3] = [0.17, 0.26, 0.30];
const PANEL: [f32; 3] = [0.035, 0.065, 0.085];
const BUTTON: [f32; 3] = [0.085, 0.14, 0.17];
const SELECTED: [f32; 3] = [0.13, 0.32, 0.36];
const EQUIPMENT: [f32; 3] = [0.07, 0.19, 0.20];
const MUTED: [f32; 3] = [0.66, 0.74, 0.76];
const WHITE: [f32; 3] = [0.93, 0.96, 0.96];
const TEAL: [f32; 3] = [0.31, 0.92, 0.76];
const AMBER: [f32; 3] = [0.96, 0.73, 0.36];

struct Paint<'a> {
    layout: Layout,
    atlas: &'a crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas,
    font: &'a BitFont,
    controls: Vec<SpriteInstance>,
    texts: Vec<ShellTextDraw>,
}

impl Paint<'_> {
    fn rect(&mut self, rect: RectPx, rgb: [f32; 3], depth: f32) {
        push_solid_rect(&mut self.controls, self.atlas, rect, rgb, depth);
    }

    fn text(&mut self, rect: RectPx, text: &str, color: [f32; 3], centered: bool) {
        let mut align = ShellAlign::SINGLE_LINE | ShellAlign::V_CENTER;
        if centered {
            align = align | ShellAlign::H_CENTER;
        }
        self.texts.push(draw_in_rect_scaled(
            self.font,
            text,
            TextRect::of(rect),
            color,
            align,
            [0.0; 2],
            0.2,
            self.layout.scale.factor(),
        ));
    }

    fn button(&mut self, rect: RectPx, label: &str, active: bool) {
        self.rect(rect, if active { SELECTED } else { BUTTON }, 0.45);
        self.text(rect, label, if active { TEAL } else { WHITE }, true);
    }

    fn testing(&mut self, page: &ControllerPage) {
        let l = self.layout;
        for (index, (id, label)) in BUTTONS.iter().enumerate() {
            let rect = l.rect(
                56 + (index % 5) as i32 * 138,
                177 + (index / 5) as i32 * 68,
                128,
                56,
            );
            let mask = 1 << id;
            let held = page.sample.held & mask != 0;
            let edge = if held || (page.pressed & mask != 0 && page.released & mask == 0) {
                Some(("VERA:PadPressed", TEAL))
            } else if page.released & mask != 0 {
                Some(("VERA:PadReleased", AMBER))
            } else {
                None
            };
            self.rect(rect, if held { SELECTED } else { BUTTON }, 0.45);
            self.text(
                RectPx::new(rect.x, rect.y, rect.w, rect.h * 3 / 5),
                label,
                WHITE,
                true,
            );
            if let Some((status, color)) = edge {
                self.text(
                    RectPx::new(rect.x, rect.y + rect.h * 3 / 5, rect.w, rect.h * 2 / 5),
                    &tr(status),
                    color,
                    true,
                );
            }
        }
    }

    fn mapping(&mut self, page: &ControllerPage) {
        let l = self.layout;
        for index in 0..ACTIONS.len() {
            let rect = l.row(index);
            let padding = (10.0 * l.scale.factor()).round() as i32;
            let key_width = rect.w * 2 / 5;
            let selected = index == page.selected;
            self.rect(rect, if selected { SELECTED } else { BUTTON }, 0.45);
            self.text(
                RectPx::new(
                    rect.x + padding,
                    rect.y,
                    rect.w - key_width - padding,
                    rect.h,
                ),
                &action_label(index),
                WHITE,
                false,
            );
            let binding = if selected && page.recording() {
                tr("VERA:PadListening")
            } else {
                page.settings.binding(index).to_string()
            };
            self.text(
                RectPx::new(rect.x + rect.w - key_width, rect.y, key_width, rect.h),
                &binding,
                if selected { TEAL } else { MUTED },
                true,
            );
        }
    }

    fn sticks(&mut self, page: &ControllerPage) {
        let l = self.layout;
        for (stick, side) in ["VERA:PadLeftStick", "VERA:PadRightStick"]
            .into_iter()
            .enumerate()
        {
            let x = 56 + stick as i32 * 345;
            self.rect(
                l.rect(x, 160, 337, 323),
                if stick == page.selected {
                    SELECTED
                } else {
                    BUTTON
                },
                0.48,
            );
            self.text(l.rect(x, 165, 337, 26), &tr(side), WHITE, true);
            let [raw_x, raw_y] = page.sample.sticks[stick];
            let [filtered_x, filtered_y] = [
                page.settings.filter(stick, raw_x),
                page.settings.filter(stick, raw_y),
            ];
            let raw = |axis| (f64::from(axis) / 32767.0).clamp(-1.0, 1.0);
            let (cx, cy, radius) = (x + 168, 282, 82);
            let dz = i32::from(page.settings.dead_zones[stick]) * radius / 100;
            self.rect(
                l.rect(cx - radius, cy - radius, 2 * radius, 2 * radius),
                PANEL,
                0.43,
            );
            self.rect(l.rect(cx - radius, cy, 2 * radius, 1), BORDER, 0.39);
            self.rect(l.rect(cx, cy - radius, 1, 2 * radius), BORDER, 0.39);
            self.rect(l.rect(cx - dz, cy - dz, dz * 2, dz * 2), EQUIPMENT, 0.40);
            let marker = |sx: f64, sy: f64, size: i32| {
                let dx = (sx * f64::from(radius - 5)).round() as i32;
                let dy = (sy * f64::from(radius - 5)).round() as i32;
                l.rect(cx + dx - size / 2, cy - dy - size / 2, size, size)
            };
            self.rect(marker(raw(raw_x), raw(raw_y), 14), AMBER, 0.33);
            self.rect(marker(filtered_x, filtered_y, 7), TEAL, 0.30);
            for (row, (key, ax, ay, color)) in [
                ("VERA:PadRaw", raw(raw_x), raw(raw_y), AMBER),
                ("VERA:PadFiltered", filtered_x, filtered_y, TEAL),
                (
                    "VERA:PadPeak",
                    raw(page.peak[stick][0]),
                    raw(page.peak[stick][1]),
                    MUTED,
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
                    l.rect(x, 371 + row as i32 * 20, 337, 20),
                    &label,
                    color,
                    true,
                );
            }
            self.button(l.dead_zone(stick, -1), "−", false);
            self.text(
                l.rect(x + 143, 440, 99, 34),
                &format!("{}%", page.settings.dead_zones[stick]),
                WHITE,
                true,
            );
            self.button(l.dead_zone(stick, 1), "+", false);
        }
    }
}

pub(super) fn render<R>(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &crate::app::frontend::shell_art::ShellArt,
    frontend: &FrontendState,
    movie_player: &crate::app::frontend::fullscreen_movie::MoviePlayer<R>,
    movies: &crate::app::frontend::movies_page::MoviesPage,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    saved_games: &crate::app::saved_games_page::SavedGamesPage,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    shell: Option<(i32, i32)>,
    page: &ControllerPage,
) -> anyhow::Result<()> {
    let layout = Layout::new(
        renderer.render_width(&frontend.screen) as i32,
        renderer.render_height(&frontend.screen) as i32,
    );
    let layout = shell.map_or(layout, |(w, h)| Layout::new(w, h));
    let Some(atlas) = shell_art.skirmish_chrome() else {
        return Ok(());
    };
    let mut paint = Paint {
        layout,
        atlas,
        font: &renderer.bit_font,
        controls: Vec::new(),
        texts: Vec::new(),
    };
    paint.rect(layout.rect(39, 41, 720, 536), BORDER, 0.59);
    paint.rect(layout.rect(41, 43, 716, 532), PANEL, 0.58);
    paint.text(
        layout.rect(56, 50, 680, 42),
        &tr("VERA:PadTitle"),
        WHITE,
        false,
    );
    for (index, (tab, label)) in Tab::ALL
        .into_iter()
        .zip(["VERA:PadTest", "VERA:PadMapping", "VERA:PadSticks"])
        .enumerate()
    {
        paint.button(layout.tab(index), &tr(label), page.tab == tab);
    }
    match page.tab {
        Tab::Test => paint.testing(page),
        Tab::Mapping => paint.mapping(page),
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
    paint.text(layout.rect(56, 491, 682, 28), &hint, MUTED, false);
    let reset = if page.tab == Tab::Sticks {
        "VERA:PadResetPeak"
    } else {
        "VERA:PadDefaults"
    };
    for (index, key) in [reset, "VERA:PadSave", "VERA:PadKeyboard", "VERA:PadBack"]
        .into_iter()
        .enumerate()
    {
        paint.button(layout.footer(index), &tr(key), false);
    }
    in_game_shell::render_shell_frame(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        shell_layout,
        match_state,
        rules_source,
        shell_rules,
        settings,
        saved_games,
        encoder,
        destination,
        InGameShellFrame {
            art: Vec::new(),
            controls: paint.controls,
            texts: paint.texts,
            label: "Switch Controller",
        },
        if shell.is_some() {
            ShellFrameArt::Sidebar
        } else {
            ShellFrameArt::Clear
        },
        Default::default(),
        ShellFrameCursor::Visible,
    )?;
    Ok(())
}
