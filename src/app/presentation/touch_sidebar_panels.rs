//! The original sidebar's touch controls on Android (`input::touch_sidebar`):
//! the team buttons down the battlefield's left edge and a cameo's quantity
//! menu, drawn at the window's own pixels over the finished frame. Where they
//! are drawn is where the next touches find them.

use crate::app::input::cameo_menu::{self, ACTIONS, CameoMenuAction};
use crate::app::input::state::MatchInputState;
use crate::app::input::touch_sidebar::{self, ASSIGN_PRESS, TeamButton};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::render::batch::{BatchTexture, SpriteInstance};
use crate::render::bit_font::BitFont;
use crate::render::shell_text::ScissorRect;

/// The team buttons' instance buffers, then the menu's.
const TEAM_FILL: &str = "touch_sidebar_team_fill";
const TEAM_CAMEOS: &str = "touch_sidebar_team_cameos";
const TEAM_TEXT: &str = "touch_sidebar_team_text";
const MENU_FILL: &str = "touch_sidebar_menu_fill";
const MENU_TEXT: &str = "touch_sidebar_menu_text";

/// A group of buttons: filled rectangles, cameos over them, then shadowed
/// text, in window pixels.
#[derive(Default)]
struct Panel {
    fills: Vec<SpriteInstance>,
    cameos: Vec<SpriteInstance>,
    texts: Vec<(f32, f32, String, [f32; 3])>,
}

/// What the panels show besides the match's own parts, read by the frame.
pub(crate) struct Panels {
    /// The touch controls play (`touch_sidebar::Scene::playing`).
    pub(crate) playing: bool,
    /// Units are selected.
    pub(crate) selected: bool,
    /// The battlefield's left edge, in window pixels.
    pub(crate) battlefield_left: f32,
    /// `[VERA] ShiftQueue=`.
    pub(crate) shift_queue: bool,
}

/// Draw the touch controls over `destination`, the window's surface, and
/// keep where their buttons are for the next touches.
pub(crate) fn draw(
    panels: &Panels,
    renderer: &mut RendererState,
    input: &mut MatchInputState,
    presentation: &MatchPresentationState,
    sim_runtime: &SimHost,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    if !panels.playing {
        input.touch_sidebar.clear_drawn();
        return;
    }
    let (width, height) = (destination.width(), destination.height());
    // One unit is a pixel of a 480 pixel high screen.
    let unit = (height as f32 / 480.0).max(1.0);
    let scale = unit.round().max(1.0);
    let (teams, team_rects) = team_buttons(
        panels,
        renderer,
        input,
        presentation,
        sim_runtime,
        height as f32,
        unit,
        scale,
    );
    let (menu, rows) = quantity_menu(panels, renderer, input, height as f32, unit, scale);
    input.touch_sidebar.set_drawn(team_rects, rows);

    let font = &renderer.bit_font;
    let shadow = scale;
    let glyphs = |panel: &Panel| -> Vec<SpriteInstance> {
        let mut glyphs = Vec::new();
        for (x, y, text, rgb) in &panel.texts {
            glyphs.extend(font.build_text(
                text,
                x + shadow,
                y + shadow,
                scale,
                0.0,
                [0.0; 3],
                [0.0; 2],
            ));
            glyphs.extend(font.build_text(text, *x, *y, scale, 0.0, *rgb, [0.0; 2]));
        }
        glyphs
    };
    let team_text = glyphs(&teams);
    let menu_text = glyphs(&menu);
    let layers = [
        (TEAM_FILL, teams.fills),
        (TEAM_CAMEOS, teams.cameos),
        (TEAM_TEXT, team_text),
        (MENU_FILL, menu.fills),
        (MENU_TEXT, menu_text),
    ];
    if layers.iter().all(|(_, instances)| instances.is_empty()) {
        return;
    }
    for (key, instances) in &layers {
        if !instances.is_empty() {
            renderer
                .instance_pool
                .upload(&renderer.gpu, *key, instances);
        }
    }
    let renderer = &*renderer;
    let atlas = presentation
        .sidebar_cameo_atlas
        .as_ref()
        .map(|atlas| &atlas.texture);
    let texture = |key: &str| -> Option<&BatchTexture> {
        match key {
            TEAM_FILL | MENU_FILL => Some(renderer.status_screen_fill()),
            TEAM_CAMEOS => atlas,
            _ => Some(renderer.bit_font.atlas()),
        }
    };
    let window = ScissorRect {
        x: 0,
        y: 0,
        w: width,
        h: height,
    };
    let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
    let mut pass = renderer.window_ui.begin_pass(renderer, encoder, &view);
    for (key, instances) in &layers {
        if let (false, Some(texture), Some((buffer, _))) = (
            instances.is_empty(),
            texture(*key),
            renderer.instance_pool.get(*key),
        ) {
            pass.draw(texture, buffer, instances.len() as u32, window);
        }
    }
    // A screenshot leaves the controls out.
    let _ = pass.end();
}

/// The team buttons, one for each team with units, 1 to 9 then 0, and "+"
/// while units are selected and a team is empty, centred down the
/// battlefield's left edge; and where each is.
fn team_buttons(
    panels: &Panels,
    renderer: &RendererState,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    sim_runtime: &SimHost,
    height: f32,
    unit: f32,
    scale: f32,
) -> (Panel, Vec<(TeamButton, [f32; 4])>) {
    let mut panel = Panel::default();
    let mut rects = Vec::new();
    let observer = presentation
        .sidebar_projection
        .view()
        .is_none_or(|view| view.observer.is_some());
    if observer {
        return (panel, rects);
    }
    let font = &renderer.bit_font;
    let line = font.cell_height() * scale;
    let sizes = touch_sidebar::team_sizes(sim_runtime);
    let faces = touch_sidebar::team_faces(sim_runtime);
    let atlas = presentation.sidebar_cameo_atlas.as_ref();
    let held = input.touch_sidebar.held_team();
    let mut buttons: Vec<TeamButton> = (1..=9)
        .chain([0])
        .filter(|&n| sizes[n] > 0)
        .map(TeamButton::Team)
        .collect();
    if panels.selected && touch_sidebar::first_empty_team(&sizes).is_some() {
        buttons.push(TeamButton::New);
    }
    // A cameo's shape (60 x 48).
    let size = (40.0 * unit).round();
    let wide = (50.0 * unit).round();
    let gap = (4.0 * unit).round();
    let fit = ((height - 2.0 * gap) / (size + gap)).floor().max(0.0) as usize;
    buttons.truncate(fit);
    let total = buttons.len() as f32 * (size + gap) - gap;
    // Clear of a camera cutout or rounded corner at the screen's left
    // (`display_insets`, screen pixels, which the window fills on Android).
    let inset = crate::util::display_insets::get().left.max(0) as f32;
    let left = panels.battlefield_left.max(inset) + gap;
    let mut y = ((height - total) / 2.0).max(gap);
    for button in buttons {
        let rect = [left, y, wide, size];
        let pressed = held.is_some_and(|(b, _)| b == button);
        let rgba = if matches!(button, TeamButton::Team(_))
            && held.is_some_and(|(b, t)| b == button && t >= ASSIGN_PRESS)
        {
            [0.75, 0.55, 0.1, 0.85]
        } else if pressed {
            [0.25, 0.45, 0.6, 0.85]
        } else {
            [0.05, 0.1, 0.15, 0.6]
        };
        frame(&mut panel, rect, rgba, unit);
        let face = match button {
            TeamButton::Team(n) => faces[n]
                .as_deref()
                .and_then(|name| atlas.and_then(|atlas| atlas.cameo(name, false))),
            TeamButton::New => None,
        };
        if let Some(entry) = face {
            let edge = unit.round().max(1.0);
            let inner = [left + edge, y + edge, wide - 2.0 * edge, size - 2.0 * edge];
            let alpha = if pressed { 0.7 } else { 1.0 };
            panel.cameos.push(cameo_image(entry, inner, alpha));
        }
        let (label, count) = match button {
            TeamButton::Team(n) => (n.to_string(), Some(sizes[n])),
            TeamButton::New => ("+".to_string(), None),
        };
        let w = text_width(font, &label, scale);
        let (label_x, label_y) = if face.is_some() {
            // The number in the top left corner, over the picture.
            (left + 2.0 * unit, y + unit)
        } else if count.is_some() {
            (left + (wide - w) / 2.0, y + size * 0.42 - line / 2.0)
        } else {
            (left + (wide - w) / 2.0, y + (size - line) / 2.0)
        };
        panel.texts.push((label_x, label_y, label, [1.0; 3]));
        if let Some(count) = count {
            let text = count.to_string();
            let w = text_width(font, &text, scale);
            let x = if face.is_some() {
                left + wide - w - 2.0 * unit
            } else {
                left + (wide - w) / 2.0
            };
            panel
                .texts
                .push((x, y + size - line - unit, text, [0.7, 0.9, 0.7]));
        }
        rects.push((button, rect));
        y += size + gap;
    }
    (panel, rects)
}

/// The open quantity menu, left of its cameo, and where each row a finger
/// can choose is.
fn quantity_menu(
    panels: &Panels,
    renderer: &RendererState,
    input: &MatchInputState,
    height: f32,
    unit: f32,
    scale: f32,
) -> (Panel, Vec<(CameoMenuAction, [f32; 4])>) {
    let mut panel = Panel::default();
    let mut rows = Vec::new();
    let Some(menu) = input.touch_sidebar.menu() else {
        return (panel, rows);
    };
    let font = &renderer.bit_font;
    let line = font.cell_height() * scale;
    let row_h = (34.0 * unit).round();
    let labels: [String; ACTIONS.len()] = ACTIONS.map(|action| match action {
        CameoMenuAction::Build(n) => n.to_string(),
        CameoMenuAction::Endless => crate::i18n::tr("VERA:TouchMenuEndless"),
        CameoMenuAction::Hold => crate::i18n::tr("VERA:TouchMenuHold"),
        CameoMenuAction::Cancel => crate::i18n::tr("VERA:Cancel"),
    });
    let pad = (12.0 * unit).round();
    let max_label_w = labels
        .iter()
        .map(|label| text_width(font, label, scale))
        .fold(0.0_f32, f32::max);
    let menu_w = (120.0 * unit).round().max((max_label_w + 2.0 * pad).ceil());
    let gap = (2.0 * unit).round();
    let total = ACTIONS.len() as f32 * (row_h + gap) - gap;
    let x = (menu.cameo[0] - menu_w - gap).max(0.0);
    let y =
        (menu.cameo[1] + menu.cameo[3] / 2.0 - total / 2.0).clamp(0.0, (height - total).max(0.0));
    let endless = input.build_repeat.is_repeating(&menu.type_id);
    for (i, (action, label)) in ACTIONS.into_iter().zip(labels).enumerate() {
        let rect = [x, y + i as f32 * (row_h + gap), menu_w, row_h];
        let offered = cameo_menu::offers(menu.category, action, panels.shift_queue);
        let rgba = if action == CameoMenuAction::Endless && endless {
            [0.2, 0.45, 0.2, 0.92]
        } else {
            [0.05, 0.1, 0.15, 0.92]
        };
        frame(&mut panel, rect, rgba, unit);
        let w = text_width(font, &label, scale);
        let rgb = if offered { [1.0; 3] } else { [0.45; 3] };
        panel.texts.push((
            rect[0] + (menu_w - w) / 2.0,
            rect[1] + (row_h - line) / 2.0,
            label,
            rgb,
        ));
        if offered {
            rows.push((action, rect));
        }
    }
    (panel, rows)
}

fn text_width(font: &BitFont, text: &str, scale: f32) -> f32 {
    font.text_width(text) as f32 * scale
}

/// A filled rectangle of the one-pixel white fill.
fn fill([x, y, w, h]: [f32; 4], rgba: [f32; 4]) -> SpriteInstance {
    SpriteInstance {
        position: [x, y],
        size: [w, h],
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
        tint: [rgba[0], rgba[1], rgba[2]],
        alpha: rgba[3],
        ..Default::default()
    }
}

/// A button: its fill and a one-unit light edge.
fn frame(panel: &mut Panel, [x, y, w, h]: [f32; 4], rgba: [f32; 4], unit: f32) {
    let edge = unit.round().max(1.0);
    let light = [0.55, 0.75, 0.8, 0.9];
    panel.fills.push(fill([x, y, w, h], rgba));
    for rect in [
        [x, y, w, edge],
        [x, y + h - edge, w, edge],
        [x, y, edge, h],
        [x + w - edge, y, edge, h],
    ] {
        panel.fills.push(fill(rect, light));
    }
}

/// A cameo fitted into `rect`, keeping its shape.
fn cameo_image(
    entry: &crate::render::sidebar_cameo_atlas::SidebarCameoEntry,
    [x, y, w, h]: [f32; 4],
    alpha: f32,
) -> SpriteInstance {
    let scale = (w / entry.canvas_size[0]).min(h / entry.canvas_size[1]);
    let cx = x + (w - entry.canvas_size[0] * scale) / 2.0 + entry.crop_origin[0] * scale;
    let cy = y + (h - entry.canvas_size[1] * scale) / 2.0 + entry.crop_origin[1] * scale;
    SpriteInstance {
        position: [cx.round(), cy.round()],
        size: [
            (entry.pixel_size[0] * scale).round(),
            (entry.pixel_size[1] * scale).round(),
        ],
        uv_origin: entry.uv_origin,
        uv_size: entry.uv_size,
        tint: [1.0; 3],
        alpha,
        ..Default::default()
    }
}
