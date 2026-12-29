//! Asset-independent utility cards for load errors, generic loading/results,
//! and missing modal artwork. These are VERA presentation, not retail parity.
//!
//! The card is drawn from three sources only: a one-pixel fill texture for its
//! frame and rules, a baked radial-gradient texture for the buttons, and the
//! interface font for its type ([`crate::render::text_engine`]), which draws
//! GAME.FNT's style without GAME.FNT too ([`BitFont::without_fnt`]). Nothing
//! here reads a retail asset, so the card renders correctly when the game
//! installation is missing or incomplete — the situation it exists for.
//!
//! Look: black field, #FFFF00 type, and buttons carrying the Red Alert 2 read —
//! a #CE0000 core fading to black at the rim, edged in black and #FF0000.

use std::borrow::Cow;

use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::keyboard::PhysicalKey;

use vera20k_gui::InputEvent;

use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
use crate::app::input::state::MatchInputState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::startup::Startup;
pub use crate::app::startup::{Action, CardUi};
use crate::app::strings::Strings;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::{BitFont, TextWeight};
use crate::render::text_engine::fonts::{BASELINE, CAP_HEIGHT};
use crate::ui::asset_import::AssetImport;
use crate::ui::shell::geom::RectPx;
use crate::util::folder_picker::Pick;

fn action_label(action: Action, strings: &Strings) -> Cow<'_, str> {
    let (key, fallback) = match action {
        // VERA's own words: these cards show before, or without, the
        // game's string table.
        Action::Quit => return crate::i18n::tr("VERA:Quit").into(),
        Action::BackToMenu => return crate::i18n::tr("VERA:BackToMenu").into(),
        Action::WatchReplay => return crate::i18n::tr("VERA:WatchReplay").into(),
        Action::ImportAssets => return crate::i18n::tr("VERA:ImportGameFiles").into(),
        Action::Choose(Pick::Folder) => return crate::i18n::tr("VERA:ChooseFolder").into(),
        Action::Choose(Pick::Zip) => return crate::i18n::tr("VERA:ChooseZip").into(),
        Action::CancelImport => return crate::i18n::tr("VERA:Cancel").into(),
        Action::ChangeGameFolder => return crate::i18n::tr("VERA:ChangeGameFolder").into(),
        Action::TryAgain => return crate::i18n::tr("VERA:TryAgain").into(),
        // The game's own labels, on the in-game cards.
        Action::Resume => ("GUI:ResumeMission", "Resume Mission"),
        Action::Abort => ("GUI:AbortMission", "Abort Mission"),
        Action::Leave => ("GUI:Leave", "Quit"),
    };
    strings.label(key, fallback).into()
}

/// A card's buttons, in click order.
#[derive(Clone, Copy)]
pub struct Buttons(&'static [Action]);

impl Buttons {
    pub const NONE: Self = Self(&[]);
    pub const QUIT: Self = Self(&[Action::Quit]);
    pub const BACK_TO_MENU: Self = Self(&[Action::BackToMenu]);
    pub const MISSING_MENU: Self = Self(&[Action::Resume, Action::Abort]);
    pub const ABORT_CONFIRM: Self = Self(&[Action::Leave, Action::Resume]);

    pub fn for_result(has_replay: bool) -> Self {
        if has_replay {
            Self(&[Action::WatchReplay, Action::BackToMenu])
        } else {
            Self::BACK_TO_MENU
        }
    }

    fn actions(self) -> Vec<Action> {
        self.0.to_vec()
    }

    /// The action a window close button asks for: the card's cancel action
    /// (Quit on the startup cards), else its default, else Quit.
    pub fn actions_for_close(self) -> Vec<Action> {
        let actions = self.actions();
        if let Some(cancel) = actions.iter().copied().find(|action| action.cancels()) {
            return vec![cancel];
        }
        vec![actions.first().copied().unwrap_or(Action::Quit)]
    }

    /// The startup-failure card: the plain quit, or the import dialog's step
    /// while one is open. Without a loaded installation the import is the way
    /// out that does not need a file browser. On desktop, when the profile is
    /// readable but the game files are missing (or still in the app bundle's
    /// own folder), the card lets the player choose the game folder again and
    /// start over.
    pub fn for_shell_error(startup: &Startup, process_assets: &ProcessAssets) -> Self {
        use crate::ui::asset_import::ImportStep;
        let desktop = cfg!(any(
            target_os = "windows",
            target_os = "macos",
            target_os = "linux"
        ));
        match startup.asset_import().step() {
            ImportStep::Closed
                if crate::ui::asset_import::AVAILABLE && process_assets.manager().is_none() =>
            {
                Self(&[Action::ImportAssets, Action::Quit])
            }
            // Try Again first, Enter's, as the card's text ends on it.
            ImportStep::Closed
                if desktop
                    && startup.files().problem.is_none()
                    && (process_assets.manager().is_none()
                        || startup.files().copy_game_to().is_some()) =>
            {
                Self(&[Action::TryAgain, Action::ChangeGameFolder, Action::Quit])
            }
            ImportStep::Closed => Self::QUIT,
            ImportStep::Choose | ImportStep::Failed(_) => Self(&[
                Action::Choose(Pick::Folder),
                Action::Choose(Pick::Zip),
                Action::CancelImport,
            ]),
            ImportStep::Copying { .. } => Self(&[Action::CancelImport]),
            ImportStep::Cancelling => Self::NONE,
            ImportStep::Done => Self::QUIT,
        }
    }
}

/// The buttons the startup-failure card shows right now, for the render path
/// that paints the same decision `handle_event` acts on.
pub fn shell_error_buttons(startup: &Startup, process_assets: &ProcessAssets) -> Buttons {
    Buttons::for_shell_error(startup, process_assets)
}

fn sync_card(card: &mut CardUi, actions: &[Action], layout: &CardLayout, cursor: (i32, i32)) {
    let wanted = actions
        .iter()
        .copied()
        .zip(layout.button_rects(actions.len()))
        .collect();
    card.sync_rects(wanted, cursor);
}

/// Move the importing thread's progress and outcome into the dialog.
///
/// The copy belongs to the platform thread that can read the chosen tree, so it
/// reports through `util::import_status`. Drain before choosing the message
/// and buttons so they reflect the same step as the input handler.
pub fn apply_import_events(asset_import: &mut AssetImport) {
    use crate::util::import_status::ImportEvent;
    for event in crate::util::import_status::drain() {
        match event {
            ImportEvent::Started => asset_import.start_copy(None),
            ImportEvent::Progress(bytes) => asset_import.advance_copy(bytes),
            ImportEvent::Done => asset_import.finish_copy(),
            ImportEvent::Failed(reason) => asset_import.fail(reason),
            ImportEvent::Cancelled => asset_import.close(),
        }
    }
}

// --- palette -------------------------------------------------------------
/// The Red Alert 2 button read: a #CE0000 core fading to black, edged in
/// #FF0000 between black hairlines, under #FFFF00 type.
const FRAME_RED: [f32; 3] = [1.0, 0.0, 0.0];
const FRAME_BLACK: [f32; 3] = [0.0, 0.0, 0.0];
/// The short rule under the heading, one step down from the frame so the two
/// red lines do not read as a single thick band.
const RULE_DIM_RED: [f32; 3] = [0.62, 0.0, 0.0];
const TEXT_YELLOW: [f32; 3] = [1.0, 1.0, 0.0];
/// The build stamp is furniture; it stays dimmer than the message.
const TEXT_DIM: [f32; 3] = [0.62, 0.62, 0.0];

/// Depth of the card's solid shapes and of the type above them.
const GLOW_DEPTH: f32 = 0.3;
const SHAPE_DEPTH: f32 = 0.2;
const TYPE_DEPTH: f32 = 0.1;

/// The card's design grid for one window size; every pixel value is a rounded
/// multiple of the height scale so the frame stays crisp.
struct CardLayout {
    scale: f32,
    width: i32,
    height: i32,
    margin: i32,
    pad: i32,
    title_cap: f32,
    body_cap: f32,
    small_cap: f32,
    button_w: i32,
    button_h: i32,
    button_y: i32,
}

impl CardLayout {
    fn new(width: u32, height: u32) -> Self {
        let width = width.min(i32::MAX as u32) as i32;
        let height = height.min(i32::MAX as u32) as i32;
        // One design unit is 1/480 of the window height: the retail front-end
        // grid, so the card keeps its proportions at every size.
        let scale = (height as f32 / 480.0).max(1.0);
        let px = |value: f32| (value * scale).round() as i32;
        let margin = px(12.0).max(2);
        let button_h = px(26.0).max(12);
        Self {
            scale,
            width,
            height,
            margin,
            pad: margin + px(26.0),
            // Sized from the 640x480 grid: at 800x600 these land on a 22 px
            // heading and 12 px body, which stays readable without crowding.
            title_cap: (18.0 * scale).round().max(9.0),
            body_cap: (10.0 * scale).round().max(7.0),
            small_cap: (9.0 * scale).round().max(6.0),
            button_w: px(118.0).max(48),
            button_h,
            button_y: height - margin - px(22.0) - button_h,
        }
    }

    /// Button rects in click order, centred along the card's foot. A row wider
    /// than the text column, such as the import's three buttons on a portrait
    /// tablet, narrows its buttons to fit; their labels shrink with them.
    fn button_rects(&self, count: usize) -> Vec<RectPx> {
        if count == 0 {
            return Vec::new();
        }
        let count = count as i32;
        let gap = (12.0 * self.scale).round() as i32;
        let column = self.width - self.pad * 2 - gap * (count - 1);
        let button_w = self.button_w.min(column / count).max(1);
        let total = button_w * count + gap * (count - 1);
        let x = (self.width - total).max(0) / 2;
        (0..count)
            .map(|index| {
                RectPx::new(
                    x + index * (button_w + gap),
                    self.button_y,
                    button_w,
                    self.button_h,
                )
            })
            .collect()
    }
}

/// What the status card did with a window event.
pub enum CardEvent {
    /// No card takes input now: the event goes on.
    Passed,
    /// The card took the event.
    Taken,
    /// The card took the event, which fired these buttons (often none): the
    /// caller commits them in order, then redraws.
    Pressed(Vec<Action>),
}

pub fn handle_event(
    platform: &crate::app::PlatformState,
    renderer: &RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    input_state: &mut MatchInputState,
    startup: &mut Startup,
    buttons: Buttons,
    event: &WindowEvent,
) -> CardEvent {
    let input = match event {
        WindowEvent::CursorMoved { position, .. } => {
            // Match input keeps source pixels even while a card covers a
            // zoomed match; the card maps back through `window_cursor_position`.
            input_state.set_cursor_from_window_in_screen(
                platform,
                renderer,
                screen,
                position.x as f32,
                position.y as f32,
            );
            None
        }
        WindowEvent::MouseInput {
            state: pressed,
            button: MouseButton::Left,
            ..
        } => {
            let (x, y) = input_state.window_cursor_position(renderer.tactical_zoom(screen));
            let (x, y) = (x as i32, y as i32);
            Some(match pressed {
                ElementState::Pressed => InputEvent::PointerDown {
                    x,
                    y,
                    button: vera20k_gui::MouseButton::Left,
                },
                ElementState::Released => InputEvent::PointerUp {
                    x,
                    y,
                    button: vera20k_gui::MouseButton::Left,
                },
            })
        }
        WindowEvent::KeyboardInput { event, .. } => {
            if !event.state.is_pressed() || event.repeat {
                return CardEvent::Taken;
            }
            match event.physical_key {
                PhysicalKey::Code(code) => {
                    crate::ui::shell::controller::gui_key(code, false).map(InputEvent::Key)
                }
                _ => None,
            }
        }
        WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => return CardEvent::Taken,
        // Focus, resize and close retain the platform lifecycle handler.
        _ => return CardEvent::Passed,
    };
    let layout = CardLayout::new(renderer.gpu.config().width, renderer.gpu.config().height);
    let (x, y) = input_state.window_cursor_position(renderer.tactical_zoom(screen));
    let card = startup.status_card_mut();
    sync_card(card, &buttons.actions(), &layout, (x as i32, y as i32));
    CardEvent::Pressed(input.map_or_else(Vec::new, |input| card.input(input)))
}

/// Push one solid rectangle.
fn push_rect(out: &mut Vec<SpriteInstance>, rect: RectPx, color: [f32; 3]) {
    push_rect_alpha(out, rect, color, 1.0);
}

/// Push one rectangle with an explicit alpha, for soft shadows and other
/// translucent surfaces.
fn push_rect_alpha(out: &mut Vec<SpriteInstance>, rect: RectPx, color: [f32; 3], alpha: f32) {
    if rect.w <= 0 || rect.h <= 0 || alpha <= 0.0 {
        return;
    }
    out.push(SpriteInstance {
        position: [rect.x as f32, rect.y as f32],
        size: [rect.w as f32, rect.h as f32],
        uv_origin: [0.0; 2],
        uv_size: [1.0; 2],
        depth: SHAPE_DEPTH,
        tint: color,
        alpha,
        ..Default::default()
    });
}

/// Push a solid rounded rectangle assembled from one-pixel horizontal spans.
/// The corner radius is clamped to half the smaller side; a full-height radius
/// yields a circle.
fn push_rounded_rect(out: &mut Vec<SpriteInstance>, rect: RectPx, radius: i32, color: [f32; 3]) {
    push_rounded_rect_alpha(out, rect, radius, color, 1.0);
}

/// Coverage (0..=1) of one corner pixel of a quarter circle of `radius`
/// centred at `(radius, radius)`, by 4x4 supersampling.
fn corner_coverage(radius: i32, column: i32, row: i32) -> f32 {
    const SAMPLES: i32 = 4;
    let r = radius as f32;
    let mut inside = 0;
    for sy in 0..SAMPLES {
        let y = row as f32 + (sy as f32 + 0.5) / SAMPLES as f32 - r;
        for sx in 0..SAMPLES {
            let x = column as f32 + (sx as f32 + 0.5) / SAMPLES as f32 - r;
            if x * x + y * y <= r * r {
                inside += 1;
            }
        }
    }
    inside as f32 / (SAMPLES * SAMPLES) as f32
}

fn push_rounded_rect_alpha(
    out: &mut Vec<SpriteInstance>,
    rect: RectPx,
    radius: i32,
    color: [f32; 3],
    alpha: f32,
) {
    if rect.w <= 0 || rect.h <= 0 || alpha <= 0.0 {
        return;
    }
    let radius = radius.max(0).min(rect.w / 2).min(rect.h / 2);
    if radius == 0 {
        push_rect_alpha(out, rect, color, alpha);
        return;
    }
    // The corner arcs are antialiased per pixel; the straight middle spans
    // stay solid rectangles, so a rounded corner costs only its r*r pixels.
    let mut row = |edge: i32, y: i32| {
        let mut first_full = radius;
        let mut coverage = vec![0.0f32; radius as usize];
        for column in 0..radius {
            let c = corner_coverage(radius, column, edge);
            coverage[column as usize] = c;
            if c >= 1.0 {
                first_full = column;
                break;
            }
        }
        // Columns after the first fully covered pixel are part of the solid
        // span (which includes the middle of the row).
        let span_x = rect.x + first_full;
        let span_w = rect.w - first_full * 2;
        if span_w > 0 {
            push_rect_alpha(out, RectPx::new(span_x, y, span_w, 1), color, alpha);
        }
        let partial = first_full.min(radius);
        for column in 0..partial {
            let c = coverage[column as usize];
            if c <= 0.0 {
                continue;
            }
            push_rect_alpha(out, RectPx::new(rect.x + column, y, 1, 1), color, alpha * c);
            push_rect_alpha(
                out,
                RectPx::new(rect.x + rect.w - 1 - column, y, 1, 1),
                color,
                alpha * c,
            );
        }
    };
    for edge in 0..radius {
        row(edge, rect.y + edge);
        row(edge, rect.y + rect.h - 1 - edge);
    }
    let middle = rect.h - radius * 2;
    if middle > 0 {
        push_rect_alpha(
            out,
            RectPx::new(rect.x, rect.y + radius, rect.w, middle),
            color,
            alpha,
        );
    }
}

/// Push a rectangular outline of `thickness` inside `rect`.
fn push_frame(out: &mut Vec<SpriteInstance>, rect: RectPx, thickness: i32, color: [f32; 3]) {
    let thickness = thickness.max(1);
    push_rect(out, RectPx::new(rect.x, rect.y, rect.w, thickness), color);
    push_rect(
        out,
        RectPx::new(rect.x, rect.y + rect.h - thickness, rect.w, thickness),
        color,
    );
    push_rect(out, RectPx::new(rect.x, rect.y, thickness, rect.h), color);
    push_rect(
        out,
        RectPx::new(rect.x + rect.w - thickness, rect.y, thickness, rect.h),
        color,
    );
}

/// One type size on the card: the interface font at the whole multiple of
/// its native pixels whose capitals stand nearest `cap_px` tall, so each of
/// its pixels draws as a solid block.
#[derive(Clone, Copy)]
struct CardType {
    scale: f32,
    gap: f32,
}

impl CardType {
    fn new(cap_px: f32, gap: f32) -> Self {
        Self {
            scale: (cap_px / CAP_HEIGHT).round().max(1.0),
            gap,
        }
    }

    fn cap_px(self) -> f32 {
        CAP_HEIGHT * self.scale
    }

    fn line_px(self, font: &BitFont) -> f32 {
        (font.cell_height() * self.scale + self.gap).round()
    }

    fn text_width(self, font: &BitFont, text: &str) -> f32 {
        font.text_width(text) as f32 * self.scale
    }

    /// This size, or the largest whole scale under it at which each of
    /// `texts` is at most `max_width` pixels wide; never under 1.
    fn fitting(self, font: &BitFont, texts: &[String], max_width: f32) -> Self {
        let widest = texts.iter().map(|text| font.text_width(text)).max();
        let fits = (max_width / widest.unwrap_or(0).max(1) as f32).floor();
        Self {
            scale: self.scale.min(fits).max(1.0),
            ..self
        }
    }

    /// `text` broken into lines no wider than `max_width` pixels.
    fn wrap(self, font: &BitFont, text: &str, max_width: f32) -> Vec<String> {
        font.wrap_layout(text, (max_width / self.scale).max(1.0) as u32)
            .line_texts(text)
            .map(|line| line.trim_end().to_owned())
            .collect()
    }

    fn push_text(
        self,
        font: &BitFont,
        out: &mut Vec<SpriteInstance>,
        text: &str,
        x: f32,
        baseline: f32,
        tint: [f32; 3],
    ) {
        out.extend(font.build_text(
            text,
            x.round(),
            (baseline - BASELINE * self.scale).round(),
            self.scale,
            TYPE_DEPTH,
            tint,
            [0.0; 2],
        ));
    }
}

pub fn render(
    renderer: &RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    input: &MatchInputState,
    strings: &Strings,
    startup: &mut Startup,
    build_stamp: &str,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    title: &str,
    detail: &str,
    buttons: Buttons,
) {
    startup.mark_status_drawn();
    // The heading and the buttons are set in capitals, as the Red Alert 2
    // front end sets its own; the message keeps its case to stay readable.
    let title = title.to_uppercase();
    let layout = CardLayout::new(renderer.gpu.config().width, renderer.gpu.config().height);
    let actions = buttons.actions();
    let labels: Vec<String> = actions
        .iter()
        .map(|&action| action_label(action, strings).to_uppercase())
        .collect();
    let (cursor_x, cursor_y) = input.window_cursor_position(renderer.tactical_zoom(screen));
    let card = startup.status_card_mut();
    sync_card(card, &actions, &layout, (cursor_x as i32, cursor_y as i32));
    let hovered = card.hovered();
    let button_rects = layout.button_rects(actions.len());
    let thickness = (layout.scale.round() as i32).max(1);

    let mut shapes: Vec<SpriteInstance> = Vec::new();
    // Buttons are the only ornamented element: the field behind them is plain
    // black until the card gets a background of its own.
    let mut glows: Vec<SpriteInstance> = Vec::new();
    for (index, rect) in button_rects.iter().enumerate() {
        let hovered = hovered == Some(index);
        glows.push(SpriteInstance {
            position: [rect.x as f32, rect.y as f32],
            size: [rect.w as f32, rect.h as f32],
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            depth: GLOW_DEPTH,
            tint: if hovered {
                [1.35, 1.35, 1.35]
            } else {
                [1.0; 3]
            },
            alpha: 1.0,
            ..Default::default()
        });
        // Black edging outside a #FF0000 line, and the same inside it.
        for (ring, color) in [FRAME_BLACK, FRAME_RED, FRAME_BLACK]
            .into_iter()
            .enumerate()
        {
            let inset = thickness * ring as i32;
            let ring = RectPx::new(
                rect.x + inset,
                rect.y + inset,
                rect.w - inset * 2,
                rect.h - inset * 2,
            );
            push_frame(&mut shapes, ring, thickness, color);
        }
    }

    let gpu = &renderer.gpu;
    let batch = &renderer.batch_renderer;
    let inner_w = (layout.width - layout.pad * 2) as f32;

    // Line advance is a property of the size: half the cap height between
    // lines reads the same at every scale.
    let gap_for = |cap: f32| (cap * 0.5).round();
    let heading = CardType::new(layout.title_cap, gap_for(layout.title_cap));
    let body = CardType::new(layout.body_cap, gap_for(layout.body_cap));
    let small = CardType::new(layout.small_cap, gap_for(layout.small_cap));
    let stamp_cap = (layout.small_cap * 0.9).max(7.0);
    let stamp = CardType::new(stamp_cap, gap_for(stamp_cap));

    let text = {
        let font = &renderer.bit_font;
        let mut text = Vec::new();
        let baseline = layout.pad as f32 + heading.cap_px() + 2.0 * layout.scale;
        heading.push_text(
            font,
            &mut text,
            &title,
            layout.pad as f32,
            baseline,
            TEXT_YELLOW,
        );

        // A #FF0000 rule separates the heading from the message, with a short
        // black rule beneath it.
        let rule_y = (baseline + (10.0 * layout.scale).round()) as i32;
        push_rect(
            &mut shapes,
            RectPx::new(
                layout.pad,
                rule_y,
                (layout.width - layout.pad * 2).max(1),
                thickness,
            ),
            FRAME_RED,
        );
        let sub_rule_y = rule_y + (8.0 * layout.scale).round() as i32;
        push_rect(
            &mut shapes,
            RectPx::new(
                layout.pad,
                sub_rule_y,
                ((layout.width - layout.pad * 2) as f32 * 0.34).round() as i32,
                thickness,
            ),
            RULE_DIM_RED,
        );

        // Body paragraphs: the first states the failure, the rest the advice.
        let footer = (layout.button_y as f32 - 14.0 * layout.scale).max(0.0);
        let area_top = sub_rule_y as f32 + (20.0 * layout.scale).round();

        // A numbered step hangs its continuation lines under the text rather
        // than under the number, which is what keeps a wrapped list readable.
        let list_indent = |face: CardType, paragraph: &str| {
            let mut chars = paragraph.chars();
            match (chars.next(), chars.next()) {
                (Some(first), Some('.')) if first.is_ascii_digit() => face.text_width(font, "1. "),
                _ => 0.0,
            }
        };

        // Lay the paragraphs out first, then centre the block between the rules
        // and the button row: a one-line message otherwise leaves a dead band.
        struct Planned {
            first: bool,
            indent: f32,
            lines: Vec<String>,
        }
        let mut planned: Vec<Planned> = Vec::new();
        let mut block_height = 0.0f32;
        let mut first = true;
        for paragraph in detail.split('\n') {
            if paragraph.trim().is_empty() {
                planned.push(Planned {
                    first,
                    indent: 0.0,
                    lines: Vec::new(),
                });
                block_height += (body.cap_px() * 0.85).round().max(3.0);
                first = false;
                continue;
            }
            let face = if first { body } else { small };
            let indent = list_indent(face, paragraph);
            let lines = face.wrap(font, paragraph, inner_w - indent);
            if !first {
                block_height += (face.cap_px() * 0.45).round().max(2.0);
            }
            block_height += lines.len() as f32 * face.line_px(font);
            planned.push(Planned {
                first,
                indent,
                lines,
            });
            first = false;
        }
        let slack = (footer - area_top - block_height).max(0.0);
        let mut boundary = area_top + slack * 0.45;

        for paragraph in planned {
            let face = if paragraph.first { body } else { small };
            if paragraph.lines.is_empty() {
                boundary += (body.cap_px() * 0.85).round().max(3.0);
                continue;
            }
            if !paragraph.first {
                boundary += (face.cap_px() * 0.45).round().max(2.0);
            }
            for (index, line) in paragraph.lines.iter().enumerate() {
                let baseline = boundary + face.cap_px();
                if baseline > footer {
                    break;
                }
                let x = layout.pad as f32 + if index == 0 { 0.0 } else { paragraph.indent };
                face.push_text(font, &mut text, line, x, baseline, TEXT_YELLOW);
                boundary += face.line_px(font);
            }
        }

        // Button labels, centred in their panels, at the body size or the
        // largest whole scale under it at which they all fit: a heading-sized
        // label overruns its button. One too long even at 1:1 squeezes as the
        // menus' labels do.
        let button_w = button_rects.first().map_or(layout.button_w, |rect| rect.w);
        let room = button_w as f32 - 8.0 * layout.scale;
        let face = body.fitting(font, &labels, room);
        for (rect, label) in button_rects.iter().zip(&labels) {
            let fit = font.fit_line(label, (room / face.scale) as u32);
            font.fitted(fit, |font| {
                let width = face.text_width(font, label);
                face.push_text(
                    font,
                    &mut text,
                    label,
                    rect.x as f32 + (rect.w as f32 - width) / 2.0,
                    rect.y as f32 + (rect.h as f32 + face.cap_px()) / 2.0,
                    TEXT_YELLOW,
                );
            });
        }

        // Build stamp at the bottom right, clear of the frame.
        let width = stamp.text_width(font, build_stamp);
        stamp.push_text(
            font,
            &mut text,
            build_stamp,
            layout.width as f32 - layout.pad as f32 - width,
            layout.height as f32 - layout.margin as f32 - (12.0 * layout.scale),
            TEXT_DIM,
        );
        text
    };

    let draws = [
        TexturedDraw {
            texture: renderer.status_card_glow(),
            instances: glows,
        },
        TexturedDraw {
            texture: renderer.status_screen_fill(),
            instances: shapes,
        },
        TexturedDraw {
            texture: renderer.bit_font.atlas(),
            instances: text,
        },
    ];
    let targets = (view, renderer.depth_target.surface_view());
    encode_sprite_pass(gpu, batch, encoder, targets, "Utility status card", &draws);
}

// --- startup recovery dialog (own modal window) ---------------------------
//
// The startup recovery dialog is drawn into its own borderless swapchain and
// follows the "Command / Red Alert front line" direction: a red-and-gold
// command bar, a dark grid field, a diamond warning sigil, a report card with
// gold corner brackets, and a red relief primary action. Text uses the smooth
// vector face (the caller switches the font to Noto before laying it out), so
// headings and body copy stay crisp instead of quantising to GAME.FNT pixels.

const fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

const DLG_BG: [f32; 3] = rgb(25, 19, 18);
const DLG_TITLEBAR: [f32; 3] = rgb(19, 14, 13);
const DLG_BORDER: [f32; 3] = rgb(91, 67, 51);
const DLG_BAR_BORDER: [f32; 3] = rgb(63, 45, 36);
const DLG_BAR_TEXT: [f32; 3] = rgb(216, 193, 160);
const DLG_BAR_SUFFIX: [f32; 3] = rgb(143, 122, 94);
const DLG_CTRL_HOVER: [f32; 3] = rgb(42, 31, 26);
const DLG_CTRL_PRESS: [f32; 3] = rgb(33, 24, 20);
const DLG_RED: [f32; 3] = rgb(181, 44, 34);
const DLG_RED_HOVER: [f32; 3] = rgb(202, 57, 44);
const DLG_RED_DEEP: [f32; 3] = rgb(168, 39, 31);
const DLG_GOLD: [f32; 3] = rgb(215, 170, 84);
const DLG_GOLD_SOFT: [f32; 3] = rgb(212, 166, 80);
const DLG_GOLD_BRIGHT: [f32; 3] = rgb(224, 176, 92);
const DLG_GOLD_HOVER: [f32; 3] = rgb(243, 196, 104);
const DLG_SECTION: [f32; 3] = rgb(186, 154, 104);
const DLG_SECTION_LINE: [f32; 3] = rgb(60, 46, 31);
const DLG_META: [f32; 3] = rgb(164, 139, 112);
const DLG_META_LINE: [f32; 3] = rgb(59, 46, 30);
const DLG_FAIL_BORDER: [f32; 3] = rgb(124, 58, 48);
const DLG_FAIL_BG: [f32; 3] = rgb(47, 23, 20);
const DLG_CREAM: [f32; 3] = rgb(255, 241, 220);
const DLG_TITLE_SHADOW: [f32; 3] = rgb(10, 7, 6);
const DLG_LEAD: [f32; 3] = rgb(203, 185, 161);
const DLG_STEP_TEXT: [f32; 3] = rgb(234, 219, 197);
const DLG_NUM_BORDER: [f32; 3] = rgb(185, 140, 78);
const DLG_NUM_TEXT: [f32; 3] = rgb(240, 203, 138);
const DLG_NUM_BG: [f32; 3] = rgb(28, 18, 16);
const DLG_SIGIL_DARK: [f32; 3] = rgb(26, 18, 15);
const DLG_GOLD_THIN: [f32; 3] = rgb(143, 101, 45);
const DLG_PATH_BG: [f32; 3] = rgb(23, 16, 15);
const DLG_PATH_BAR: [f32; 3] = rgb(179, 41, 32);
const DLG_PATH_TEXT: [f32; 3] = rgb(227, 208, 182);
const DLG_DIVIDER: [f32; 3] = rgb(74, 54, 43);
const DLG_KV_KEY: [f32; 3] = rgb(165, 139, 112);
const DLG_KV_VALUE: [f32; 3] = rgb(230, 214, 192);
const DLG_ERROR_KEY: [f32; 3] = rgb(207, 133, 119);
const DLG_ERROR_TEXT: [f32; 3] = rgb(242, 154, 136);
const DLG_CARD_BG: [f32; 3] = rgb(29, 21, 18);
const DLG_CARD_BORDER: [f32; 3] = rgb(90, 65, 48);
const DLG_CARD_INLAY: [f32; 3] = rgb(43, 33, 25);
const DLG_FOOT_BORDER: [f32; 3] = rgb(90, 65, 48);
const DLG_FOOT_ACCENT: [f32; 3] = rgb(166, 124, 66);
const DLG_BUILD: [f32; 3] = rgb(154, 130, 107);
const DLG_BUTTON_SHADOW: [f32; 3] = rgb(14, 9, 8);
const DLG_PRIMARY_BORDER: [f32; 3] = rgb(227, 181, 94);
const DLG_PRIMARY_TEXT: [f32; 3] = rgb(255, 241, 214);
const DLG_SEC_BG: [f32; 3] = rgb(43, 32, 28);
const DLG_SEC_BG_HOVER: [f32; 3] = rgb(58, 41, 34);
const DLG_SEC_BORDER: [f32; 3] = rgb(116, 85, 63);
const DLG_SEC_BORDER_HOVER: [f32; 3] = rgb(150, 113, 84);
const DLG_SEC_TEXT: [f32; 3] = rgb(234, 215, 187);
const DLG_SCROLL_TRACK: [f32; 3] = rgb(43, 32, 28);
const DLG_SCROLL_THUMB: [f32; 3] = rgb(138, 106, 69);

/// A window control drawn in the custom command bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleControl {
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy)]
struct DialogLayout {
    scale: f32,
    width: i32,
    height: i32,
    titlebar_h: i32,
    pad_x: i32,
    meta_y: i32,
    meta_h: i32,
    pill_h: i32,
    meta_line_y: i32,
    head_top: i32,
    footer_top: i32,
    button_top: i32,
    button_h: i32,
    button_gap: i32,
    card_pad_x: i32,
    card_pad_top: i32,
    card_pad_bottom: i32,
    scroll_gutter: i32,
}

impl DialogLayout {
    fn new(width: u32, height: u32) -> Self {
        let width = width.max(1).min(i32::MAX as u32) as i32;
        let height = height.max(1).min(i32::MAX as u32) as i32;
        let scale = (height as f32 / 556.0).clamp(0.72, 2.5);
        let px = |value: f32| (value * scale).round() as i32;
        let titlebar_h = px(36.0).max(26);
        let pad_x = px(30.0).max(14).min((width / 4).max(1));
        let content_top = titlebar_h + px(20.0);
        let meta_line_h = px(13.0).max(9);
        let pill_h = px(19.0).max(14);
        let meta_h = meta_line_h.max(pill_h);
        let meta_line_y = content_top + meta_h + px(10.0);
        let head_top = meta_line_y + 1 + px(15.0);
        let footer_h = px(72.0).max(52);
        let footer_top = (height - footer_h).max(titlebar_h);
        let button_h = px(38.0).max(24);
        let footer_inner = (footer_h - button_h - px(2.0)).max(0);
        let button_top = footer_top + (footer_inner as f32 * 0.5).round() as i32;
        Self {
            scale,
            width,
            height,
            titlebar_h,
            pad_x,
            meta_y: content_top,
            meta_h,
            pill_h,
            meta_line_y,
            head_top,
            footer_top,
            button_top,
            button_h,
            button_gap: px(8.0).max(4),
            card_pad_x: px(17.0).max(8),
            card_pad_top: px(13.0).max(6),
            card_pad_bottom: px(11.0).max(6),
            scroll_gutter: px(10.0).max(5),
        }
    }

    fn px(self, value: f32) -> i32 {
        (value * self.scale).round() as i32
    }

    fn title_controls(&self) -> [(TitleControl, RectPx); 3] {
        let width = self.px(42.0).max(30);
        let y = 3;
        let height = (self.titlebar_h - y - 1).max(1);
        let right = (self.width - 1).max(1);
        [
            (
                TitleControl::Minimize,
                RectPx::new(right - width * 3, y, width, height),
            ),
            (
                TitleControl::Maximize,
                RectPx::new(right - width * 2, y, width, height),
            ),
            (
                TitleControl::Close,
                RectPx::new(right - width, y, width, height),
            ),
        ]
    }

    fn button_rects(&self, font: &BitFont, labels: &[String]) -> Vec<RectPx> {
        if labels.is_empty() {
            return Vec::new();
        }
        let face = DialogFace::new(13.0 * self.scale, 16.0 * self.scale, TextWeight::Bold);
        let count = labels.len();
        let available =
            (self.width - self.pad_x * 2 - self.button_gap * (count as i32 - 1)).max(count as i32);
        let mut widths: Vec<i32> = labels
            .iter()
            .enumerate()
            .map(|(index, label)| {
                let pad = if index == 0 { 27.0 } else { 20.0 };
                let minimum = if index == 0 { 64.0 } else { 54.0 };
                (face.width(font, label).ceil() as i32 + 2 * self.px(pad))
                    .max(self.px(minimum))
                    .max(1)
            })
            .collect();
        let total: i32 = widths.iter().sum();
        if total > available {
            let shrink = available as f32 / total as f32;
            let mut used = 0;
            for width in widths.iter_mut().take(count - 1) {
                *width = ((*width as f32 * shrink).floor() as i32).max(1);
                used += *width;
            }
            if let Some(last) = widths.last_mut() {
                *last = (available - used).max(1);
            }
        }
        let mut rects = Vec::with_capacity(count);
        let mut right = self.width - self.pad_x;
        for width in widths {
            let x = right - width;
            rects.push(RectPx::new(x, self.button_top, width, self.button_h));
            right = x - self.button_gap;
        }
        rects
    }
}

/// A smooth vector text style for the dialog. Sizes follow CSS pixels with
/// Noto Sans' 12.6px native cap-height calibration, so a 13px label lines up
/// with a 13px label in the HTML style preview.
#[derive(Clone, Copy)]
struct DialogFace {
    scale: f32,
    line_h: f32,
    cap_h: f32,
    weight: TextWeight,
}

impl DialogFace {
    fn new(size_px: f32, line_h: f32, weight: TextWeight) -> Self {
        let scale = (size_px / 12.6).max(0.35);
        Self {
            scale,
            line_h: line_h.max(1.0),
            cap_h: CAP_HEIGHT * scale,
            weight,
        }
    }

    fn with_scale(self, factor: f32) -> Self {
        Self {
            scale: self.scale * factor,
            line_h: self.line_h * factor,
            cap_h: self.cap_h * factor,
            weight: self.weight,
        }
    }

    fn width(self, font: &BitFont, text: &str) -> f32 {
        font.text_width_weighted(text, self.weight) as f32 * self.scale
    }

    fn wrap(self, font: &BitFont, text: &str, max_width: f32) -> Vec<String> {
        let max = (max_width / self.scale).floor().max(1.0) as u32;
        font.wrap_layout_weighted(text, max, self.weight)
            .line_texts(text)
            .map(|line| line.trim_end().to_owned())
            .collect()
    }

    fn push(
        self,
        font: &BitFont,
        out: &mut Vec<SpriteInstance>,
        text: &str,
        x: f32,
        baseline: f32,
        tint: [f32; 3],
    ) {
        out.extend(font.build_text_weighted(
            text,
            [x.round(), (baseline - BASELINE * self.scale).round()],
            self.scale,
            TYPE_DEPTH,
            tint,
            [0.0; 2],
            self.weight,
        ));
    }

    fn tracked_width(self, font: &BitFont, text: &str, tracking: f32) -> f32 {
        let mut width = 0.0;
        let mut count = 0usize;
        for ch in text.chars() {
            let mut buf = [0u8; 4];
            width += self.width(font, ch.encode_utf8(&mut buf));
            count += 1;
        }
        if count > 1 {
            width += tracking * (count - 1) as f32;
        }
        width
    }

    fn push_tracked(
        self,
        font: &BitFont,
        out: &mut Vec<SpriteInstance>,
        text: &str,
        x: f32,
        baseline: f32,
        tint: [f32; 3],
        tracking: f32,
    ) {
        let mut pen = x;
        for ch in text.chars() {
            let mut buf = [0u8; 4];
            let glyph = ch.encode_utf8(&mut buf);
            self.push(font, out, glyph, pen, baseline, tint);
            pen += self.width(font, glyph) + tracking;
        }
    }
}

fn push_centered_text(
    font: &BitFont,
    out: &mut Vec<SpriteInstance>,
    face: DialogFace,
    text: &str,
    center_x: f32,
    center_y: f32,
    color: [f32; 3],
    tracking: f32,
) {
    let width = if tracking == 0.0 {
        face.width(font, text)
    } else {
        face.tracked_width(font, text, tracking)
    };
    let x = center_x - width * 0.5;
    let baseline = center_y + face.cap_h * 0.5;
    if tracking == 0.0 {
        face.push(font, out, text, x, baseline, color);
    } else {
        face.push_tracked(font, out, text, x, baseline, color, tracking);
    }
}

/// One diamond centered at `(cx, cy)`. Its inradius is `side / 2` (the
/// distance from the center to each edge), so shrinking `side` by `2 t` makes
/// a border `t` pixels thick. The four diagonal edges are antialiased with
/// 4x4 pixel coverage; each scanline's interior stays one solid rectangle.
fn push_diamond(
    out: &mut Vec<SpriteInstance>,
    cx: f32,
    cy: f32,
    side: f32,
    color: [f32; 3],
    alpha: f32,
) {
    if !side.is_finite() || side <= 0.0 || alpha <= 0.0 {
        return;
    }
    const SAMPLES: i32 = 4;
    let half_diagonal = side * std::f32::consts::FRAC_1_SQRT_2;
    let top = (cy - half_diagonal).floor() as i32;
    let bottom = (cy + half_diagonal).ceil() as i32;
    let contains = |x: f32, y: f32| (x - cx).abs() + (y - cy).abs() <= half_diagonal;
    for y in top..bottom {
        let py = y as f32;
        let vmin = if cy >= py && cy <= py + 1.0 {
            0.0
        } else {
            (py - cy).abs().min((py + 1.0 - cy).abs())
        };
        let vmax = (py - cy).abs().max((py + 1.0 - cy).abs());
        let full_allowance = half_diagonal - vmax;
        let full = if full_allowance > 0.0 {
            let left = (cx - full_allowance).ceil() as i32;
            let right = ((cx + full_allowance).floor() as i32) - 1;
            (left <= right).then_some((left, right))
        } else {
            None
        };
        if let Some((left, right)) = full {
            push_rect_alpha(out, RectPx::new(left, y, right - left + 1, 1), color, alpha);
        }
        let reach = half_diagonal - vmin;
        if reach <= 0.0 {
            continue;
        }
        let scan_left = (cx - reach).floor() as i32;
        let scan_right = (cx + reach).ceil() as i32 - 1;
        for x in scan_left..=scan_right {
            if full.is_some_and(|(left, right)| x >= left && x <= right) {
                continue;
            }
            let mut inside = 0;
            for sy in 0..SAMPLES {
                let sample_y = y as f32 + (sy as f32 + 0.5) / SAMPLES as f32;
                for sx in 0..SAMPLES {
                    let sample_x = x as f32 + (sx as f32 + 0.5) / SAMPLES as f32;
                    if contains(sample_x, sample_y) {
                        inside += 1;
                    }
                }
            }
            if inside > 0 {
                push_rect_alpha(
                    out,
                    RectPx::new(x, y, 1, 1),
                    color,
                    alpha * (inside as f32 / (SAMPLES * SAMPLES) as f32),
                );
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DialogItemKind {
    Step,
    Path,
    KeyValue,
    Para,
}

struct DialogRectPrimitive {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: [f32; 3],
}

struct DialogTextLine {
    face: DialogFace,
    text: String,
    x: f32,
    baseline: f32,
    color: [f32; 3],
}

struct DialogPlan {
    eyebrow_face: DialogFace,
    eyebrow_y: f32,
    title_face: DialogFace,
    title_lines: Vec<String>,
    title_y: f32,
    lead_face: DialogFace,
    lead_lines: Vec<String>,
    lead_y: f32,
    copy_x: f32,
    sigil_center: (f32, f32),
    sigil_side: f32,
    section_y: f32,
    card: RectPx,
    viewport: RectPx,
    primitives: Vec<DialogRectPrimitive>,
    text_lines: Vec<DialogTextLine>,
    total_height: f32,
}

fn step_prefix(text: &str) -> Option<(&str, &str)> {
    let digits = text
        .char_indices()
        .take_while(|(_, ch)| ch.is_ascii_digit())
        .last()
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    if digits == 0 || digits > 3 {
        return None;
    }
    let rest = text[digits..].strip_prefix('.')?.trim_start();
    if rest.is_empty() {
        return None;
    }
    Some((&text[..digits], rest))
}

fn is_path_line(text: &str) -> bool {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        return true;
    }
    text.starts_with('/')
        && text.len() > 1
        && !text.contains(char::is_whitespace)
        && !text.contains('：')
}

fn split_key_value(text: &str) -> Option<(&str, &str)> {
    let (index, ch) = text
        .char_indices()
        .find(|(_, ch)| *ch == ':' || *ch == '：')?;
    if index == 0 {
        return None;
    }
    let key = text[..index].trim();
    let value = text[index + ch.len_utf8()..].trim();
    if key.is_empty() || value.is_empty() || key.chars().count() > 24 {
        return None;
    }
    Some((key, value))
}

fn startup_details_key() -> String {
    let template = crate::i18n::tr("VERA:StartupDetails");
    template
        .split("{details}")
        .next()
        .unwrap_or("")
        .trim_end_matches(|ch: char| ch == ':' || ch == '：' || ch.is_whitespace())
        .trim()
        .to_owned()
}

impl DialogPlan {
    fn new(font: &BitFont, layout: DialogLayout, title: &str, detail: &str) -> Self {
        let scale = layout.scale;
        let px = |value: f32| layout.px(value);
        let eyebrow_face = DialogFace::new(9.5 * scale, 13.0 * scale, TextWeight::Regular);
        let title_face = DialogFace::new(36.0 * scale, 36.0 * 1.16 * scale, TextWeight::Bold);
        let lead_face = DialogFace::new(13.5 * scale, 13.5 * 1.6 * scale, TextWeight::Regular);
        let copy_x = (layout.pad_x + px(76.0)) as f32;
        let copy_width = (layout.width as f32 - layout.pad_x as f32 - copy_x).max(72.0);

        let eyebrow_y = (layout.head_top + px(1.0)) as f32;
        let title_y = eyebrow_y + eyebrow_face.line_h + px(4.0) as f32;
        let title_lines = title_face.wrap(font, title, copy_width);
        let title_block = title_lines.len().max(1) as f32 * title_face.line_h;

        let paragraphs: Vec<&str> = detail
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        let lead = paragraphs.first().copied().unwrap_or("");
        let lead_lines = if lead.is_empty() {
            Vec::new()
        } else {
            lead_face.wrap(font, lead, copy_width)
        };
        let lead_y = title_y
            + title_block
            + if lead_lines.is_empty() {
                0.0
            } else {
                px(8.0) as f32
            };
        let lead_block = lead_lines.len() as f32 * lead_face.line_h;

        let sigil_side = 42.0 * scale;
        let sigil_center = (
            layout.pad_x as f32 + px(29.0) as f32,
            layout.head_top as f32 + px(27.0) as f32,
        );
        let sigil_bottom = sigil_center.1 + sigil_side * std::f32::consts::FRAC_1_SQRT_2;
        let header_bottom = (lead_y + lead_block)
            .max(sigil_bottom)
            .ceil()
            .max(layout.head_top as f32) as i32;
        let section_y = (header_bottom + px(15.0)) as f32;
        let card_top = header_bottom + px(15.0) + px(12.0) + px(7.0);
        let card_bottom = layout.footer_top - px(12.0);
        let rest = paragraphs.get(1..).unwrap_or(&[]);
        let card = if !rest.is_empty() && card_bottom - card_top > px(36.0) {
            RectPx::new(
                layout.pad_x,
                card_top,
                (layout.width - layout.pad_x * 2).max(1),
                card_bottom - card_top,
            )
        } else {
            RectPx::new(0, 0, 0, 0)
        };

        let mut primitives = Vec::new();
        let mut text_lines = Vec::new();
        let mut total_height = 0.0f32;
        let viewport = if card.h > 0 {
            let viewport = RectPx::new(
                card.x + layout.card_pad_x,
                card.y + layout.card_pad_top,
                (card.w - layout.card_pad_x * 2 - layout.scroll_gutter).max(1),
                (card.h - layout.card_pad_top - layout.card_pad_bottom).max(1),
            );
            let details_key = startup_details_key();
            let (built_primitives, built_lines, height) =
                build_dialog_items(font, layout, viewport, rest, &details_key);
            primitives = built_primitives;
            text_lines = built_lines;
            total_height = height;
            viewport
        } else {
            RectPx::new(0, 0, 0, 0)
        };

        Self {
            eyebrow_face,
            eyebrow_y,
            title_face,
            title_lines,
            title_y,
            lead_face,
            lead_lines,
            lead_y,
            copy_x,
            sigil_center,
            sigil_side,
            section_y,
            card,
            viewport,
            primitives,
            text_lines,
            total_height,
        }
    }

    fn visible_height(&self) -> f32 {
        self.viewport.h.max(0) as f32
    }

    fn max_scroll(&self) -> f32 {
        (self.total_height - self.visible_height()).max(0.0)
    }
}

fn build_dialog_items(
    font: &BitFont,
    layout: DialogLayout,
    viewport: RectPx,
    paragraphs: &[&str],
    details_key: &str,
) -> (Vec<DialogRectPrimitive>, Vec<DialogTextLine>, f32) {
    let scale = layout.scale;
    let px = |value: f32| layout.px(value);
    let step_face = DialogFace::new(13.0 * scale, 13.0 * 1.68 * scale, TextWeight::Regular);
    let num_face = DialogFace::new(10.0 * scale, 12.0 * scale, TextWeight::Bold);
    let path_face = DialogFace::new(11.5 * scale, 11.5 * 1.6 * scale, TextWeight::Regular);
    let kv_face = DialogFace::new(12.0 * scale, 12.0 * 1.78 * scale, TextWeight::Regular);

    let x0 = viewport.x;
    let width = viewport.w as f32;
    let mut y = 0i32;
    let mut previous: Option<DialogItemKind> = None;
    let mut primitives = Vec::new();
    let mut lines_out = Vec::new();

    for paragraph in paragraphs {
        let (kind, step, path, kv) = if let Some((number, body)) = step_prefix(paragraph) {
            (DialogItemKind::Step, Some((number, body)), None, None)
        } else if is_path_line(paragraph) {
            (DialogItemKind::Path, None, Some(*paragraph), None)
        } else if let Some((key, value)) = split_key_value(paragraph) {
            let error = !details_key.is_empty() && key == details_key;
            (
                DialogItemKind::KeyValue,
                None,
                None,
                Some((key, value, error)),
            )
        } else {
            (DialogItemKind::Para, None, None, None)
        };
        let error_kv = kv.is_some_and(|(_, _, error)| error);

        let gap = if previous.is_none() {
            0
        } else {
            match (previous, kind) {
                (_, DialogItemKind::Path) => px(8.0),
                (_, DialogItemKind::KeyValue) if error_kv => px(6.0),
                (Some(DialogItemKind::Step), DialogItemKind::Step) => px(7.0),
                (Some(DialogItemKind::Path), _) => px(5.0),
                (_, DialogItemKind::Para) => px(8.0),
                _ => 0,
            }
        };
        y += gap;

        match kind {
            DialogItemKind::Step => {
                let (number, body) = step.expect("step");
                let num_box = px(19.0).max(14);
                let box_top = y + px(1.0);
                primitives.push(DialogRectPrimitive {
                    x: x0,
                    y: box_top,
                    w: num_box,
                    h: num_box,
                    color: DLG_NUM_BORDER,
                });
                let inset = px(1.0).max(1);
                primitives.push(DialogRectPrimitive {
                    x: x0 + inset,
                    y: box_top + inset,
                    w: (num_box - inset * 2).max(1),
                    h: (num_box - inset * 2).max(1),
                    color: DLG_NUM_BG,
                });
                let number_width = num_face.width(font, number);
                lines_out.push(DialogTextLine {
                    face: num_face,
                    text: number.to_owned(),
                    x: x0 as f32 + (num_box as f32 - number_width) * 0.5,
                    baseline: box_top as f32 + (num_box as f32 + num_face.cap_h) * 0.5,
                    color: DLG_NUM_TEXT,
                });
                let gap_x = px(10.0).max(5);
                let text_x = x0 + num_box + gap_x;
                let text_width = (width - num_box as f32 - gap_x as f32).max(24.0);
                let body_lines = step_face.wrap(font, body, text_width);
                let mut baseline = y as f32 + (step_face.line_h + step_face.cap_h) * 0.5;
                for line in &body_lines {
                    lines_out.push(DialogTextLine {
                        face: step_face,
                        text: line.clone(),
                        x: text_x as f32,
                        baseline,
                        color: DLG_STEP_TEXT,
                    });
                    baseline += step_face.line_h;
                }
                y += (body_lines.len().max(1) as f32 * step_face.line_h).round() as i32;
            }
            DialogItemKind::Path => {
                let text = path.expect("path");
                let pad_x = px(9.0).max(4);
                let pad_y = px(5.0).max(3);
                let bar = px(2.0).max(1);
                let text_width = (width - bar as f32 - pad_x as f32 * 2.0).max(24.0);
                let path_lines = path_face.wrap(font, text, text_width);
                let block_h =
                    (path_lines.len().max(1) as f32 * path_face.line_h).round() as i32 + pad_y * 2;
                primitives.push(DialogRectPrimitive {
                    x: x0,
                    y,
                    w: viewport.w.max(1),
                    h: block_h,
                    color: DLG_PATH_BG,
                });
                primitives.push(DialogRectPrimitive {
                    x: x0,
                    y,
                    w: bar,
                    h: block_h,
                    color: DLG_PATH_BAR,
                });
                let text_x = x0 + bar + pad_x;
                let mut baseline =
                    y as f32 + pad_y as f32 + (path_face.line_h + path_face.cap_h) * 0.5;
                for line in &path_lines {
                    lines_out.push(DialogTextLine {
                        face: path_face,
                        text: line.clone(),
                        x: text_x as f32,
                        baseline,
                        color: DLG_PATH_TEXT,
                    });
                    baseline += path_face.line_h;
                }
                y += block_h;
            }
            DialogItemKind::KeyValue => {
                let (key, value, error) = kv.expect("key/value");
                if error {
                    primitives.push(DialogRectPrimitive {
                        x: x0,
                        y,
                        w: viewport.w.max(1),
                        h: px(1.0).max(1),
                        color: DLG_DIVIDER,
                    });
                    y += px(6.0).max(3);
                }
                let key_col = px(64.0)
                    .max(kv_face.width(font, key).ceil() as i32 + px(2.0))
                    .min(((width * 0.40) as i32).max(px(40.0)))
                    .max(px(24.0));
                let gap_x = px(12.0).max(5);
                let value_x = x0 + key_col + gap_x;
                let value_width = (width - key_col as f32 - gap_x as f32).max(24.0);
                let value_lines = kv_face.wrap(font, value, value_width);
                let baseline = y as f32 + (kv_face.line_h + kv_face.cap_h) * 0.5;
                lines_out.push(DialogTextLine {
                    face: kv_face,
                    text: key.to_owned(),
                    x: x0 as f32,
                    baseline,
                    color: if error { DLG_ERROR_KEY } else { DLG_KV_KEY },
                });
                let mut value_baseline = baseline;
                for line in &value_lines {
                    lines_out.push(DialogTextLine {
                        face: kv_face,
                        text: line.clone(),
                        x: value_x as f32,
                        baseline: value_baseline,
                        color: if error { DLG_ERROR_TEXT } else { DLG_KV_VALUE },
                    });
                    value_baseline += kv_face.line_h;
                }
                y += (value_lines.len().max(1) as f32 * kv_face.line_h).round() as i32;
            }
            DialogItemKind::Para => {
                let body_lines = step_face.wrap(font, paragraph, width.max(24.0));
                let mut baseline = y as f32 + (step_face.line_h + step_face.cap_h) * 0.5;
                for line in &body_lines {
                    lines_out.push(DialogTextLine {
                        face: step_face,
                        text: line.clone(),
                        x: x0 as f32,
                        baseline,
                        color: DLG_STEP_TEXT,
                    });
                    baseline += step_face.line_h;
                }
                y += (body_lines.len().max(1) as f32 * step_face.line_h).round() as i32;
            }
        }
        previous = Some(kind);
    }

    (primitives, lines_out, y as f32)
}

/// The custom title bar's height in window pixels.
pub fn startup_dialog_titlebar_height(width: u32, height: u32) -> i32 {
    DialogLayout::new(width, height).titlebar_h
}

/// The three custom title bar controls, ordered left to right.
pub fn startup_dialog_title_controls(width: u32, height: u32) -> [(TitleControl, RectPx); 3] {
    DialogLayout::new(width, height).title_controls()
}

/// Clamp/update a recovery dialog's scroll offset to its current content size.
pub fn startup_dialog_max_scroll(
    font: &BitFont,
    width: u32,
    height: u32,
    title: &str,
    detail: &str,
) -> f32 {
    let layout = DialogLayout::new(width, height);
    DialogPlan::new(font, layout, title, detail).max_scroll()
}

/// Rebuild the recovery dialog's button hit rects and pointer hover state at
/// its own window size.
pub fn sync_startup_dialog_buttons(
    card: &mut CardUi,
    font: &BitFont,
    strings: &Strings,
    buttons: Buttons,
    width: u32,
    height: u32,
    cursor: (i32, i32),
) {
    let layout = DialogLayout::new(width, height);
    let actions = buttons.actions();
    let labels: Vec<String> = actions
        .iter()
        .map(|&action| action_label(action, strings).into_owned())
        .collect();
    let wanted = actions
        .iter()
        .copied()
        .zip(layout.button_rects(font, &labels))
        .collect();
    card.sync_rects(wanted, cursor);
}

/// The recovery dialog's button rectangles in action order; action 0 is at
/// the right edge.
pub fn startup_dialog_button_rects(
    font: &BitFont,
    width: u32,
    height: u32,
    labels: &[String],
) -> Vec<RectPx> {
    DialogLayout::new(width, height).button_rects(font, labels)
}

/// Paint the dialog's body backdrop as an opaque sRGB RGBA image: the warm
/// base, the two radial washes and the faint gold grid from the approved 03
/// HTML preview. The sprite pipeline blends translucent shapes in linear light,
/// so drawing the CSS alphas as translucent rectangles made the 3.5% grid and
/// glows far brighter than the preview; baking the sRGB composite per size
/// keeps the restrained warm field.
pub fn startup_dialog_background(width: u32, height: u32) -> Vec<u8> {
    let width = width.max(1);
    let height = height.max(1);
    let layout = DialogLayout::new(width, height);
    let scale = layout.scale;
    let (w, h) = (width as usize, height as usize);
    let body_x = 1.0f32;
    let body_y = layout.titlebar_h as f32;
    let body_w = (width as f32 - 2.0).max(1.0);
    let body_h = (height as f32 - body_y - 1.0).max(1.0);
    let grid = layout.px(28.0).max(10);
    // .window-body: radial-gradient(520px 260px at 6% -6%, rgba(181,44,34,.18), transparent 66%)
    let red_center = (body_x + 0.06 * body_w, body_y - 0.06 * body_h);
    let red_radii = (520.0 * scale, 260.0 * scale);
    // .window-body: radial-gradient(640px 360px at 100% 105%, rgba(215,170,84,.055), transparent 70%)
    let gold_center = (body_x + body_w, body_y + 1.05 * body_h);
    let gold_radii = (640.0 * scale, 360.0 * scale);
    let base = rgb(25, 19, 18);
    let red = rgb(181, 44, 34);
    let gold = rgb(215, 170, 84);
    let mut rgba = vec![0u8; w * h * 4];
    let base_pixel = [
        (base[0] * 255.0).round().clamp(0.0, 255.0) as u8,
        (base[1] * 255.0).round().clamp(0.0, 255.0) as u8,
        (base[2] * 255.0).round().clamp(0.0, 255.0) as u8,
        255,
    ];
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.copy_from_slice(&base_pixel);
    }
    let body_start = (layout.titlebar_h.max(0) as usize).min(h);
    if body_start >= h {
        return rgba;
    }
    // Precompute the horizontal radial terms once per column: most corners
    // of the window are well outside one or both glows, so the sqrt and mix
    // are skipped wherever the clamped alpha is already zero.
    let red_dx2: Vec<f32> = (0..w)
        .map(|x| {
            let dx = (x as f32 + 0.5 - red_center.0) / red_radii.0;
            dx * dx
        })
        .collect();
    let gold_dx2: Vec<f32> = (0..w)
        .map(|x| {
            let dx = (x as f32 + 0.5 - gold_center.0) / gold_radii.0;
            dx * dx
        })
        .collect();
    let grid_cols: Vec<bool> = (0..w)
        .map(|x| x >= 1 && (x as i32 - 1) % grid == 0)
        .collect();
    let red_cutoff = 0.66f32 * 0.66f32;
    let gold_cutoff = 0.70f32 * 0.70f32;
    for y in body_start..h {
        let py = y as f32 + 0.5;
        let red_dy = (py - red_center.1) / red_radii.1;
        let red_dy2 = red_dy * red_dy;
        let gold_dy = (py - gold_center.1) / gold_radii.1;
        let gold_dy2 = gold_dy * gold_dy;
        let row_grid = (y as i32 - layout.titlebar_h) % grid == 0;
        let row = y * w * 4;
        for x in 0..w {
            let mut color = base;
            let red_q = red_dx2[x] + red_dy2;
            if red_q < red_cutoff {
                let t = red_q.sqrt();
                let a = (0.18 * (1.0 - t / 0.66)).clamp(0.0, 0.18);
                color = mix(color, red, a);
            }
            let gold_q = gold_dx2[x] + gold_dy2;
            if gold_q < gold_cutoff {
                let t = gold_q.sqrt();
                let a = (0.055 * (1.0 - t / 0.70)).clamp(0.0, 0.055);
                color = mix(color, gold, a);
            }
            // background-origin is the padding box: one pixel inside the
            // frame on the left, below the command bar on the top.
            if x >= 1 && (row_grid || grid_cols[x]) {
                color = mix(color, gold, 0.035);
            }
            let index = row + x * 4;
            rgba[index] = (color[0] * 255.0).round().clamp(0.0, 255.0) as u8;
            rgba[index + 1] = (color[1] * 255.0).round().clamp(0.0, 255.0) as u8;
            rgba[index + 2] = (color[2] * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    rgba
}

/// Draw the startup recovery dialog into `view`/`depth` at `width` x `height`
/// and return the maximum scroll offset for the message body.
#[allow(clippy::too_many_arguments)]
pub fn render_startup_dialog(
    renderer: &RendererState,
    width: u32,
    height: u32,
    strings: &Strings,
    card: &CardUi,
    build_stamp: &str,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    background: Option<&crate::render::batch::BatchTexture>,
    title: &str,
    detail: &str,
    buttons: Buttons,
    scroll: f32,
    pointer: (f32, f32),
    pressed_control: Option<TitleControl>,
) -> f32 {
    let font = &renderer.bit_font;
    let layout = DialogLayout::new(width, height);
    let plan = DialogPlan::new(font, layout, title, detail);
    let max_scroll = plan.max_scroll();
    let scroll = scroll.clamp(0.0, max_scroll);
    let actions = buttons.actions();
    let labels: Vec<String> = actions
        .iter()
        .map(|&action| action_label(action, strings).into_owned())
        .collect();
    let button_rects = layout.button_rects(font, &labels);
    let hovered = card.hovered();
    let scale = layout.scale;
    let px = |value: f32| layout.px(value);
    let mut shapes: Vec<SpriteInstance> = Vec::new();
    let mut text: Vec<SpriteInstance> = Vec::new();

    // Flat base under the baked backdrop so an upload failure still leaves the
    // dialog readable; when the backdrop is present it already paints the base.
    if background.is_none() {
        push_rect(
            &mut shapes,
            RectPx::new(0, 0, layout.width, layout.height),
            DLG_BG,
        );
    }

    // Command bar: hairline red/gold top rule, dark field, bottom border.
    push_rect(
        &mut shapes,
        RectPx::new(
            1,
            1,
            (layout.width - 2).max(1),
            (layout.titlebar_h - 1).max(1),
        ),
        DLG_TITLEBAR,
    );
    push_rect(
        &mut shapes,
        RectPx::new(1, layout.titlebar_h - 1, (layout.width - 2).max(1), 1),
        DLG_BAR_BORDER,
    );
    let bar_inner = (layout.width - 2).max(1);
    let red_rule = ((bar_inner as f32 * 0.72).round() as i32).max(1);
    push_rect(&mut shapes, RectPx::new(1, 1, red_rule, 2), DLG_RED);
    push_rect(
        &mut shapes,
        RectPx::new(1 + red_rule, 1, (bar_inner - red_rule).max(1), 2),
        DLG_GOLD_SOFT,
    );

    // Custom window controls.
    let controls = layout.title_controls();
    let bar_content_top = 3;
    let bar_content_h = (layout.titlebar_h - bar_content_top - 1).max(1);
    let bar_center_y = bar_content_top as f32 + bar_content_h as f32 * 0.5;
    let pointer_i = (pointer.0.round() as i32, pointer.1.round() as i32);
    for (control, rect) in controls {
        let hover = pointer_i.0 >= rect.x
            && pointer_i.0 < rect.x + rect.w
            && pointer_i.1 >= rect.y
            && pointer_i.1 < rect.y + rect.h;
        let pressed = pressed_control == Some(control);
        if hover || pressed {
            let bg = match control {
                TitleControl::Close if pressed => DLG_RED_DEEP,
                TitleControl::Close => DLG_RED,
                _ if pressed => DLG_CTRL_PRESS,
                _ => DLG_CTRL_HOVER,
            };
            push_rect(&mut shapes, rect, bg);
        }
        let color = if hover || pressed {
            match control {
                TitleControl::Close => [1.0, 0.95, 0.86],
                _ => DLG_CREAM,
            }
        } else {
            DLG_BAR_TEXT
        };
        let (label, size) = match control {
            TitleControl::Minimize => ("—", 12.0),
            TitleControl::Maximize => ("□", 12.0),
            TitleControl::Close => ("×", 15.0),
        };
        let face = DialogFace::new(size * scale, size * 1.2 * scale, TextWeight::Regular);
        let center_x = rect.x as f32 + rect.w as f32 * 0.5;
        let center_y = rect.y as f32 + rect.h as f32 * 0.5;
        push_centered_text(font, &mut text, face, label, center_x, center_y, color, 0.0);
    }

    // Command bar identity: diamond emblem + wordmark.
    let emblem_cx = px(12.0) as f32 + px(6.5) as f32;
    let emblem_cy = bar_center_y;
    let emblem_side = 13.0 * scale;
    let unit = (1.0 * scale).max(1.0);
    push_diamond(
        &mut shapes,
        emblem_cx,
        emblem_cy,
        emblem_side,
        DLG_GOLD,
        1.0,
    );
    let mut side = emblem_side - 2.0 * unit;
    push_diamond(&mut shapes, emblem_cx, emblem_cy, side, DLG_TITLEBAR, 1.0);
    side = (side - 2.0 * unit).max(1.0);
    push_diamond(&mut shapes, emblem_cx, emblem_cy, side, DLG_RED_DEEP, 1.0);
    push_diamond(
        &mut shapes,
        emblem_cx,
        emblem_cy,
        3.2 * scale,
        rgb(246, 223, 180),
        1.0,
    );

    let bar_face = DialogFace::new(10.0 * scale, 13.0 * scale, TextWeight::Regular);
    let bar_track = 10.0 * scale * 0.12;
    let name_x = px(12.0 + 13.0 + 4.0 + 8.0) as f32;
    let bar_baseline = bar_center_y + bar_face.cap_h * 0.5;
    bar_face.push_tracked(
        font,
        &mut text,
        "VERA20K",
        name_x,
        bar_baseline,
        DLG_BAR_TEXT,
        bar_track,
    );
    let suffix = "/ COMMAND";
    let suffix_x = name_x + bar_face.tracked_width(font, "VERA20K", bar_track) + px(8.0) as f32;
    let suffix_width = bar_face.tracked_width(font, suffix, bar_track);
    let controls_left = controls[0].1.x as f32;
    if suffix_x + suffix_width < controls_left - 6.0 * scale {
        bar_face.push_tracked(
            font,
            &mut text,
            suffix,
            suffix_x,
            bar_baseline,
            DLG_BAR_SUFFIX,
            bar_track,
        );
    }

    // Meta row: launch module tag, failure badge, hairline underneath.
    let meta_face = DialogFace::new(10.0 * scale, 13.0 * scale, TextWeight::Regular);
    let meta_track = 10.0 * scale * 0.14;
    let meta_center_y = layout.meta_y as f32 + layout.meta_h as f32 * 0.5;
    let meta_baseline = meta_center_y + meta_face.cap_h * 0.5;
    push_diamond(
        &mut shapes,
        layout.pad_x as f32 + px(3.0) as f32,
        meta_center_y,
        5.0 * scale,
        DLG_RED_DEEP,
        1.0,
    );
    let meta_x = layout.pad_x as f32 + px(13.0) as f32;
    let meta_left = "LAUNCH MODULE · ";
    meta_face.push_tracked(
        font,
        &mut text,
        meta_left,
        meta_x,
        meta_baseline,
        DLG_META,
        meta_track,
    );
    let meta_left_w = meta_face.tracked_width(font, meta_left, meta_track);
    meta_face.push_tracked(
        font,
        &mut text,
        "YURI'S REVENGE",
        meta_x + meta_left_w,
        meta_baseline,
        DLG_GOLD,
        meta_track,
    );

    let fail_face = DialogFace::new(9.5 * scale, 12.0 * scale, TextWeight::Regular);
    let fail_track = 9.5 * scale * 0.10;
    let fail_text = "CHECK FAILED · E-03";
    let fail_width = fail_face.tracked_width(font, fail_text, fail_track);
    let pill_pad_x = px(9.0).max(5);
    let pill_w = (fail_width.ceil() as i32 + pill_pad_x * 2).max(px(40.0));
    let pill_x = layout.width - layout.pad_x - pill_w;
    let pill_y = layout.meta_y + (layout.meta_h - layout.pill_h) / 2;
    let pill = RectPx::new(pill_x, pill_y, pill_w, layout.pill_h);
    push_rect(&mut shapes, pill, DLG_FAIL_BORDER);
    let pill_inset = px(1.0).max(1);
    push_rect(
        &mut shapes,
        RectPx::new(
            pill.x + pill_inset,
            pill.y + pill_inset,
            (pill.w - pill_inset * 2).max(1),
            (pill.h - pill_inset * 2).max(1),
        ),
        DLG_FAIL_BG,
    );
    let fail_baseline = pill_y as f32 + (layout.pill_h as f32 + fail_face.cap_h) * 0.5;
    let fail_x = pill_x as f32 + (pill_w as f32 - fail_width) * 0.5;
    fail_face.push_tracked(
        font,
        &mut text,
        fail_text,
        fail_x,
        fail_baseline,
        DLG_ERROR_TEXT,
        fail_track,
    );
    push_rect(
        &mut shapes,
        RectPx::new(
            layout.pad_x,
            layout.meta_line_y,
            (layout.width - layout.pad_x * 2).max(1),
            1,
        ),
        DLG_META_LINE,
    );

    // Diamond warning sigil, layered exactly like the preview's inset rings.
    let (sigil_cx, sigil_cy) = plan.sigil_center;
    let shadow_offset = px(3.0).max(1) as f32;
    push_diamond(
        &mut shapes,
        sigil_cx + shadow_offset,
        sigil_cy + shadow_offset,
        plan.sigil_side,
        [0.0, 0.0, 0.0],
        0.30,
    );
    let border = (1.0 * scale).max(1.0);
    let dark_ring = (2.0 * scale).max(2.0);
    let thin_ring = (1.0 * scale).max(1.0);
    let mut sigil = plan.sigil_side;
    push_diamond(&mut shapes, sigil_cx, sigil_cy, sigil, DLG_GOLD_BRIGHT, 1.0);
    sigil = (sigil - 2.0 * border).max(1.0);
    push_diamond(&mut shapes, sigil_cx, sigil_cy, sigil, DLG_SIGIL_DARK, 1.0);
    sigil = (sigil - 2.0 * dark_ring).max(1.0);
    push_diamond(&mut shapes, sigil_cx, sigil_cy, sigil, DLG_GOLD_THIN, 1.0);
    sigil = (sigil - 2.0 * thin_ring).max(1.0);
    push_diamond(&mut shapes, sigil_cx, sigil_cy, sigil, DLG_RED_DEEP, 1.0);
    let mark_face = DialogFace::new(28.0 * scale, 31.0 * scale, TextWeight::Bold);
    let mark_width = mark_face.width(font, "!");
    mark_face.push(
        font,
        &mut text,
        "!",
        sigil_cx - mark_width * 0.5,
        sigil_cy + px(1.0) as f32 + mark_face.cap_h * 0.5,
        [10.0 / 255.0, 7.0 / 255.0, 6.0 / 255.0],
    );
    mark_face.push(
        font,
        &mut text,
        "!",
        sigil_cx - mark_width * 0.5,
        sigil_cy + mark_face.cap_h * 0.5,
        DLG_CREAM,
    );

    // Heading block: eyebrow, title with shadow, lead copy.
    plan.eyebrow_face.push_tracked(
        font,
        &mut text,
        "STARTUP CHECK",
        plan.copy_x,
        plan.eyebrow_y + (plan.eyebrow_face.line_h + plan.eyebrow_face.cap_h) * 0.5,
        DLG_GOLD,
        9.5 * scale * 0.18,
    );
    let mut title_baseline = plan.title_y + (plan.title_face.line_h + plan.title_face.cap_h) * 0.5;
    let title_shadow = px(2.0).max(1) as f32;
    for line in &plan.title_lines {
        plan.title_face.push(
            font,
            &mut text,
            line,
            plan.copy_x,
            title_baseline + title_shadow,
            DLG_TITLE_SHADOW,
        );
        plan.title_face.push(
            font,
            &mut text,
            line,
            plan.copy_x,
            title_baseline,
            DLG_CREAM,
        );
        title_baseline += plan.title_face.line_h;
    }
    let mut lead_baseline = plan.lead_y + (plan.lead_face.line_h + plan.lead_face.cap_h) * 0.5;
    for line in &plan.lead_lines {
        plan.lead_face
            .push(font, &mut text, line, plan.copy_x, lead_baseline, DLG_LEAD);
        lead_baseline += plan.lead_face.line_h;
    }

    if plan.card.h > 0 {
        let card = plan.card;
        // Section heading over the report card.
        let section_face = DialogFace::new(9.5 * scale, 12.0 * scale, TextWeight::Regular);
        let section_track = 9.5 * scale * 0.16;
        let section_center_y = plan.section_y + px(6.0) as f32;
        push_diamond(
            &mut shapes,
            layout.pad_x as f32 + px(2.5) as f32,
            section_center_y,
            5.0 * scale,
            DLG_GOLD,
            1.0,
        );
        let section_x = layout.pad_x as f32 + px(15.0) as f32;
        let section_baseline = section_center_y + section_face.cap_h * 0.5;
        let section_text = "DIAGNOSTIC REPORT";
        section_face.push_tracked(
            font,
            &mut text,
            section_text,
            section_x,
            section_baseline,
            DLG_SECTION,
            section_track,
        );
        let section_width = section_face.tracked_width(font, section_text, section_track);
        let section_line_x = (section_x + section_width + px(10.0) as f32).round() as i32;
        let section_line_end = layout.width - layout.pad_x;
        if section_line_end > section_line_x {
            push_rect(
                &mut shapes,
                RectPx::new(
                    section_line_x,
                    section_center_y.round() as i32,
                    section_line_end - section_line_x,
                    1,
                ),
                DLG_SECTION_LINE,
            );
        }

        // Card: soft drop offset, dark panel, hairline inlay, gold corner brackets.
        push_rect_alpha(
            &mut shapes,
            RectPx::new(card.x + px(2.0), card.y + px(3.0), card.w, card.h),
            [0.0, 0.0, 0.0],
            0.22,
        );
        push_rect(&mut shapes, card, DLG_CARD_BORDER);
        let inner = RectPx::new(
            card.x + 1,
            card.y + 1,
            (card.w - 2).max(1),
            (card.h - 2).max(1),
        );
        push_rect(&mut shapes, inner, DLG_CARD_BG);
        if inner.w > 2 && inner.h > 2 {
            push_frame(
                &mut shapes,
                RectPx::new(inner.x + 1, inner.y + 1, inner.w - 2, inner.h - 2),
                1,
                DLG_CARD_INLAY,
            );
        }
        let corner_len = px(10.0).max(6);
        let corner_t = px(2.0).max(1);
        let left = card.x - 1;
        let top = card.y - 1;
        push_rect(
            &mut shapes,
            RectPx::new(left, top, corner_len, corner_t),
            DLG_GOLD,
        );
        push_rect(
            &mut shapes,
            RectPx::new(left, top, corner_t, corner_len),
            DLG_GOLD,
        );
        let right = card.x + card.w + 1;
        let bottom = card.y + card.h + 1;
        push_rect(
            &mut shapes,
            RectPx::new(right - corner_len, bottom - corner_t, corner_len, corner_t),
            DLG_GOLD,
        );
        push_rect(
            &mut shapes,
            RectPx::new(right - corner_t, bottom - corner_len, corner_t, corner_len),
            DLG_GOLD,
        );

        // Scrollable report body, clipped to the card's inner viewport.
        let viewport = plan.viewport;
        let scroll_i = scroll.round() as i32;
        for primitive in &plan.primitives {
            let y = viewport.y + primitive.y - scroll_i;
            let clipped_top = y.max(viewport.y);
            let clipped_bottom = (y + primitive.h).min(viewport.y + viewport.h);
            if clipped_bottom <= clipped_top || primitive.w <= 0 {
                continue;
            }
            push_rect(
                &mut shapes,
                RectPx::new(
                    primitive.x,
                    clipped_top,
                    primitive.w,
                    clipped_bottom - clipped_top,
                ),
                primitive.color,
            );
        }
        for line in &plan.text_lines {
            let baseline = viewport.y as f32 + line.baseline - scroll;
            let top = baseline - line.face.cap_h;
            if top < viewport.y as f32 - 0.5 || baseline > (viewport.y + viewport.h) as f32 + 0.5 {
                continue;
            }
            line.face
                .push(font, &mut text, &line.text, line.x, baseline, line.color);
        }

        // Slim scroll bar only when the report overflows.
        if max_scroll > 0.0 {
            let track_w = px(4.0).max(2);
            let track_x = card.x + card.w - px(13.0).max(6);
            let track = RectPx::new(track_x, viewport.y, track_w, viewport.h.max(1));
            push_rect(&mut shapes, track, DLG_SCROLL_TRACK);
            let min_thumb = px(28.0).max(14);
            let thumb_h = ((viewport.h as f32 * viewport.h as f32 / plan.total_height.max(1.0))
                .round() as i32)
                .max(min_thumb)
                .min(viewport.h.max(1));
            let travel = (viewport.h - thumb_h).max(0);
            let thumb_y =
                viewport.y + (travel as f32 * (scroll / max_scroll).clamp(0.0, 1.0)).round() as i32;
            push_rect(
                &mut shapes,
                RectPx::new(track_x, thumb_y, track_w, thumb_h.max(1)),
                DLG_SCROLL_THUMB,
            );
        }
    }

    // Footer rule with a short gold accent, build stamp, and action buttons.
    let footer_y = layout.footer_top;
    push_rect(
        &mut shapes,
        RectPx::new(
            layout.pad_x,
            footer_y,
            (layout.width - layout.pad_x * 2).max(1),
            1,
        ),
        DLG_FOOT_BORDER,
    );
    push_rect(
        &mut shapes,
        RectPx::new(layout.pad_x, footer_y, px(68.0).max(24), 1),
        DLG_FOOT_ACCENT,
    );

    let label_face = DialogFace::new(13.0 * scale, 16.0 * scale, TextWeight::Bold);
    for (index, rect) in button_rects.iter().enumerate() {
        let hover = hovered == Some(index);
        let primary = index == 0;
        let radius = px(2.0).max(1);
        let shadow_offset = px(2.0).max(1);
        push_rounded_rect(
            &mut shapes,
            RectPx::new(rect.x, rect.y + shadow_offset, rect.w, rect.h),
            radius,
            DLG_BUTTON_SHADOW,
        );
        let border_t = (1.0 * scale).max(1.0).round() as i32;
        let (border, fill) = if primary {
            (
                if hover {
                    DLG_GOLD_HOVER
                } else {
                    DLG_PRIMARY_BORDER
                },
                if hover { DLG_RED_HOVER } else { DLG_RED },
            )
        } else {
            (
                if hover {
                    DLG_SEC_BORDER_HOVER
                } else {
                    DLG_SEC_BORDER
                },
                if hover { DLG_SEC_BG_HOVER } else { DLG_SEC_BG },
            )
        };
        push_rounded_rect(&mut shapes, *rect, radius, border);
        let inner = RectPx::new(
            rect.x + border_t,
            rect.y + border_t,
            (rect.w - border_t * 2).max(1),
            (rect.h - border_t * 2).max(1),
        );
        push_rounded_rect(&mut shapes, inner, (radius - border_t).max(0), fill);
        if inner.h >= 3 {
            let highlight = if primary {
                mix(fill, [1.0, 1.0, 1.0], 0.22)
            } else {
                mix(fill, [1.0, 1.0, 1.0], 0.05)
            };
            push_rect(
                &mut shapes,
                RectPx::new(
                    inner.x + border_t,
                    inner.y,
                    (inner.w - border_t * 2).max(1),
                    1,
                ),
                highlight,
            );
        }
        if inner.h >= 4 {
            let shade = mix(fill, [0.0, 0.0, 0.0], if primary { 0.28 } else { 0.18 });
            push_rect(
                &mut shapes,
                RectPx::new(
                    inner.x + border_t,
                    inner.y + inner.h - 1,
                    (inner.w - border_t * 2).max(1),
                    1,
                ),
                shade,
            );
        }
        if let Some(label) = labels.get(index) {
            let room = (rect.w as f32 - 2.0 * px(10.0) as f32).max(12.0);
            let raw_width = label_face.width(font, label).max(1.0);
            let fit = (room / raw_width).min(1.0);
            let face = label_face.with_scale(fit);
            let label_x = rect.x as f32 + (rect.w as f32 - face.width(font, label)) * 0.5;
            let label_baseline = rect.y as f32 + (rect.h as f32 + face.cap_h) * 0.5;
            face.push(
                font,
                &mut text,
                label,
                label_x,
                label_baseline,
                if primary {
                    DLG_PRIMARY_TEXT
                } else {
                    DLG_SEC_TEXT
                },
            );
        }
    }

    let stamp_face = DialogFace::new(9.5 * scale, 12.0 * scale, TextWeight::Regular);
    let stamp_track = 9.5 * scale * 0.12;
    let stamp_width = stamp_face.tracked_width(font, build_stamp, stamp_track);
    let leftmost_button = button_rects
        .last()
        .map_or(layout.width - layout.pad_x, |rect| rect.x);
    if layout.pad_x as f32 + stamp_width + 12.0 * scale <= leftmost_button as f32 {
        let stamp_baseline =
            layout.button_top as f32 + (layout.button_h as f32 + stamp_face.cap_h) * 0.5;
        stamp_face.push_tracked(
            font,
            &mut text,
            build_stamp,
            layout.pad_x as f32,
            stamp_baseline,
            DLG_BUILD,
            stamp_track,
        );
    }

    // Window border last, over the field and bar.
    push_frame(
        &mut shapes,
        RectPx::new(0, 0, layout.width, layout.height),
        1,
        DLG_BORDER,
    );

    let mut draws: Vec<TexturedDraw<'_>> = Vec::with_capacity(3);
    if let Some(background) = background {
        draws.push(TexturedDraw {
            texture: background,
            instances: vec![SpriteInstance {
                position: [0.0, 0.0],
                size: [layout.width as f32, layout.height as f32],
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                depth: GLOW_DEPTH,
                tint: [1.0; 3],
                alpha: 1.0,
                ..Default::default()
            }],
        });
    }
    draws.push(TexturedDraw {
        texture: renderer.status_screen_fill(),
        instances: shapes,
    });
    draws.push(TexturedDraw {
        texture: renderer.bit_font.atlas(),
        instances: text,
    });
    crate::app::frontend::shell_pass::encode_sprite_pass_at(
        &renderer.gpu,
        &renderer.batch_renderer,
        encoder,
        (view, depth),
        (width, height),
        "Startup recovery dialog",
        &draws,
    );
    max_scroll
}
#[cfg(all(test, tests_app_frontend_render))]
mod tests {
    use super::*;
    use vera20k_gui::Key;

    #[test]
    fn finished_import_leaves_the_stale_startup_screen() {
        use crate::app::startup::StartupFiles;
        use crate::assets::asset_manager::MediaArchiveMode;

        let assets = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        let mut startup = Startup::new(StartupFiles::default(), None);
        let dialog = startup.asset_import_mut();
        dialog.open();
        dialog.start_copy(None);
        crate::util::import_status::note(crate::util::import_status::ImportEvent::Done);
        apply_import_events(dialog);
        assert_eq!(
            dialog.body("/old-install", "/settings"),
            crate::i18n::tr("VERA:ImportCopied")
        );
        let actions = shell_error_buttons(&startup, &assets).actions();
        assert_eq!(actions, [Action::Quit]);
        for (width, height) in [(640, 480), (2340, 1080)] {
            let layout = CardLayout::new(width, height);
            let rect = layout.button_rects(1)[0];
            let (x, y) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
            let mut card = CardUi::default();
            sync_card(&mut card, &actions, &layout, (x, y));
            assert_eq!(card.input(InputEvent::Key(Key::Escape)), [Action::Quit]);
            assert_eq!(card.input(InputEvent::Key(Key::Enter)), [Action::Quit]);
            let button = vera20k_gui::MouseButton::Left;
            assert!(
                card.input(InputEvent::PointerDown { x, y, button })
                    .is_empty()
            );
            assert_eq!(
                card.input(InputEvent::PointerUp { x, y, button }),
                [Action::Quit]
            );
        }
    }

    #[test]
    fn buttons_are_centred_and_never_overlap() {
        let layout = CardLayout::new(1280, 720);
        let one = layout.button_rects(1);
        assert_eq!(one.len(), 1);
        let centre = one[0].x + one[0].w / 2;
        assert!((centre - layout.width / 2).abs() <= 1, "{centre}");

        let two = layout.button_rects(2);
        assert_eq!(two.len(), 2);
        assert!(two[0].x + two[0].w <= two[1].x);
        let span = two[1].x + two[1].w - two[0].x;
        assert!((two[0].x + span / 2 - layout.width / 2).abs() <= 1);
    }

    /// The desktop card without the game offers a fresh start after choosing
    /// the game folder again, Escape still quitting; a launch the player's
    /// own files stopped keeps the plain quit.
    #[test]
    fn a_card_without_the_game_offers_a_fresh_start_and_another_game_folder() {
        use crate::app::startup::{StartupFiles, StartupProblem};
        use crate::assets::asset_manager::MediaArchiveMode;
        if crate::ui::asset_import::AVAILABLE {
            // Android imports the game instead.
            return;
        }
        let assets = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        let buttons = |problem: Option<StartupProblem>, own_game_folder: Option<&str>| {
            let files = StartupFiles {
                config_file: None,
                problem,
                own_game_folder: own_game_folder.map(Into::into),
            };
            shell_error_buttons(&Startup::new(files, None), &assets).actions()
        };
        let own = Some("/data/VERA20k/ra2");
        let offered = buttons(None, own);
        assert_eq!(
            offered,
            [Action::TryAgain, Action::ChangeGameFolder, Action::Quit]
        );
        assert!(offered[..2].iter().all(|action| !action.cancels()));
        assert_eq!(
            buttons(None, None),
            [Action::TryAgain, Action::ChangeGameFolder, Action::Quit]
        );
        let settings = Some(StartupProblem::Settings(None));
        assert_eq!(buttons(settings, own), [Action::Quit]);
        let config = Some(StartupProblem::ConfigFile);
        assert_eq!(buttons(config, None), [Action::Quit]);
    }

    #[test]
    fn card_buttons_take_hover_clicks_and_enter_escape_from_the_gui() {
        let layout = CardLayout::new(800, 600);
        let actions = [Action::Leave, Action::Resume];
        let [leave, resume] = layout.button_rects(2)[..] else {
            unreachable!()
        };
        let mut card = CardUi::default();
        // A card shown under a still pointer hovers at once.
        sync_card(&mut card, &actions, &layout, (resume.x + 1, resume.y + 1));
        assert_eq!(card.hovered(), Some(1));
        assert_eq!(card.input(InputEvent::Key(Key::Enter)), [Action::Leave]);
        assert_eq!(card.input(InputEvent::Key(Key::Escape)), [Action::Resume]);
        let (x, y) = (leave.x + 2, leave.y + 2);
        sync_card(&mut card, &actions, &layout, (x, y));
        let button = vera20k_gui::MouseButton::Left;
        assert!(
            card.input(InputEvent::PointerDown { x, y, button })
                .is_empty()
        );
        assert_eq!(
            card.input(InputEvent::PointerUp { x, y, button }),
            [Action::Leave]
        );
        // A press off the buttons, dragged onto Resume, still resumes.
        assert!(
            card.input(InputEvent::PointerDown { x: 1, y: 1, button })
                .is_empty()
        );
        let (x, y) = (resume.x + 2, resume.y + 2);
        sync_card(&mut card, &actions, &layout, (x, y));
        assert_eq!(
            card.input(InputEvent::PointerUp { x, y, button }),
            [Action::Resume]
        );
    }

    #[test]
    fn card_scales_with_the_window_height() {
        let small = CardLayout::new(640, 480);
        let large = CardLayout::new(1280, 960);
        assert!(large.title_cap > small.title_cap);
        assert!(large.pad > small.pad);
        // The 640x480 grid is the design size: no upscaling below it.
        assert_eq!(small.title_cap, 18.0);
        assert_eq!(small.body_cap, 10.0);
    }

    #[test]
    fn buttons_sit_clear_of_the_frame() {
        // The import's three buttons on a portrait tablet (Android 16 ignores
        // the manifest's landscape there) would run past the right edge at
        // their full width.
        for (width, height, count) in [(1920, 1080, 2), (2400, 3392, 3)] {
            let layout = CardLayout::new(width, height);
            for rect in layout.button_rects(count) {
                assert!(rect.y + rect.h <= layout.height - layout.margin);
                assert!(rect.x >= layout.margin, "{width}x{height}: {rect:?}");
                assert!(rect.x + rect.w <= layout.width - layout.margin);
            }
        }
    }

    #[test]
    fn labels_take_the_largest_whole_scale_that_fits() {
        // Ten letters 9 pixels wide, each with GAME.FNT's 1-pixel spacing.
        let font = crate::render::bit_font::tests::make_test_font(&[(u16::from(b'W'), 9)], 4);
        let labels = ["WWWWWWWWWW".to_owned()];
        let body = CardType {
            scale: 3.0,
            gap: 0.0,
        };
        assert_eq!(body.fitting(&font, &labels, 300.0).scale, 3.0);
        assert_eq!(body.fitting(&font, &labels, 299.0).scale, 2.0);
        assert_eq!(body.fitting(&font, &labels, 50.0).scale, 1.0);
    }

    #[test]
    fn button_labels_fit_inside_their_panels() {
        // The label uses the body face; a heading-sized label would overrun the
        // panel at every size, which is what this guards against.
        for (width, height) in [(640u32, 480u32), (800, 600), (1920, 1080), (2560, 1440)] {
            let layout = CardLayout::new(width, height);
            let rect = layout.button_rects(1)[0];
            assert!(layout.body_cap < rect.h as f32, "{width}x{height}");
            // A six-letter label at body size must leave room inside the panel.
            let budget = rect.w as f32 - 4.0 * layout.scale;
            assert!(
                layout.body_cap * 0.6 * 6.0 <= budget,
                "{width}x{height}: label {} vs panel {budget}",
                layout.body_cap * 0.6 * 6.0
            );
        }
    }

    #[test]
    fn startup_dialog_buttons_are_right_aligned_and_never_overlap() {
        let font = crate::render::bit_font::tests::make_test_font(&[], 3);
        let all_labels: Vec<String> = ["Retry", "Change Game Folder", "Quit"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        for (width, height, count) in [(640u32, 520u32, 3usize), (500, 380, 2), (1280, 1040, 3)] {
            let layout = DialogLayout::new(width, height);
            let labels = &all_labels[..count];
            let rects = layout.button_rects(&font, labels);
            assert_eq!(rects.len(), count);
            // Action 0 (the default) is rightmost; actions step leftwards.
            for pair in rects.windows(2) {
                assert!(pair[0].x > pair[1].x, "{width}x{height}: {rects:?}");
                assert!(pair[1].x + pair[1].w + layout.button_gap <= pair[0].x);
            }
            let rightmost = &rects[0];
            assert_eq!(rightmost.x + rightmost.w, width as i32 - layout.pad_x);
            for rect in &rects {
                assert!(rect.x >= layout.pad_x, "{width}x{height}: {rect:?}");
                assert!(rect.y >= layout.footer_top);
                assert!(rect.y + rect.h <= layout.height);
            }
        }
    }

    #[test]
    fn startup_dialog_title_controls_are_right_aligned_and_do_not_overlap() {
        for (width, height) in [(660u32, 556u32), (520, 420), (1280, 1040)] {
            let controls = startup_dialog_title_controls(width, height);
            assert_eq!(
                controls.map(|(control, _)| control),
                [
                    TitleControl::Minimize,
                    TitleControl::Maximize,
                    TitleControl::Close
                ]
            );
            for pair in controls.windows(2) {
                assert!(pair[0].1.x + pair[0].1.w <= pair[1].1.x);
            }
            let close = controls[2].1;
            assert_eq!(close.x + close.w, width as i32 - 1);
            let bar = startup_dialog_titlebar_height(width, height);
            for (_, rect) in controls {
                assert!(rect.y >= 2);
                assert!(rect.y + rect.h <= bar - 1);
            }
        }
    }

    #[test]
    fn startup_dialog_backdrop_keeps_the_preview_glows_and_subtle_grid() {
        let (width, height) = (660u32, 556u32);
        let backdrop = startup_dialog_background(width, height);
        assert_eq!(backdrop.len(), width as usize * height as usize * 4);
        let pixel = |x: usize, y: usize| {
            let index = (y * width as usize + x) * 4;
            [
                backdrop[index],
                backdrop[index + 1],
                backdrop[index + 2],
                backdrop[index + 3],
            ]
        };
        // Away from the washes and grid the field is the base #191312.
        assert_eq!(pixel(400, 40), [25, 19, 18, 255]);
        // The red wash warms the top-left corner like the HTML backdrop.
        let red = pixel(10, 40);
        assert_eq!(red, [47, 22, 20, 255]);
        // The gold wash lifts the lower-right over the base.
        let gold = pixel(640, 450);
        assert!(gold[0] > 25 && gold[1] > 19, "{gold:?}");
        // Grid lines stay restrained: present but only a few levels brighter.
        let line = pixel(645, 450);
        let beside = pixel(644, 450);
        assert!(line[0] >= beside[0] + 5, "{line:?} vs {beside:?}");
        assert!(line[0] <= beside[0] + 12, "{line:?} vs {beside:?}");
        assert!(backdrop.chunks_exact(4).all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn startup_dialog_long_details_scroll_instead_of_truncating() {
        let font = crate::render::bit_font::tests::make_test_font(&[], 3);
        let detail = (1..=90)
            .map(|index| format!("Detail line {index} from the startup error chain."))
            .collect::<Vec<_>>()
            .join("\n");
        let title = "Unable to load the game menu because required shell resources are missing";
        let (width, height) = (660u32, 556u32);
        let layout = DialogLayout::new(width, height);
        let plan = DialogPlan::new(&font, layout, title, &detail);
        assert!(plan.title_lines.len() > 1, "long heading must wrap");
        assert!(plan.total_height > plan.visible_height());
        let max_scroll = plan.max_scroll();
        assert!(max_scroll > 0.0);
        assert!(plan.text_lines.len() > 20);

        // The last message line is reachable at the bottom of the scroll range:
        // its baseline sits inside the viewport once fully scrolled down.
        let last = plan
            .text_lines
            .iter()
            .max_by(|a, b| a.baseline.total_cmp(&b.baseline))
            .expect("message lines");
        let scrolled_baseline = plan.viewport.y as f32 + last.baseline - max_scroll;
        let viewport_bottom = (plan.viewport.y + plan.viewport.h) as f32;
        assert!(scrolled_baseline <= viewport_bottom + 0.5);
        assert!(scrolled_baseline >= plan.viewport.y as f32);
        // And the first line is above the viewport at that offset (it scrolled out).
        let first = plan
            .text_lines
            .iter()
            .min_by(|a, b| a.baseline.total_cmp(&b.baseline))
            .expect("message lines");
        assert!(plan.viewport.y as f32 + first.baseline - max_scroll < plan.viewport.y as f32);
    }

    #[test]
    fn startup_dialog_reports_numbered_steps_paths_and_error_rows() {
        let font = crate::render::bit_font::tests::make_test_font(&[], 3);
        let detail = "Lead sentence.\n\n1. First step.\n\n2. Second step:\nC:\\Games\\RA2\\VERA.INI\nGame files: C:\\Games\\RA2\nDetails: missing archive";
        let (width, height) = (660u32, 556u32);
        let layout = DialogLayout::new(width, height);
        let plan = DialogPlan::new(&font, layout, "Missing game files", detail);
        assert!(plan.card.h > 0);
        assert_eq!(plan.lead_lines.len(), 1);
        assert!(!plan.primitives.is_empty(), "step boxes and path strip");
        let texts: Vec<&str> = plan
            .text_lines
            .iter()
            .map(|line| line.text.as_str())
            .collect();
        assert!(texts.contains(&"1"));
        assert!(texts.contains(&"2"));
        let path = plan
            .text_lines
            .iter()
            .find(|line| line.text == "C:\\Games\\RA2\\VERA.INI")
            .expect("path line");
        assert_eq!(path.color, DLG_PATH_TEXT);
        let details = plan
            .text_lines
            .iter()
            .find(|line| line.text == "missing archive")
            .expect("details value");
        assert_eq!(details.color, DLG_ERROR_TEXT);
    }

    #[test]
    fn startup_dialog_pointer_and_keys_activate_the_visible_buttons() {
        let font = crate::render::bit_font::tests::make_test_font(&[], 3);
        let strings = Strings::new(None);
        let buttons = Buttons(&[Action::TryAgain, Action::ChangeGameFolder, Action::Quit]);
        let (width, height) = (660u32, 556u32);
        let labels: Vec<String> = ["Retry", "Change Game Folder", "Quit"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let rects = startup_dialog_button_rects(&font, width, height, &labels);
        let centre = |rect: RectPx| (rect.x + rect.w / 2, rect.y + rect.h / 2);
        let mut card = CardUi::default();
        let default = centre(rects[0]);
        sync_startup_dialog_buttons(&mut card, &font, &strings, buttons, width, height, default);
        assert_eq!(card.input(InputEvent::Key(Key::Enter)), [Action::TryAgain]);
        assert_eq!(card.input(InputEvent::Key(Key::Escape)), [Action::Quit]);

        // Clicking the middle visible button yields Change Game Folder, not the
        // action order's first button.
        let change = centre(rects[1]);
        sync_startup_dialog_buttons(&mut card, &font, &strings, buttons, width, height, change);
        let left = vera20k_gui::MouseButton::Left;
        assert!(
            card.input(InputEvent::PointerDown {
                x: change.0,
                y: change.1,
                button: left
            })
            .is_empty()
        );
        assert_eq!(
            card.input(InputEvent::PointerUp {
                x: change.0,
                y: change.1,
                button: left
            }),
            [Action::ChangeGameFolder]
        );
        assert_eq!(buttons.actions_for_close(), [Action::Quit]);
    }

    #[test]
    fn startup_dialog_shapes_antialias_corners_and_diamond_edges() {
        let mut rounded = Vec::new();
        push_rounded_rect(&mut rounded, RectPx::new(10, 20, 24, 24), 4, [1.0; 3]);
        assert!(
            rounded
                .iter()
                .any(|shape| shape.position == [10.0, 20.0] && shape.size == [1.0, 1.0])
                == false
        );
        let partial_corners = rounded
            .iter()
            .filter(|shape| {
                shape.size == [1.0, 1.0]
                    && shape.position[0] >= 10.0
                    && shape.position[0] < 14.0
                    && shape.position[1] >= 20.0
                    && shape.position[1] < 24.0
                    && shape.alpha > 0.0
                    && shape.alpha < 1.0
            })
            .count();
        assert!(partial_corners > 0);
        let rounded_area: f32 = rounded
            .iter()
            .map(|shape| shape.size[0] * shape.size[1] * shape.alpha)
            .sum();
        let expected_rounded = 24.0 * 24.0 - (4.0 - std::f32::consts::PI) * 16.0;
        assert!((rounded_area - expected_rounded).abs() < 2.0);

        let mut diamond = Vec::new();
        push_diamond(&mut diamond, 40.0, 40.0, 20.0, [1.0; 3], 1.0);
        assert!(
            diamond
                .iter()
                .any(|shape| shape.size == [1.0, 1.0] && shape.alpha > 0.0 && shape.alpha < 1.0)
        );
        let diamond_area: f32 = diamond
            .iter()
            .map(|shape| shape.size[0] * shape.size[1] * shape.alpha)
            .sum();
        let expected_diamond = 20.0 * 20.0;
        assert!(
            (diamond_area - expected_diamond).abs() < expected_diamond * 0.03,
            "diamond area {diamond_area} differs from {expected_diamond}"
        );
    }
}
