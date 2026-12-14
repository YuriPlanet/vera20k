//! Presentation & render builder for the in-game host spectator offer card and
//! active-spectators control HUD (`Layer::Presentation`).

use crate::app::presentation::picture_hud::covering;
use crate::app::presentation::text_hud::TextHud;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::ui::sidebar::Rect;
use crate::ui::watcher_offer::{
    WatcherOfferHit, WatcherOfferLayout, WatcherOfferState, compute_layout,
};

const DEPTH_PANEL: f32 = 0.04;
const DEPTH_BUTTON: f32 = 0.035;
const DEPTH_BORDER: f32 = 0.03;
const DEPTH_TEXT: f32 = 0.025;

#[derive(Default)]
pub struct WatcherOfferHud {
    state: WatcherOfferState,
    layout: WatcherOfferLayout,
    hud: TextHud,
}

impl WatcherOfferHud {
    pub fn reset(&mut self) {
        self.state.reset();
        self.layout = WatcherOfferLayout::default();
    }

    pub fn match_id(&self) -> Option<&str> {
        self.state.match_id()
    }

    pub fn is_active(&self) -> bool {
        !self.state.is_empty()
    }

    pub fn on_watcher_joined(&mut self, match_id: &str, name: String, now_ms: u64) {
        self.state.on_watcher_joined(match_id, name, now_ms);
    }

    pub fn on_watcher_left(&mut self, match_id: &str, name: &str) {
        self.state.on_watcher_left(match_id, name);
    }

    pub fn remove_watcher(&mut self, name: &str) {
        self.state.remove_watcher(name);
    }

    pub fn dismiss_watcher(&mut self, name: &str) {
        self.state.dismiss_watcher(name);
    }

    pub fn toggle_panel(&mut self) {
        self.state.toggle_panel();
    }

    pub fn contains_point(&self, x: f32, y: f32) -> bool {
        self.layout.contains_point(x, y)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<WatcherOfferHit> {
        self.layout.hit_test(x, y)
    }
}

#[derive(Default)]
pub struct WatcherOfferInstances {
    pub fill: Vec<SpriteInstance>,
    pub text: Vec<SpriteInstance>,
}

pub(crate) struct WatcherOfferBuildParams<'a> {
    pub(crate) active: bool,
    pub(crate) viewport_w: f32,
    pub(crate) viewport_h: f32,
    pub(crate) sidebar_left_x: f32,
    pub(crate) tactical_top_y: f32,
    pub(crate) ui_scale: f32,
    pub(crate) now_ms: u64,
    pub(crate) cursor: (f32, f32),
    pub(crate) camera: [f32; 2],
    pub(crate) font: &'a BitFont,
}

fn draw_box(
    hud: &mut TextHud,
    rect: Rect,
    camera: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    depth: f32,
) {
    let rgba = vera20k_gui::Rgba(
        (color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    );
    hud.fill_tinted(
        covering(rect.x, rect.y, rect.w, rect.h),
        [rect.x + camera[0], rect.y + camera[1]],
        [rect.w, rect.h],
        rgba,
        depth,
        Some(color),
    );
}

fn draw_border(
    hud: &mut TextHud,
    rect: Rect,
    camera: [f32; 2],
    color: [f32; 3],
    thickness: f32,
    depth: f32,
) {
    for edge in [
        Rect {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: thickness,
        },
        Rect {
            x: rect.x,
            y: rect.y + rect.h - thickness,
            w: rect.w,
            h: thickness,
        },
        Rect {
            x: rect.x,
            y: rect.y,
            w: thickness,
            h: rect.h,
        },
        Rect {
            x: rect.x + rect.w - thickness,
            y: rect.y,
            w: thickness,
            h: rect.h,
        },
    ] {
        draw_box(hud, edge, camera, color, 1.0, depth);
    }
}

fn draw_centered_text(
    hud: &mut TextHud,
    font: &BitFont,
    rect: Rect,
    camera: [f32; 2],
    text: &str,
    color: [f32; 3],
) {
    let max_w = (rect.w - 4.0).max(6.0) as u32;
    let fit = font.fit_line(text, max_w);
    let tw = font.fitted(fit, |f| f.text_width(text)) as f32;
    let th = font.cell_height();
    let tx = (rect.x + ((rect.w - tw) * 0.5).max(0.0)).floor();
    let ty = (rect.y + ((rect.h - th) * 0.5).max(0.0)).floor();
    hud.fitted_text(
        covering(rect.x, rect.y, rect.w, rect.h),
        text,
        [tx + camera[0], ty + camera[1]],
        color,
        DEPTH_TEXT,
        fit,
    );
}

fn draw_left_text(
    hud: &mut TextHud,
    font: &BitFont,
    rect: Rect,
    camera: [f32; 2],
    text: &str,
    color: [f32; 3],
) {
    let max_w = (rect.w - 4.0).max(6.0) as u32;
    let fit = font.fit_line(text, max_w);
    let th = font.cell_height();
    let tx = (rect.x + 2.0).floor();
    let ty = (rect.y + ((rect.h - th) * 0.5).max(0.0)).floor();
    hud.fitted_text(
        covering(rect.x, rect.y, rect.w, rect.h),
        text,
        [tx + camera[0], ty + camera[1]],
        color,
        DEPTH_TEXT,
        fit,
    );
}

fn draw_button(
    hud: &mut TextHud,
    font: &BitFont,
    rect: Rect,
    camera: [f32; 2],
    cursor: (f32, f32),
    label: &str,
    bg: [f32; 3],
    hover_bg: [f32; 3],
    border: [f32; 3],
    text_color: [f32; 3],
) {
    let hovered = rect.contains(cursor.0, cursor.1);
    draw_box(
        hud,
        rect,
        camera,
        if hovered { hover_bg } else { bg },
        0.95,
        DEPTH_BUTTON,
    );
    draw_border(hud, rect, camera, border, 1.0, DEPTH_BORDER);
    draw_centered_text(hud, font, rect, camera, label, text_color);
}

pub(crate) fn build_instances(
    offer: &mut WatcherOfferHud,
    params: WatcherOfferBuildParams<'_>,
) -> WatcherOfferInstances {
    offer.state.tick(params.now_ms);
    offer.hud.begin();
    if !params.active || offer.state.is_empty() {
        offer.layout = WatcherOfferLayout::default();
        offer.hud.finish(params.font);
        return WatcherOfferInstances::default();
    }

    let layout = compute_layout(
        &offer.state,
        params.viewport_w,
        params.viewport_h,
        params.sidebar_left_x,
        params.tactical_top_y,
        params.ui_scale,
        params.now_ms,
    );
    offer.layout = layout;
    let layout = &offer.layout;
    let hud = &mut offer.hud;
    let camera = params.camera;
    let cursor = params.cursor;
    let font = params.font;

    let panel_bg = [0.06, 0.08, 0.12];
    let border_gold = [0.88, 0.72, 0.24];
    let text_light = [0.96, 0.96, 0.92];
    let text_gold = [1.0, 0.88, 0.42];

    let allow_bg = [0.16, 0.24, 0.20];
    let allow_hover = [0.22, 0.34, 0.28];
    let allow_border = [0.40, 0.72, 0.50];

    let kick_bg = [0.34, 0.22, 0.08];
    let kick_hover = [0.48, 0.32, 0.12];
    let kick_border = [0.92, 0.64, 0.20];

    let ban_bg = [0.36, 0.10, 0.10];
    let ban_hover = [0.52, 0.16, 0.16];
    let ban_border = [0.92, 0.32, 0.32];

    // Top-right clickable badge ("Spectators: N").
    let badge_label = crate::i18n::tr_fill(
        "VERA:WatchersBadge",
        &[("count", &layout.watcher_count.to_string())],
    );
    let badge_hovered = layout.badge_rect.contains(cursor.0, cursor.1);
    draw_box(
        hud,
        layout.badge_rect,
        camera,
        if badge_hovered {
            [0.12, 0.16, 0.24]
        } else {
            panel_bg
        },
        0.92,
        DEPTH_PANEL,
    );
    draw_border(
        hud,
        layout.badge_rect,
        camera,
        if badge_hovered || layout.toast.is_some() {
            text_gold
        } else {
            border_gold
        },
        1.0,
        DEPTH_BORDER,
    );
    draw_centered_text(hud, font, layout.badge_rect, camera, &badge_label, text_gold);

    let kick_label = crate::i18n::tr("VERA:WatcherKick");
    let ban_label = crate::i18n::tr("VERA:WatcherBan");

    if let Some(toast) = &layout.toast {
        draw_box(hud, layout.panel_rect, camera, panel_bg, 0.94, DEPTH_PANEL);
        draw_border(hud, layout.panel_rect, camera, border_gold, 1.0, DEPTH_BORDER);
        let title = crate::i18n::tr_fill("VERA:WatcherOfferTitle", &[("name", &toast.name)]);
        draw_left_text(hud, font, toast.header_rect, camera, &title, text_light);
        let allow_label = crate::i18n::tr("VERA:WatcherAllow");
        draw_button(
            hud,
            font,
            toast.allow_rect,
            camera,
            cursor,
            &allow_label,
            allow_bg,
            allow_hover,
            allow_border,
            text_light,
        );
        draw_button(
            hud,
            font,
            toast.kick_rect,
            camera,
            cursor,
            &kick_label,
            kick_bg,
            kick_hover,
            kick_border,
            text_light,
        );
        draw_button(
            hud,
            font,
            toast.ban_rect,
            camera,
            cursor,
            &ban_label,
            ban_bg,
            ban_hover,
            ban_border,
            text_light,
        );
    } else if !layout.rows.is_empty() {
        draw_box(hud, layout.panel_rect, camera, panel_bg, 0.94, DEPTH_PANEL);
        draw_border(hud, layout.panel_rect, camera, border_gold, 1.0, DEPTH_BORDER);
        for row in &layout.rows {
            draw_left_text(hud, font, row.name_rect, camera, &row.name, text_light);
            draw_button(
                hud,
                font,
                row.kick_rect,
                camera,
                cursor,
                &kick_label,
                kick_bg,
                kick_hover,
                kick_border,
                text_light,
            );
            draw_button(
                hud,
                font,
                row.ban_rect,
                camera,
                cursor,
                &ban_label,
                ban_bg,
                ban_hover,
                ban_border,
                text_light,
            );
        }
    }

    hud.finish(font);
    WatcherOfferInstances {
        fill: hud.boxes().copied().collect(),
        text: hud.glyphs().copied().collect(),
    }
}
