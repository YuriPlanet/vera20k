//! Retained-mode window-pixel view for the offline in-game RA2: Yuri's Revenge
//! Cheat Console.
//!
//! Renders the collapsed `[CHEATS]` HUD badge or expanded faction-themed
//! beveled metallic console into two `RetainedHud` runs (solid chrome fills
//! below text glyphs) so the window pass can draw it crisply at native window
//! pixels before the software cursor.

mod dock;
mod streamer;

use vera20k_gui::{Layer, Origin, Rect, Rgba};

use crate::i18n::{tr, tr_fill};
use crate::render::batch::{InstanceBufferPool, SpriteInstance};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::hud_paint::{HudPaint, HudSpace, Material, NodeDraw};
use crate::render::retained_hud::{Rest, RetainedHud};
use crate::render::text_engine::Fit;

use super::{
    AI_DIFFICULTY_ORDER, CheatPanelData, CheatPanelState, CheatPanelTheme, CheatTab, CheatToggle,
    HitTarget, PanelButton, PanelLayout, PanelRect, SPAWN_VISIBLE_ROWS, SUPER_VISIBLE_ROWS,
    TextFieldId, ai_difficulty_label,
};

pub const SOLID_POOL_KEY: &str = "cheat_panel_solid";
pub const TEXT_POOL_KEY: &str = "cheat_panel_text";

const MAX_NODES: usize = 1536;
const SOLIDS: usize = 0;
const TEXTS: usize = 1;

// Authentic RA2 / Yuri's Revenge retail owner-draw base colours:
// - SHELL_LABEL_TEXT_RGB (#FFFF00)
// - OWNERDRAW_BEVEL_LIGHT (#A7BEC5) / OWNERDRAW_BEVEL_DARK (#687A80)
const BLACK_SEAM: Rgba = Rgba(4, 4, 6, 255);
const SHADOW_DROP: Rgba = Rgba(0, 0, 0, 165);
const CRT_BG: Rgba = Rgba(6, 8, 10, 252);
const CRT_SHADOW: Rgba = Rgba(2, 3, 4, 255);
const RA2_YELLOW: Rgba = Rgba(255, 255, 0, 255);
const RA2_GOLD: Rgba = Rgba(250, 212, 72, 255);
const TEXT_BRIGHT: Rgba = Rgba(240, 242, 246, 255);
const TEXT_MUTED: Rgba = Rgba(176, 182, 192, 255);
const LED_ON: Rgba = Rgba(68, 242, 114, 255);
const LED_ON_BG: Rgba = Rgba(18, 62, 30, 245);
const LED_OFF: Rgba = Rgba(88, 36, 36, 235);
const LED_OFF_BG: Rgba = Rgba(24, 14, 16, 240);
const BANNER_BG: Rgba = Rgba(92, 58, 12, 248);
const BANNER_TRIM: Rgba = Rgba(255, 214, 48, 255);
const DANGER_BG: Rgba = Rgba(124, 24, 24, 250);
const DANGER_HOVER: Rgba = Rgba(168, 34, 34, 255);
const DANGER_PRESSED: Rgba = Rgba(82, 14, 14, 255);
const DANGER_HI: Rgba = Rgba(224, 104, 96, 255);
const DANGER_LO: Rgba = Rgba(64, 12, 12, 255);
const PRIMARY_BG: Rgba = Rgba(28, 92, 44, 250);
const PRIMARY_HOVER: Rgba = Rgba(42, 128, 62, 255);
const PRIMARY_PRESSED: Rgba = Rgba(18, 62, 28, 255);
const PRIMARY_HI: Rgba = Rgba(114, 224, 138, 255);
const PRIMARY_LO: Rgba = Rgba(14, 48, 22, 255);

#[derive(Clone, Copy)]
struct ConsolePalette {
    body_bg: Rgba,
    group_bg: Rgba,
    header_bg: Rgba,
    header_sheen: Rgba,
    bevel_hi: Rgba,
    bevel_lo: Rgba,
    accent_trim: Rgba,
    bracket: Rgba,
    btn_bg: Rgba,
    btn_sheen: Rgba,
    btn_hover: Rgba,
    btn_pressed: Rgba,
    btn_hi: Rgba,
    btn_lo: Rgba,
    tab_bg: Rgba,
    tab_active: Rgba,
    row_hover: Rgba,
    row_selected: Rgba,
    section_text: Rgba,
}

fn palette_for(theme: CheatPanelTheme) -> ConsolePalette {
    match theme {
        CheatPanelTheme::Yuri => ConsolePalette {
            body_bg: Rgba(22, 12, 30, 248),
            group_bg: Rgba(15, 8, 22, 242),
            header_bg: Rgba(48, 20, 66, 252),
            header_sheen: Rgba(86, 40, 114, 95),
            bevel_hi: Rgba(184, 152, 208, 255),
            bevel_lo: Rgba(64, 34, 88, 255),
            accent_trim: Rgba(174, 72, 232, 255),
            bracket: Rgba(248, 210, 74, 255),
            btn_bg: Rgba(48, 24, 68, 248),
            btn_sheen: Rgba(144, 92, 184, 62),
            btn_hover: Rgba(74, 38, 102, 252),
            btn_pressed: Rgba(30, 14, 44, 255),
            btn_hi: Rgba(178, 136, 212, 255),
            btn_lo: Rgba(34, 16, 48, 255),
            tab_bg: Rgba(34, 16, 48, 244),
            tab_active: Rgba(64, 28, 92, 252),
            row_hover: Rgba(64, 32, 88, 225),
            row_selected: Rgba(92, 42, 128, 248),
            section_text: Rgba(234, 184, 255, 255),
        },
        CheatPanelTheme::Soviet => ConsolePalette {
            body_bg: Rgba(28, 12, 12, 248),
            group_bg: Rgba(19, 8, 8, 242),
            header_bg: Rgba(74, 18, 18, 252),
            header_sheen: Rgba(138, 42, 36, 95),
            bevel_hi: Rgba(198, 154, 144, 255),
            bevel_lo: Rgba(84, 32, 28, 255),
            accent_trim: Rgba(214, 42, 32, 255),
            bracket: Rgba(252, 212, 64, 255),
            btn_bg: Rgba(68, 22, 20, 248),
            btn_sheen: Rgba(172, 74, 64, 62),
            btn_hover: Rgba(102, 32, 28, 252),
            btn_pressed: Rgba(42, 12, 12, 255),
            btn_hi: Rgba(208, 128, 118, 255),
            btn_lo: Rgba(48, 14, 12, 255),
            tab_bg: Rgba(46, 16, 16, 244),
            tab_active: Rgba(90, 24, 22, 252),
            row_hover: Rgba(88, 30, 26, 225),
            row_selected: Rgba(124, 36, 30, 248),
            section_text: Rgba(255, 210, 96, 255),
        },
        CheatPanelTheme::Allied => ConsolePalette {
            body_bg: Rgba(13, 21, 34, 248),
            group_bg: Rgba(8, 14, 24, 242),
            header_bg: Rgba(24, 46, 76, 252),
            header_sheen: Rgba(78, 124, 178, 95),
            bevel_hi: Rgba(167, 190, 197, 255),
            bevel_lo: Rgba(72, 92, 110, 255),
            accent_trim: Rgba(58, 140, 224, 255),
            bracket: Rgba(250, 214, 72, 255),
            btn_bg: Rgba(28, 48, 76, 248),
            btn_sheen: Rgba(114, 158, 206, 62),
            btn_hover: Rgba(44, 74, 114, 252),
            btn_pressed: Rgba(16, 28, 46, 255),
            btn_hi: Rgba(158, 186, 206, 255),
            btn_lo: Rgba(20, 34, 54, 255),
            tab_bg: Rgba(18, 32, 52, 244),
            tab_active: Rgba(36, 64, 102, 252),
            row_hover: Rgba(38, 62, 96, 225),
            row_selected: Rgba(50, 84, 134, 248),
            section_text: Rgba(168, 214, 255, 255),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ViewCacheKey {
    revision: u64,
    viewport: [i32; 4],
    frame_bounds: [i32; 4],
    scale_bits: u32,
    uses_noto: bool,
    fetched_fonts: usize,
    catalog_revision: u64,
}

impl ViewCacheKey {
    fn of(data: &CheatPanelData, font: &BitFont) -> Self {
        let round_rect = |r: PanelRect| {
            [
                r.x.round() as i32,
                r.y.round() as i32,
                r.w.round() as i32,
                r.h.round() as i32,
            ]
        };
        Self {
            revision: data.revision,
            viewport: round_rect(data.snapshot.viewport),
            frame_bounds: round_rect(data.snapshot.frame_bounds),
            scale_bits: data.snapshot.scale.to_bits(),
            uses_noto: font.uses_noto(),
            fetched_fonts: crate::render::text_engine::fetched_fonts(),
            catalog_revision: crate::i18n::catalog_revision(),
        }
    }
}

pub struct CheatPanelView {
    nodes: RetainedHud,
    scale: f32,
    built_key: Option<ViewCacheKey>,
    built_atlas: std::sync::Weak<()>,
    solid_instances: Vec<SpriteInstance>,
    text_instances: Vec<SpriteInstance>,
}

impl Default for CheatPanelView {
    fn default() -> Self {
        Self::new()
    }
}

impl CheatPanelView {
    pub fn new() -> Self {
        Self {
            nodes: RetainedHud::new(Layer::Field, Origin::Host, MAX_NODES, 2, Rest::Hide),
            scale: 1.0,
            built_key: None,
            built_atlas: std::sync::Weak::new(),
            solid_instances: Vec::new(),
            text_instances: Vec::new(),
        }
    }

    pub fn clear_cache(&mut self) {
        self.built_key = None;
        self.built_atlas = std::sync::Weak::new();
        self.solid_instances.clear();
        self.text_instances.clear();
    }

    fn begin(&mut self, scale: f32) {
        self.scale = scale;
        self.nodes.begin();
        for run in [SOLIDS, TEXTS] {
            self.nodes.select(run);
            self.nodes.part(None);
        }
    }

    fn fill(&mut self, rect: PanelRect, color: Rgba) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let draw = NodeDraw {
            position: Some([rect.x, rect.y]),
            size: Some([rect.w, rect.h]),
            ..Default::default()
        };
        self.nodes.select(SOLIDS);
        self.nodes.fill(whole(rect), color, draw);
    }

    fn outline(&mut self, rect: PanelRect, color: Rgba, thickness: f32) {
        let t = thickness.max(1.0);
        self.fill(PanelRect::new(rect.x, rect.y, rect.w, t), color);
        self.fill(
            PanelRect::new(rect.x, rect.y + rect.h - t, rect.w, t),
            color,
        );
        self.fill(PanelRect::new(rect.x, rect.y, t, rect.h), color);
        self.fill(
            PanelRect::new(rect.x + rect.w - t, rect.y, t, rect.h),
            color,
        );
    }

    /// Classic RA2/YR raised (or depressed) 3D beveled metallic plate.
    fn bevel_plate(
        &mut self,
        rect: PanelRect,
        fill: Rgba,
        sheen: Option<Rgba>,
        hi: Rgba,
        lo: Rgba,
        pressed: bool,
    ) {
        let t = self.scale.max(1.0);
        self.fill(rect, fill);
        if let Some(sheen) = sheen {
            let sheen_h = (rect.h * 0.42).max(t);
            let sy = if pressed {
                rect.y + rect.h - sheen_h - t
            } else {
                rect.y + t
            };
            self.fill(
                PanelRect::new(rect.x + t, sy, (rect.w - 2.0 * t).max(0.0), sheen_h),
                sheen,
            );
        }
        let (top_left, bot_right) = if pressed { (lo, hi) } else { (hi, lo) };
        self.fill(PanelRect::new(rect.x, rect.y, rect.w, t), top_left);
        self.fill(PanelRect::new(rect.x, rect.y, t, rect.h), top_left);
        self.fill(
            PanelRect::new(rect.x, rect.bottom() - t, rect.w, t),
            bot_right,
        );
        self.fill(
            PanelRect::new(rect.right() - t, rect.y, t, rect.h),
            bot_right,
        );
    }

    /// Sunken RA2 CRT well (edit boxes, unit list, credits counter).
    fn sunken_crt(&mut self, rect: PanelRect, border_override: Option<Rgba>, pal: &ConsolePalette) {
        let t = self.scale.max(1.0);
        self.fill(rect, CRT_BG);
        if let Some(border) = border_override {
            self.outline(rect, border, (1.5 * self.scale).max(1.0));
        } else {
            self.fill(PanelRect::new(rect.x, rect.y, rect.w, t), CRT_SHADOW);
            self.fill(PanelRect::new(rect.x, rect.y, t, rect.h), CRT_SHADOW);
            self.fill(
                PanelRect::new(rect.x, rect.bottom() - t, rect.w, t),
                pal.bevel_lo,
            );
            self.fill(
                PanelRect::new(rect.right() - t, rect.y, t, rect.h),
                pal.bevel_lo,
            );
            self.outline(rect.inset(t, t), BLACK_SEAM, 1.0);
        }
    }

    /// Four crisp Command & Conquer metallic L-brackets on outer console corners.
    fn corner_brackets(&mut self, rect: PanelRect, color: Rgba) {
        let s = self.scale;
        let len = 11.0 * s;
        let t = (2.0 * s).max(1.5);
        // Top-left
        self.fill(PanelRect::new(rect.x, rect.y, len, t), color);
        self.fill(PanelRect::new(rect.x, rect.y, t, len), color);
        // Top-right
        self.fill(PanelRect::new(rect.right() - len, rect.y, len, t), color);
        self.fill(PanelRect::new(rect.right() - t, rect.y, t, len), color);
        // Bottom-left
        self.fill(PanelRect::new(rect.x, rect.bottom() - t, len, t), color);
        self.fill(PanelRect::new(rect.x, rect.bottom() - len, t, len), color);
        // Bottom-right
        self.fill(
            PanelRect::new(rect.right() - len, rect.bottom() - t, len, t),
            color,
        );
        self.fill(
            PanelRect::new(rect.right() - t, rect.bottom() - len, t, len),
            color,
        );
    }

    fn group_box(
        &mut self,
        font: &BitFont,
        group: PanelRect,
        header: PanelRect,
        title: &str,
        pal: &ConsolePalette,
    ) {
        let s = self.scale;
        let t = s.max(1.0);
        self.fill(group, pal.group_bg);
        self.outline(group, pal.bevel_lo, t);
        self.fill(
            PanelRect::new(group.x + t, group.y + t, group.w - 2.0 * t, t),
            BLACK_SEAM,
        );
        // Etched header accent bar + title.
        let bar_h = (2.0 * s).max(1.0);
        self.fill(
            PanelRect::new(group.x + 2.0 * s, header.bottom() + s, group.w - 4.0 * s, bar_h),
            pal.accent_trim,
        );
        self.text_at(font, header, title, pal.section_text, false);
    }

    fn text_at(&mut self, font: &BitFont, rect: PanelRect, text: &str, color: Rgba, centered: bool) {
        if text.is_empty() || rect.w <= 2.0 {
            return;
        }
        let s = self.scale;
        let max_font_w = ((rect.w / s).floor() as u32).max(1);
        let fitted = if font.text_width(text) > max_font_w {
            font.truncate_with_ellipsis(text, max_font_w, "...")
        } else {
            text.to_owned()
        };
        let text_w = font.text_width(&fitted) as f32 * s;
        let text_h = font.cell_height() * s;
        let x = if centered {
            rect.x + ((rect.w - text_w) * 0.5).max(0.0)
        } else {
            rect.x
        };
        let y = rect.y + ((rect.h - text_h) * 0.5).max(0.0);
        let draw = NodeDraw {
            position: Some([x, y]),
            text_scale: Some(s),
            fit: Fit::default(),
            ..Default::default()
        };
        self.nodes.select(TEXTS);
        self.nodes.text(
            whole(PanelRect::new(x, y, text_w.max(1.0), text_h.max(1.0))),
            &fitted,
            color,
            draw,
        );
    }

    fn finish_paint(&mut self, font: &BitFont) -> &HudPaint {
        let space = HudSpace {
            origin: [0.0; 2],
            scale: 1.0,
        };
        self.nodes.finish(space, Some(font))
    }
}

fn rebuild_if_needed(state: &mut CheatPanelState, font: &BitFont) -> bool {
    let data = &state.data;
    let view = &mut state.view;
    let key = ViewCacheKey::of(data, font);
    let atlas_epoch = font.atlas_epoch();
    let same_atlas = view.built_atlas.strong_count() > 0
        && std::sync::Weak::ptr_eq(&view.built_atlas, &atlas_epoch);
    if view.built_key == Some(key) && same_atlas {
        return false;
    }
    let layout = data.layout();
    build_view(view, data, &layout, font);
    let mut solids = std::mem::take(&mut view.solid_instances);
    let mut texts = std::mem::take(&mut view.text_instances);
    solids.clear();
    texts.clear();
    let paint = view.finish_paint(font);
    for (material, range) in paint.runs() {
        let slice = &paint.instances()[range.start as usize..range.end as usize];
        match material {
            Material::Solid => solids.extend_from_slice(slice),
            Material::Glyphs => texts.extend_from_slice(slice),
            _ => {}
        }
    }
    view.solid_instances = solids;
    view.text_instances = texts;
    view.built_key = Some(key);
    view.built_atlas = atlas_epoch;
    true
}

#[cfg(test)]
pub fn rebuild_for_test(state: &mut CheatPanelState, font: &BitFont) -> bool {
    if !state.admitted() {
        return false;
    }
    rebuild_if_needed(state, font)
}

/// Rebuild the Cheat Panel sprite instances when its state, viewport, or glyph
/// atlas changed, and upload them into `pool` for the window pass. Returns
/// `true` when there are instances ready to draw this frame.
pub fn upload_panel(
    state: &mut CheatPanelState,
    gpu: &GpuContext,
    font: &BitFont,
    pool: &mut InstanceBufferPool,
) -> bool {
    if !state.admitted() {
        return false;
    }
    rebuild_if_needed(state, font);
    pool.upload(gpu, SOLID_POOL_KEY, &state.view.solid_instances);
    pool.upload(gpu, TEXT_POOL_KEY, &state.view.text_instances);
    !state.view.solid_instances.is_empty() || !state.view.text_instances.is_empty()
}

fn build_view(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    layout: &PanelLayout,
    font: &BitFont,
) {
    let s = layout.scale;
    let pal = palette_for(state.snapshot.theme);
    view.begin(s);

    if let Some(dock) = layout.dock {
        dock::draw(view, state, dock, font, &pal);
        if !state.open {
            if let Some(prompt) = state.snapshot.active_spawn_prompt.as_deref() {
                let banner = layout.collapsed_banner;
                view.fill(banner, BANNER_BG);
                view.outline(banner, BANNER_TRIM, (1.5 * s).max(1.0));
                view.text_at(
                    font,
                    banner.inset(7.0 * s, 2.0 * s),
                    prompt,
                    RA2_YELLOW,
                    false,
                );
            }
            return;
        }
    }
    if !state.open {
        let chip = layout.collapsed_chip;
        let active_count = state.active_toggle_count();
        let hovered = state.hovered == Some(HitTarget::CollapsedChip);
        let pressed = state.pressed == Some(HitTarget::CollapsedChip);
        view.fill(
            PanelRect::new(chip.x + 2.0 * s, chip.y + 2.0 * s, chip.w, chip.h),
            SHADOW_DROP,
        );
        let bg = if pressed {
            pal.btn_pressed
        } else if hovered {
            pal.btn_hover
        } else {
            pal.header_bg
        };
        view.bevel_plate(
            chip,
            bg,
            Some(pal.btn_sheen),
            if hovered { pal.bracket } else { pal.bevel_hi },
            pal.bevel_lo,
            pressed,
        );
        view.outline(chip.inset(s, s), pal.accent_trim, s);
        // Active status LED on left of the chip.
        let led_size = 7.0 * s;
        let led_rect = PanelRect::new(
            chip.x + 7.0 * s,
            chip.y + (chip.h - led_size) * 0.5,
            led_size,
            led_size,
        );
        view.fill(led_rect, if active_count > 0 { LED_ON } else { LED_OFF });
        view.outline(led_rect, BLACK_SEAM, 1.0);
        let label = if active_count > 0 {
            tr_fill("VERA:CheatChipCount", &[("count", &active_count)])
        } else {
            tr("VERA:CheatChip")
        };
        let shift = if pressed { s } else { 0.0 };
        view.text_at(
            font,
            PanelRect::new(
                led_rect.right() + 4.0 * s + shift,
                chip.y + shift,
                (chip.right() - led_rect.right() - 8.0 * s).max(1.0),
                chip.h,
            ),
            &label,
            if active_count > 0 { LED_ON } else { RA2_YELLOW },
            true,
        );

        if let Some(prompt) = state.snapshot.active_spawn_prompt.as_deref() {
            let banner = layout.collapsed_banner;
            view.fill(banner, BANNER_BG);
            view.outline(banner, BANNER_TRIM, (1.5 * s).max(1.0));
            view.text_at(font, banner.inset(7.0 * s, 2.0 * s), prompt, RA2_YELLOW, false);
        }
        return;
    }

    let gifts = state.tab == CheatTab::Streamer;
    let panel = layout.panel;
    // Drop shadow + layered RA2/YR armored console frame.
    view.fill(
        PanelRect::new(panel.x + 4.0 * s, panel.y + 4.0 * s, panel.w, panel.h),
        SHADOW_DROP,
    );
    view.bevel_plate(panel, pal.body_bg, None, pal.bevel_hi, pal.bevel_lo, false);
    view.outline(panel, BLACK_SEAM, s);
    view.outline(panel.inset(2.0 * s, 2.0 * s), pal.accent_trim, (1.5 * s).max(1.0));
    view.corner_brackets(panel, pal.bracket);

    // Command Header (title bar + grip dots + CRT credits counter + close button).
    let title_active =
        state.hovered == Some(HitTarget::TitleBar) || state.dragging.is_some();
    view.bevel_plate(
        layout.title_bar,
        pal.header_bg,
        Some(pal.header_sheen),
        if title_active { RA2_YELLOW } else { pal.bevel_hi },
        pal.bevel_lo,
        false,
    );
    view.fill(
        PanelRect::new(
            layout.title_bar.x,
            layout.title_bar.bottom() - (2.0 * s).max(1.0),
            layout.title_bar.w,
            (2.0 * s).max(1.0),
        ),
        pal.accent_trim,
    );
    // Subtle 2x3 metallic drag-grip pips on the left of the header.
    let grip_color = if title_active { RA2_YELLOW } else { pal.bevel_hi };
    let pip = (2.0 * s).max(1.5);
    for col in 0..2 {
        for row in 0..3 {
            let gx = layout.title_bar.x + 7.0 * s + col as f32 * 4.0 * s;
            let gy = layout.title_bar.y + 8.0 * s + row as f32 * 5.0 * s;
            view.fill(PanelRect::new(gx, gy, pip, pip), grip_color);
        }
    }
    let title_rect = PanelRect::new(
        layout.title_bar.x + 18.0 * s,
        layout.title_bar.y,
        (layout.credits_meter.x - layout.title_bar.x - 24.0 * s).max(20.0),
        layout.title_bar.h,
    );
    view.text_at(
        font,
        title_rect,
        &if gifts {
            tr("VERA:ViewerGifts")
        } else {
            state.snapshot.theme.title()
        },
        RA2_YELLOW,
        false,
    );

    // Sunken RA2 credits readout meter.
    view.sunken_crt(layout.credits_meter, None, &pal);
    let credits_str = if gifts {
        let model = &state.streamer;
        let queued = model.queued_units();
        if queued > 0 {
            format!("{}  +{queued}", tr("VERA:StreamUnits"))
        } else {
            format!(
                "{}  {}/{}",
                tr("VERA:StreamPresets"),
                model.rows.len(),
                super::streamer::MAX_PRESETS
            )
        }
    } else {
        format!("${}", format_credits(state.snapshot.credits))
    };
    view.text_at(
        font,
        layout.credits_meter.inset(4.0 * s, 1.0 * s),
        &credits_str,
        RA2_YELLOW,
        true,
    );

    draw_button(
        view,
        font,
        layout.close_btn,
        "X",
        HitTarget::CloseButton,
        state,
        &pal,
        ButtonTone::Danger,
    );

    // Tabs row (RA2 beveled metallic tabs).
    for &(tab, rect) in layout.tabs.iter().filter(|_| !gifts) {
        let active = state.tab == tab;
        let hovered = state.hovered == Some(HitTarget::Tab(tab));
        let pressed = state.pressed == Some(HitTarget::Tab(tab));
        let bg = if active {
            pal.tab_active
        } else if hovered {
            pal.btn_hover
        } else {
            pal.tab_bg
        };
        view.bevel_plate(
            rect,
            bg,
            Some(pal.btn_sheen),
            if active || hovered {
                pal.bracket
            } else {
                pal.bevel_hi
            },
            pal.bevel_lo,
            pressed,
        );
        if active {
            view.fill(
                PanelRect::new(rect.x + 2.0 * s, rect.y + s, rect.w - 4.0 * s, 2.5 * s),
                RA2_YELLOW,
            );
        }
        view.text_at(
            font,
            rect.inset(4.0 * s, 1.0 * s),
            &tab.label(),
            if active { RA2_YELLOW } else { TEXT_BRIGHT },
            true,
        );
    }

    // Active tab body.
    match state.tab {
        CheatTab::General => draw_general_tab(view, state, layout, font, &pal),
        CheatTab::Combat => draw_combat_tab(view, state, layout, font, &pal),
        CheatTab::Superweapons => draw_superweapons_tab(view, state, layout, font, &pal),
        CheatTab::Spawn => draw_spawn_tab(view, state, layout, font, &pal),
        CheatTab::Ai => draw_ai_tab(view, state, layout, font, &pal),
        CheatTab::Streamer => streamer::draw(view, state, layout, font, &pal),
    }

    // Active map-spawn banner (visible across all tabs while armed).
    if let Some(prompt) = state.snapshot.active_spawn_prompt.as_deref() {
        view.fill(layout.spawn_banner, BANNER_BG);
        view.outline(layout.spawn_banner, BANNER_TRIM, (1.5 * s).max(1.0));
        let text_rect = PanelRect::new(
            layout.spawn_banner.x + 8.0 * s,
            layout.spawn_banner.y,
            (layout.spawn_banner.w - layout.cancel_spawn_btn.w - 16.0 * s).max(1.0),
            layout.spawn_banner.h,
        );
        view.text_at(font, text_rect, prompt, RA2_YELLOW, false);
        draw_button(
            view,
            font,
            layout.cancel_spawn_btn,
            &tr("VERA:Cancel"),
            HitTarget::Button(PanelButton::CancelSpawn),
            state,
            &pal,
            ButtonTone::Danger,
        );
    }

    // Footer status strip + Reset All.
    view.fill(layout.footer, pal.header_bg);
    view.fill(
        PanelRect::new(layout.footer.x, layout.footer.y, layout.footer.w, (1.5 * s).max(1.0)),
        pal.accent_trim,
    );
    let status_box = PanelRect::new(
        layout.footer.x + 6.0 * s,
        layout.footer.y + 4.0 * s,
        if gifts {
            layout.footer.w - 12.0 * s
        } else {
            (layout.reset_btn.x - layout.footer.x - 14.0 * s).max(20.0)
        },
        layout.footer.h - 8.0 * s,
    );
    view.sunken_crt(status_box, None, &pal);
    let hint;
    let message = if gifts {
        &state.streamer.message
    } else {
        &state.status_message
    };
    let status = if message.is_empty() {
        hint = tr(if state.tab == CheatTab::Streamer {
            "VERA:StreamLimit"
        } else {
            "VERA:CheatHint"
        });
        &hint
    } else {
        message
    };
    view.text_at(
        font,
        status_box.inset(6.0 * s, 1.0 * s),
        status,
        RA2_GOLD,
        false,
    );
    if gifts {
        return;
    }
    draw_button(
        view,
        font,
        layout.reset_btn,
        &tr("VERA:CheatReset"),
        HitTarget::Button(PanelButton::ResetAll),
        state,
        &pal,
        ButtonTone::Danger,
    );
}

fn draw_general_tab(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    layout: &PanelLayout,
    font: &BitFont,
    pal: &ConsolePalette,
) {
    view.group_box(
        font,
        layout.money_group,
        layout.money_group_header,
        &tr("VERA:CheatCredits"),
        pal,
    );
    draw_text_field(
        view,
        font,
        layout.money_field,
        &state.money_input,
        "50000",
        TextFieldId::MoneyAmount,
        state,
        pal,
    );
    draw_button(
        view,
        font,
        layout.money_add_btn,
        &tr("VERA:CheatAdd"),
        HitTarget::Button(PanelButton::MoneyAdd),
        state,
        pal,
        ButtonTone::Primary,
    );
    draw_button(
        view,
        font,
        layout.money_set_btn,
        &tr("VERA:CheatSet"),
        HitTarget::Button(PanelButton::MoneySet),
        state,
        pal,
        ButtonTone::Normal,
    );
    draw_button(
        view,
        font,
        layout.money_50k_btn,
        &tr("VERA:CheatAdd50k"),
        HitTarget::Button(PanelButton::MoneyQuick50k),
        state,
        pal,
        ButtonTone::Normal,
    );
    draw_button(
        view,
        font,
        layout.money_500k_btn,
        &tr("VERA:CheatAdd500k"),
        HitTarget::Button(PanelButton::MoneyQuick500k),
        state,
        pal,
        ButtonTone::Normal,
    );

    view.group_box(
        font,
        layout.toggles_group,
        layout.toggles_group_header,
        &tr("VERA:CheatToggles"),
        pal,
    );
    for &(toggle, rect) in &layout.general_toggles {
        draw_toggle_card(view, font, rect, toggle, state, pal);
    }

    if !crate::app::cheat_rpc::SUPPORTED {
        return;
    }
    view.group_box(
        font,
        layout.rpc_group,
        layout.rpc_group_header,
        "JSON-RPC",
        pal,
    );
    let running = state.snapshot.rpc_endpoint.is_some();
    draw_button(
        view,
        font,
        layout.rpc_toggle_btn,
        &tr(if running { "VERA:CheatRpcStop" } else { "VERA:CheatRpcStart" }),
        HitTarget::Button(PanelButton::ToggleRpc),
        state,
        pal,
        if running {
            ButtonTone::Primary
        } else {
            ButtonTone::Normal
        },
    );
    if let Some(endpoint) = state.snapshot.rpc_endpoint {
        draw_button(
            view,
            font,
            layout.rpc_copy_btn,
            &tr("VERA:CheatRpcCopy"),
            HitTarget::Button(PanelButton::CopyRpcToken),
            state,
            pal,
            ButtonTone::Normal,
        );
        view.text_at(font, layout.rpc_endpoint_text, &endpoint.to_string(), RA2_GOLD, false);
    }
}

fn draw_combat_tab(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    layout: &PanelLayout,
    font: &BitFont,
    pal: &ConsolePalette,
) {
    view.group_box(
        font,
        layout.damage_group,
        layout.damage_group_header,
        &tr("VERA:CheatDamage"),
        pal,
    );
    draw_button(
        view,
        font,
        layout.damage_minus_btn,
        "-",
        HitTarget::Button(PanelButton::DamageMinus),
        state,
        pal,
        ButtonTone::Normal,
    );
    draw_text_field(
        view,
        font,
        layout.damage_field,
        &state.damage_input,
        "1",
        TextFieldId::DamageScale,
        state,
        pal,
    );
    draw_button(
        view,
        font,
        layout.damage_plus_btn,
        "+",
        HitTarget::Button(PanelButton::DamagePlus),
        state,
        pal,
        ButtonTone::Normal,
    );
    draw_toggle_card(
        view,
        font,
        layout.combat_godmode_toggle,
        CheatToggle::Invincible,
        state,
        pal,
    );
    for &(preset, rect) in &layout.damage_presets {
        let active = state.snapshot.flags.damage_scale.max(1) == preset;
        draw_button(
            view,
            font,
            rect,
            &format!("{preset}x"),
            HitTarget::Button(PanelButton::DamagePreset(preset)),
            state,
            pal,
            if active {
                ButtonTone::Primary
            } else {
                ButtonTone::Normal
            },
        );
    }

    view.group_box(
        font,
        layout.actions_group,
        layout.actions_group_header,
        &tr("VERA:CheatActions"),
        pal,
    );
    let selected_label = if state.snapshot.selected_units > 0 {
        tr_fill(
            "VERA:CheatSelectedCount",
            &[("count", &state.snapshot.selected_units)],
        )
    } else {
        tr("VERA:CheatSelected")
    };
    let buttons = [
        (
            layout.heal_all_btn,
            tr("VERA:CheatHeal"),
            PanelButton::HealAll,
            ButtonTone::Primary,
        ),
        (
            layout.superweapons_btn,
            tr("VERA:CheatChargeAll"),
            PanelButton::SuperweaponsReady,
            ButtonTone::Normal,
        ),
        (
            layout.veteran_all_btn,
            tr("VERA:CheatElite"),
            PanelButton::VeteranAll,
            ButtonTone::Normal,
        ),
        (
            layout.promote_selected_btn,
            selected_label,
            PanelButton::PromoteSelected,
            ButtonTone::Normal,
        ),
        (
            layout.reveal_once_btn,
            tr("VERA:CheatRevealOnce"),
            PanelButton::RevealOnce,
            ButtonTone::Normal,
        ),
    ];
    for (rect, label, btn, tone) in buttons {
        draw_button(
            view,
            font,
            rect,
            &label,
            HitTarget::Button(btn),
            state,
            pal,
            tone,
        );
    }
    draw_toggle_card(
        view,
        font,
        layout.combat_godmode_card,
        CheatToggle::Invincible,
        state,
        pal,
    );
}

fn draw_superweapons_tab(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    layout: &PanelLayout,
    font: &BitFont,
    pal: &ConsolePalette,
) {
    let s = layout.scale;
    view.group_box(
        font,
        layout.super_controls_group,
        layout.super_controls_header,
        &tr("VERA:CheatSuperControls"),
        pal,
    );
    draw_toggle_card(
        view,
        font,
        layout.super_instant_toggle,
        CheatToggle::InstantSuperweapons,
        state,
        pal,
    );
    draw_button(
        view,
        font,
        layout.super_charge_all_btn,
        &tr("VERA:CheatCharge"),
        HitTarget::Button(PanelButton::SuperweaponsReady),
        state,
        pal,
        ButtonTone::Normal,
    );
    draw_button(
        view,
        font,
        layout.super_grant_all_btn,
        &tr("VERA:CheatGrantAll"),
        HitTarget::Button(PanelButton::SuperGrantAll),
        state,
        pal,
        ButtonTone::Primary,
    );
    draw_button(
        view,
        font,
        layout.super_clear_btn,
        &tr("VERA:CheatClear"),
        HitTarget::Button(PanelButton::SuperClearGranted),
        state,
        pal,
        ButtonTone::Danger,
    );

    // Search input + Clear button.
    draw_text_field(
        view,
        font,
        layout.super_search_field,
        &state.super_search,
        &tr("VERA:CheatSuperSearch"),
        TextFieldId::SuperSearch,
        state,
        pal,
    );
    draw_button(
        view,
        font,
        layout.super_search_clear_btn,
        &tr("VERA:CheatClear"),
        HitTarget::Button(PanelButton::SuperSearchClear),
        state,
        pal,
        ButtonTone::Normal,
    );

    // Sunken CRT Arsenal list + interactive RA2 scrollbar.
    view.sunken_crt(layout.super_list_box, None, pal);
    let total = state.filtered_super_indices.len();
    if total == 0 {
        let empty_msg = if state.super_catalog.is_empty() {
            "VERA:CheatNoSupers"
        } else {
            "VERA:CheatNoMatchingSupers"
        };
        view.text_at(
            font,
            layout.super_list_box.inset(10.0 * s, 8.0 * s),
            &tr(empty_msg),
            TEXT_MUTED,
            false,
        );
    } else {
        for (slot, &row_rect) in layout.super_rows.iter().enumerate() {
            let idx = state.super_scroll + slot;
            let Some(&catalog_idx) = state.filtered_super_indices.get(idx) else {
                break;
            };
            let entry = &state.super_catalog[catalog_idx];
            let selected = state
                .selected_super_id
                .as_deref()
                .is_some_and(|id| id.eq_ignore_ascii_case(&entry.id));
            let hovered = state.hovered == Some(HitTarget::Button(PanelButton::SuperRow(slot)));
            if selected {
                view.fill(row_rect, pal.row_selected);
                view.fill(
                    PanelRect::new(row_rect.x, row_rect.y, 3.0 * s, row_rect.h),
                    RA2_YELLOW,
                );
            } else if hovered {
                view.fill(row_rect, pal.row_hover);
            }

            let status = state.super_status(&entry.id);
            let trainer_granted = status.is_some_and(|st| st.trainer_granted);
            let pill_w = 54.0 * s;
            let pill_h = (row_rect.h - 6.0 * s).max(14.0 * s);
            let pill = PanelRect::new(
                row_rect.right() - pill_w - 5.0 * s,
                row_rect.y + (row_rect.h - pill_h) * 0.5,
                pill_w,
                pill_h,
            );
            let badge_w = if trainer_granted { 26.0 * s } else { 0.0 };
            let label_rect = PanelRect::new(
                row_rect.x + 8.0 * s,
                row_rect.y,
                (pill.x - row_rect.x - badge_w - 14.0 * s).max(20.0),
                row_rect.h,
            );
            view.text_at(
                font,
                label_rect,
                &entry.display_name,
                if selected { RA2_YELLOW } else { TEXT_BRIGHT },
                false,
            );
            if trainer_granted {
                let badge_rect = PanelRect::new(
                    pill.x - badge_w - 4.0 * s,
                    row_rect.y,
                    badge_w,
                    row_rect.h,
                );
                view.text_at(font, badge_rect, "[+]", RA2_GOLD, true);
            }

            match status {
                Some(st) if st.active && st.suspended => {
                    view.fill(pill, BANNER_BG);
                    view.outline(pill, BANNER_TRIM, 1.0);
                    view.text_at(font, pill, &tr("VERA:CheatHeld"), BANNER_TRIM, true);
                }
                Some(st) if st.active && st.ready => {
                    view.fill(pill, PRIMARY_BG);
                    view.outline(pill, LED_ON, 1.0);
                    view.text_at(font, pill, &tr("VERA:CheatReady"), LED_ON, true);
                }
                Some(st) if st.active => {
                    view.fill(pill, LED_OFF_BG);
                    view.outline(pill, pal.bevel_lo, 1.0);
                    let pct = format!("{}%", st.progress_pct);
                    view.text_at(font, pill, &pct, RA2_GOLD, true);
                }
                _ => {
                    view.text_at(font, pill, "--", TEXT_MUTED, true);
                }
            }
        }
    }

    // RA2 scrollbar: ^ button, sunken track + metallic thumb, v button.
    draw_button(
        view,
        font,
        layout.super_scroll_up_btn,
        "^",
        HitTarget::Button(PanelButton::SuperScrollUp),
        state,
        pal,
        ButtonTone::Normal,
    );
    draw_button(
        view,
        font,
        layout.super_scroll_down_btn,
        "v",
        HitTarget::Button(PanelButton::SuperScrollDown),
        state,
        pal,
        ButtonTone::Normal,
    );
    view.sunken_crt(layout.super_scroll_track, None, pal);
    if total > SUPER_VISIBLE_ROWS {
        let track = layout.super_scroll_track.inset(s, s);
        let frac = (SUPER_VISIBLE_ROWS as f32 / total as f32).clamp(0.14, 1.0);
        let thumb_h = (track.h * frac).max(16.0 * s).min(track.h);
        let max_scroll = total.saturating_sub(SUPER_VISIBLE_ROWS).max(1);
        let scroll_frac = (state.super_scroll as f32 / max_scroll as f32).clamp(0.0, 1.0);
        let thumb_y = track.y + (track.h - thumb_h) * scroll_frac;
        let thumb = PanelRect::new(track.x, thumb_y, track.w, thumb_h);
        let thumb_active = state.hovered == Some(HitTarget::Button(PanelButton::SuperScrollTrack))
            || state.pressed == Some(HitTarget::Button(PanelButton::SuperScrollTrack));
        view.bevel_plate(
            thumb,
            if thumb_active { pal.btn_hover } else { pal.btn_bg },
            Some(pal.btn_sheen),
            pal.bevel_hi,
            pal.bevel_lo,
            false,
        );
    }

    // Bottom launch action bar: FIRE, + SIDEBAR, REMOVE.
    let selected_entry = state.resolved_super_entry();
    let selected_status = selected_entry.and_then(|e| state.super_status(&e.id));
    let fire_label = match selected_entry {
        Some(entry) => tr_fill("VERA:CheatFireNamed", &[("name", &entry.display_name)]),
        None => tr("VERA:CheatFire"),
    };
    let grant_label = match selected_status {
        Some(st) if st.active && st.ready && !st.suspended => "VERA:CheatOnSidebar",
        Some(st) if st.active => "VERA:CheatReadyNow",
        _ => "VERA:CheatSidebar",
    };
    let revoke_tone = if selected_status.is_some_and(|st| st.trainer_granted) {
        ButtonTone::Danger
    } else {
        ButtonTone::Normal
    };
    draw_button(
        view,
        font,
        layout.super_fire_btn,
        &fire_label,
        HitTarget::Button(PanelButton::SuperFireSelected),
        state,
        pal,
        ButtonTone::Primary,
    );
    draw_button(
        view,
        font,
        layout.super_grant_btn,
        &tr(grant_label),
        HitTarget::Button(PanelButton::SuperGrantSelected),
        state,
        pal,
        ButtonTone::Normal,
    );
    draw_button(
        view,
        font,
        layout.super_revoke_btn,
        &tr("VERA:CheatRemove"),
        HitTarget::Button(PanelButton::SuperRevokeSelected),
        state,
        pal,
        revoke_tone,
    );
}

fn draw_spawn_tab(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    layout: &PanelLayout,
    font: &BitFont,
    pal: &ConsolePalette,
) {
    let s = layout.scale;
    // Search input + Clear button.
    draw_text_field(
        view,
        font,
        layout.spawn_search_field,
        &state.spawn_search,
        &tr("VERA:CheatUnitSearch"),
        TextFieldId::SpawnSearch,
        state,
        pal,
    );
    draw_button(
        view,
        font,
        layout.spawn_search_clear_btn,
        &tr("VERA:CheatClear"),
        HitTarget::Button(PanelButton::SpawnSearchClear),
        state,
        pal,
        ButtonTone::Normal,
    );

    // Category filter buttons.
    for &(filter, rect) in &layout.spawn_filters {
        let active = state.spawn_filter == filter;
        draw_button(
            view,
            font,
            rect,
            &filter.label(),
            HitTarget::Button(PanelButton::SpawnFilter(filter)),
            state,
            pal,
            if active {
                ButtonTone::Primary
            } else {
                ButtonTone::Normal
            },
        );
    }

    // Sunken unit list box + interactive RA2 scrollbar.
    view.sunken_crt(layout.spawn_list_box, None, pal);
    let total = state.filtered_indices.len();
    if total == 0 {
        view.text_at(
            font,
            layout.spawn_list_box.inset(10.0 * s, 8.0 * s),
            &tr("VERA:CheatNoUnits"),
            TEXT_MUTED,
            false,
        );
    } else {
        for (slot, &row_rect) in layout.spawn_rows.iter().enumerate() {
            let idx = state.spawn_scroll + slot;
            let Some(&catalog_idx) = state.filtered_indices.get(idx) else {
                break;
            };
            let entry = &state.catalog[catalog_idx];
            let selected = state
                .selected_spawn_id
                .as_deref()
                .is_some_and(|id| id.eq_ignore_ascii_case(&entry.id));
            let hovered = state.hovered == Some(HitTarget::Button(PanelButton::SpawnRow(slot)));
            if selected {
                view.fill(row_rect, pal.row_selected);
                view.fill(
                    PanelRect::new(row_rect.x, row_rect.y, 3.0 * s, row_rect.h),
                    RA2_YELLOW,
                );
            } else if hovered {
                view.fill(row_rect, pal.row_hover);
            }
            let tag_w = 42.0 * s;
            let label_rect = PanelRect::new(
                row_rect.x + 8.0 * s,
                row_rect.y,
                (row_rect.w - tag_w - 10.0 * s).max(20.0),
                row_rect.h,
            );
            let tag_rect = PanelRect::new(row_rect.right() - tag_w - 4.0 * s, row_rect.y, tag_w, row_rect.h);
            let text = if entry.display_name.eq_ignore_ascii_case(&entry.id) {
                entry.id.clone()
            } else {
                format!("{}  -  {}", entry.id, entry.display_name)
            };
            view.text_at(
                font,
                label_rect,
                &text,
                if selected { RA2_YELLOW } else { TEXT_BRIGHT },
                false,
            );
            view.text_at(
                font,
                tag_rect,
                &format!("[{}]", entry.category.short_tag()),
                if selected { RA2_GOLD } else { TEXT_MUTED },
                true,
            );
        }
    }

    // RA2 scrollbar: ▲ button, sunken track + metallic thumb, ▼ button.
    draw_button(
        view,
        font,
        layout.spawn_scroll_up_btn,
        "^",
        HitTarget::Button(PanelButton::SpawnScrollUp),
        state,
        pal,
        ButtonTone::Normal,
    );
    draw_button(
        view,
        font,
        layout.spawn_scroll_down_btn,
        "v",
        HitTarget::Button(PanelButton::SpawnScrollDown),
        state,
        pal,
        ButtonTone::Normal,
    );
    view.sunken_crt(layout.spawn_scroll_track, None, pal);
    if total > SPAWN_VISIBLE_ROWS {
        let track = layout.spawn_scroll_track.inset(s, s);
        let frac = (SPAWN_VISIBLE_ROWS as f32 / total as f32).clamp(0.14, 1.0);
        let thumb_h = (track.h * frac).max(16.0 * s).min(track.h);
        let max_scroll = total.saturating_sub(SPAWN_VISIBLE_ROWS).max(1);
        let scroll_frac = (state.spawn_scroll as f32 / max_scroll as f32).clamp(0.0, 1.0);
        let thumb_y = track.y + (track.h - thumb_h) * scroll_frac;
        let thumb = PanelRect::new(track.x, thumb_y, track.w, thumb_h);
        let thumb_active = state.hovered == Some(HitTarget::Button(PanelButton::SpawnScrollTrack))
            || state.pressed == Some(HitTarget::Button(PanelButton::SpawnScrollTrack));
        view.bevel_plate(
            thumb,
            if thumb_active { pal.btn_hover } else { pal.btn_bg },
            Some(pal.btn_sheen),
            pal.bevel_hi,
            pal.bevel_lo,
            false,
        );
    }

    // Give-to (Owner) selector row with house colour swatch.
    view.text_at(
        font,
        layout.spawn_owner_label,
        &tr("VERA:CheatGiveTo"),
        pal.section_text,
        false,
    );
    draw_button(
        view,
        font,
        layout.spawn_owner_prev_btn,
        "<",
        HitTarget::Button(PanelButton::SpawnOwnerPrev),
        state,
        pal,
        ButtonTone::Normal,
    );
    draw_owner_pill(view, font, layout.spawn_owner_pill, state, pal);
    draw_button(
        view,
        font,
        layout.spawn_owner_next_btn,
        ">",
        HitTarget::Button(PanelButton::SpawnOwnerNext),
        state,
        pal,
        ButtonTone::Normal,
    );
    let is_me = state.active_spawn_owner().is_none_or(|h| h.is_local);
    draw_button(
        view,
        font,
        layout.spawn_owner_me_btn,
        &tr("VERA:CheatMe"),
        HitTarget::Button(PanelButton::SpawnOwnerResetMe),
        state,
        pal,
        if is_me {
            ButtonTone::Primary
        } else {
            ButtonTone::Normal
        },
    );

    // Count input + 1..=2000 quick presets.
    view.text_at(
        font,
        layout.spawn_count_label,
        &tr("VERA:CheatCount"),
        pal.section_text,
        false,
    );
    draw_text_field(
        view,
        font,
        layout.spawn_count_field,
        &state.spawn_count_input,
        "10",
        TextFieldId::SpawnCount,
        state,
        pal,
    );
    let current_count = state.parsed_spawn_count();
    for &(preset, rect) in &layout.spawn_count_presets {
        draw_button(
            view,
            font,
            rect,
            &preset.to_string(),
            HitTarget::Button(PanelButton::SpawnCountPreset(preset)),
            state,
            pal,
            if current_count == preset {
                ButtonTone::Primary
            } else {
                ButtonTone::Normal
            },
        );
    }

    // Primary launch buttons.
    let resolved_id = state.resolved_spawn_id().unwrap_or("...");
    let owner = state.active_spawn_owner().filter(|owner| !owner.is_local);
    let click_label = super::spawn_label(
        current_count,
        resolved_id,
        owner.map(|o| o.display_name.as_str()),
    );
    draw_button(
        view,
        font,
        layout.spawn_click_map_btn,
        &click_label,
        HitTarget::Button(PanelButton::SpawnClickMap),
        state,
        pal,
        ButtonTone::Primary,
    );
    draw_button(
        view,
        font,
        layout.spawn_at_base_btn,
        &tr("VERA:CheatBase"),
        HitTarget::Button(PanelButton::SpawnAtBase),
        state,
        pal,
        ButtonTone::Normal,
    );
}

fn draw_ai_tab(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    layout: &PanelLayout,
    font: &BitFont,
    pal: &ConsolePalette,
) {
    let s = layout.scale;
    let total = state.snapshot.ai_computers.len();
    // The header carries the total: a list cut at AI_VISIBLE_ROWS still tells
    // the player how many computers the match has.
    let header = tr_fill("VERA:CheatComputers", &[("count", &total)]);
    view.group_box(font, layout.ai_group, layout.ai_group_header, &header, pal);

    if total == 0 {
        view.text_at(
            font,
            layout.ai_rows[0],
            &tr("VERA:CheatNoComputers"),
            TEXT_MUTED,
            false,
        );
        return;
    }

    for (slot, &name_rect) in layout.ai_rows.iter().enumerate() {
        let Some(entry) = state.snapshot.ai_computers.get(slot) else {
            break;
        };
        view.sunken_crt(name_rect, None, pal);

        let swatch_size = 12.0 * s;
        let swatch = PanelRect::new(
            name_rect.x + 6.0 * s,
            name_rect.y + (name_rect.h - swatch_size) * 0.5,
            swatch_size,
            swatch_size,
        );
        view.fill(
            swatch,
            Rgba(
                entry.color_rgb[0],
                entry.color_rgb[1],
                entry.color_rgb[2],
                255,
            ),
        );
        view.outline(swatch, BLACK_SEAM, 1.0);

        // Spell the current difficulty out on the right of the name bar; with the
        // highlighted button it stays readable without comparing three button tones.
        let tag_w = 52.0 * s;
        let tag = PanelRect::new(
            name_rect.right() - tag_w - 5.0 * s,
            name_rect.y,
            tag_w,
            name_rect.h,
        );
        let label_rect = PanelRect::new(
            swatch.right() + 7.0 * s,
            name_rect.y,
            (tag.x - swatch.right() - 12.0 * s).max(1.0),
            name_rect.h,
        );
        view.text_at(font, label_rect, &entry.display_name, TEXT_BRIGHT, false);
        view.text_at(
            font,
            tag,
            &ai_difficulty_label(entry.difficulty),
            RA2_GOLD,
            true,
        );

        for (index, &btn_rect) in layout.ai_difficulty_btns[slot].iter().enumerate() {
            let difficulty = AI_DIFFICULTY_ORDER[index];
            draw_button(
                view,
                font,
                btn_rect,
                &ai_difficulty_label(difficulty),
                HitTarget::Button(PanelButton::AiDifficulty(slot, difficulty)),
                state,
                pal,
                if entry.difficulty == difficulty {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Normal
                },
            );
        }
    }
}

fn draw_owner_pill(
    view: &mut CheatPanelView,
    font: &BitFont,
    rect: PanelRect,
    state: &CheatPanelData,
    pal: &ConsolePalette,
) {
    let s = view.scale;
    let target = HitTarget::Button(PanelButton::SpawnOwnerNext);
    let hovered = state.hovered == Some(target);
    view.sunken_crt(rect, hovered.then_some(RA2_YELLOW), pal);
    let fallback;
    let (label, swatch_rgb, is_other) = match state.active_spawn_owner() {
        Some(entry) => (
            entry.display_name.as_str(),
            entry.color_rgb,
            !entry.is_local,
        ),
        None => {
            fallback = tr("VERA:CheatLocal");
            (fallback.as_str(), [255, 224, 72], false)
        }
    };
    let swatch_size = 13.0 * s;
    let swatch = PanelRect::new(
        rect.x + 6.0 * s,
        rect.y + (rect.h - swatch_size) * 0.5,
        swatch_size,
        swatch_size,
    );
    view.fill(swatch, Rgba(swatch_rgb[0], swatch_rgb[1], swatch_rgb[2], 255));
    view.outline(swatch, BLACK_SEAM, 1.0);
    let text_rect = PanelRect::new(
        swatch.right() + 7.0 * s,
        rect.y,
        (rect.right() - swatch.right() - 10.0 * s).max(1.0),
        rect.h,
    );
    let text_color = if is_other {
        Rgba(
            swatch_rgb[0].saturating_add(50),
            swatch_rgb[1].saturating_add(50),
            swatch_rgb[2].saturating_add(50),
            255,
        )
    } else {
        RA2_YELLOW
    };
    view.text_at(font, text_rect, label, text_color, false);
}

#[derive(Clone, Copy)]
enum ButtonTone {
    Normal,
    Primary,
    Danger,
}

fn draw_button(
    view: &mut CheatPanelView,
    font: &BitFont,
    rect: PanelRect,
    label: &str,
    target: HitTarget,
    state: &CheatPanelData,
    pal: &ConsolePalette,
    tone: ButtonTone,
) {
    let s = view.scale;
    let hovered = state.hovered == Some(target);
    let pressed = state.pressed == Some(target);
    let (bg, hi, lo, text_color) = match tone {
        ButtonTone::Normal => (
            if pressed {
                pal.btn_pressed
            } else if hovered {
                pal.btn_hover
            } else {
                pal.btn_bg
            },
            if hovered { RA2_YELLOW } else { pal.btn_hi },
            pal.btn_lo,
            if hovered { RA2_YELLOW } else { TEXT_BRIGHT },
        ),
        ButtonTone::Primary => (
            if pressed {
                PRIMARY_PRESSED
            } else if hovered {
                PRIMARY_HOVER
            } else {
                PRIMARY_BG
            },
            if hovered { RA2_YELLOW } else { PRIMARY_HI },
            PRIMARY_LO,
            RA2_YELLOW,
        ),
        ButtonTone::Danger => (
            if pressed {
                DANGER_PRESSED
            } else if hovered {
                DANGER_HOVER
            } else {
                DANGER_BG
            },
            if hovered { RA2_YELLOW } else { DANGER_HI },
            DANGER_LO,
            if hovered { RA2_YELLOW } else { TEXT_BRIGHT },
        ),
    };
    view.bevel_plate(rect, bg, Some(pal.btn_sheen), hi, lo, pressed);
    let shift = if pressed { s } else { 0.0 };
    let text_rect = PanelRect::new(
        rect.x + 4.0 * s + shift,
        rect.y + s + shift,
        (rect.w - 8.0 * s).max(1.0),
        (rect.h - 2.0 * s).max(1.0),
    );
    view.text_at(font, text_rect, label, text_color, true);
}

fn draw_toggle_card(
    view: &mut CheatPanelView,
    font: &BitFont,
    rect: PanelRect,
    toggle: CheatToggle,
    state: &CheatPanelData,
    pal: &ConsolePalette,
) {
    let s = view.scale;
    let target = HitTarget::Toggle(toggle);
    let hovered = state.hovered == Some(target);
    let pressed = state.pressed == Some(target);
    let checked = toggle.is_set(&state.snapshot.flags);
    let bg = if pressed {
        pal.btn_pressed
    } else if checked {
        if hovered { PRIMARY_HOVER } else { LED_ON_BG }
    } else if hovered {
        pal.btn_hover
    } else {
        pal.btn_bg
    };
    let hi = if hovered {
        RA2_YELLOW
    } else if checked {
        PRIMARY_HI
    } else {
        pal.btn_hi
    };
    let lo = if checked { PRIMARY_LO } else { pal.btn_lo };
    view.bevel_plate(rect, bg, Some(pal.btn_sheen), hi, lo, pressed);

    // Vertical glowing LED status strip on the left.
    let led_w = 5.0 * s;
    let led = PanelRect::new(rect.x + 4.0 * s, rect.y + 4.0 * s, led_w, (rect.h - 8.0 * s).max(4.0));
    view.fill(led, if checked { LED_ON } else { LED_OFF });
    view.outline(led, BLACK_SEAM, 1.0);

    // Explicit ON/OFF badge on the right.
    let pill_w = 34.0 * s;
    let pill_h = (rect.h - 10.0 * s).max(14.0 * s);
    let pill = PanelRect::new(
        rect.right() - pill_w - 6.0 * s,
        rect.y + (rect.h - pill_h) * 0.5,
        pill_w,
        pill_h,
    );
    view.fill(pill, if checked { PRIMARY_BG } else { LED_OFF_BG });
    view.outline(pill, if checked { LED_ON } else { pal.bevel_lo }, 1.0);
    view.text_at(
        font,
        pill,
        &tr(if checked {
            "VERA:CheatOn"
        } else {
            "VERA:CheatOff"
        }),
        if checked { LED_ON } else { TEXT_MUTED },
        true,
    );

    let shift = if pressed { s } else { 0.0 };
    let label_rect = PanelRect::new(
        led.right() + 7.0 * s + shift,
        rect.y + shift,
        (pill.x - led.right() - 11.0 * s).max(1.0),
        rect.h,
    );
    view.text_at(
        font,
        label_rect,
        &toggle.label(),
        if checked { RA2_YELLOW } else { TEXT_BRIGHT },
        false,
    );
}

fn draw_text_field(
    view: &mut CheatPanelView,
    font: &BitFont,
    rect: PanelRect,
    value: &str,
    placeholder: &str,
    id: TextFieldId,
    state: &CheatPanelData,
    pal: &ConsolePalette,
) {
    let s = view.scale;
    let focused = state.focused_field == Some(id);
    let hovered = state.hovered == Some(HitTarget::TextField(id));
    let border = if focused {
        Some(RA2_YELLOW)
    } else if hovered {
        Some(pal.bevel_hi)
    } else {
        None
    };
    view.sunken_crt(rect, border, pal);
    let inner = rect.inset(6.0 * s, 1.0 * s);
    if value.is_empty() && !focused {
        view.text_at(font, inner, placeholder, TEXT_MUTED, false);
    } else if focused {
        let shown = format!("{value}|");
        view.text_at(font, inner, &shown, RA2_YELLOW, false);
    } else {
        view.text_at(font, inner, value, TEXT_BRIGHT, false);
    }
}

fn whole(rect: PanelRect) -> Rect {
    let left = rect.x.floor() as i32;
    let top = rect.y.floor() as i32;
    Rect::new(
        left,
        top,
        ((rect.x + rect.w).ceil() as i32)
            .saturating_sub(left)
            .max(1),
        ((rect.y + rect.h).ceil() as i32)
            .saturating_sub(top)
            .max(1),
    )
}

fn format_credits(amount: i32) -> String {
    let negative = amount < 0;
    let digits = amount.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if negative {
        out.push('-');
    }
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
