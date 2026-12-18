//! The one painter of the shell's message and wait boxes
//! ([`crate::ui::shell::modal::ShellBox`]): the mode-2 PUDLGBGN panel
//! (`0x00621E90`), then the box's widgets, from the tree its input hits
//! ([`ShellBox::sync`] puts the box on it first), through
//! [`super::gui_paint`]: the
//! body static (`0x5B0` left-top wrapped; the wait box's `0x5B2` is
//! SS_CENTER) and the MNBTTN owner-draw buttons (`0x00612B70`), each caption
//! centred on its button with the press sink ([`ButtonArt::ModalBox`]).

use vera20k_gui::{Gui, NodeId};

use super::chrome::{push_rect_outline, push_solid_rect, type3_button_frames};
use super::gui_paint::{BoxStyle, ButtonArt, GuiStyle, paint_gui_into};
use super::{
    OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68, SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F,
    SHELL_DROPDOWN_DEPTH, SHELL_DROPDOWN_TEXT_DEPTH, SHELL_MODAL_PANEL_RGB,
};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::types::ImeState;
use crate::app::maps::Maps;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::{BitFont, TextRaster};
use crate::render::hud_paint::{HudPaint, Material};
use crate::render::shell_paint::{
    ModalDepths, ModalDraw, SHELL_TEXT_RGB_ENABLED, paint_modal_sprites,
};
use crate::render::shell_text::ShellTextDraw;
use crate::render::skirmish_shell_chrome::{SkirmishShellChromeAtlas, SkirmishShellChromeEntry};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::modal::{BoxParts, ShellBox, body_node};

/// How a box sits in its host's paint: its art, its layers' depths (the
/// body's text may sit apart from the captions'), and the host's overlays
/// its texts give way to.
#[derive(Clone, Copy)]
pub struct BoxLook<'a> {
    pub background: Option<SkirmishShellChromeEntry>,
    pub depths: ModalDepths,
    pub body_depth: f32,
    pub covered: &'a [RectPx],
    /// A greyed button's caption colour: the type-3 buttons' packed
    /// `0x9F` red, or VERA's own lists' darker one where a box asks.
    pub disabled_rgb: [f32; 3],
}

impl BoxLook<'_> {
    pub fn new(background: Option<SkirmishShellChromeEntry>, depths: ModalDepths) -> Self {
        let body_depth = depths.text;
        BoxLook {
            background,
            depths,
            body_depth,
            covered: &[],
            disabled_rgb: SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F,
        }
    }

    /// The Skirmish family's boxes, over its open drop-down.
    pub fn skirmish(background: Option<SkirmishShellChromeEntry>) -> Self {
        BoxLook {
            background,
            depths: ModalDepths {
                background: SHELL_DROPDOWN_DEPTH - 0.00014,
                button: SHELL_DROPDOWN_DEPTH - 0.00016,
                text: SHELL_DROPDOWN_TEXT_DEPTH - 0.00013,
            },
            body_depth: SHELL_DROPDOWN_TEXT_DEPTH - 0.00012,
            covered: &[],
            disabled_rgb: SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F,
        }
    }

    /// [`Self::skirmish`] with the body at the captions' depth (the Choose
    /// Map and saved-file prompts).
    pub fn prompt(background: Option<SkirmishShellChromeEntry>) -> Self {
        let look = Self::skirmish(background);
        BoxLook {
            body_depth: look.depths.text,
            ..look
        }
    }
}

/// A box's widgets ([`ShellBox::sync`]): the gui of the controller its input
/// hits and the dialog root they hang under; none while its dialog is not up.
pub type BoxTree<'a> = Option<(&'a Gui, NodeId)>;

/// `dialog`'s widgets in `ui`'s live instance.
pub fn controller_tree(ui: &DialogController, dialog: DialogResourceId) -> BoxTree<'_> {
    ui.root_in(dialog).map(|root| (ui.gui(), root))
}

/// `shell_box` on `parts` appended to `paint`: the panel's art, when
/// `atlas` holds it, then its widgets from `tree` (body, then its buttons),
/// `pressed` telling which buttons show pushed. Without `atlas` only its
/// texts paint.
#[allow(clippy::too_many_arguments)]
fn paint_box_into(
    paint: &mut HudPaint,
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    dialogs: &DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: Option<&SkirmishShellChromeAtlas>,
    tree: BoxTree<'_>,
    shell_box: &ShellBox,
    parts: &BoxParts,
    pressed: &dyn Fn(u16) -> bool,
    look: BoxLook<'_>,
) {
    if let Some(atlas) = atlas {
        paint.draw(Material::Controls, |out, _| {
            out.extend(paint_modal_sprites(
                look.background,
                type3_button_frames(atlas),
                parts.dialog,
                &[],
                parts.scale,
                look.depths,
            ))
        });
    }
    let Some((gui, root)) = tree else {
        return;
    };
    let pressed_of = |id: i32| Some(u16::try_from(id).is_ok_and(pressed));
    let style = GuiStyle {
        buttons: ButtonArt::ModalBox,
        pressed_of: Some(&pressed_of),
        rgb: SHELL_TEXT_RGB_ENABLED,
        shell_box: Some(BoxStyle {
            depths: look.depths,
            body_depth: look.body_depth,
            disabled_rgb: look.disabled_rgb,
        }),
        ..GuiStyle::default()
    };
    let (scale, covered) = (parts.scale, look.covered);
    let body_start = paint.texts.len();
    if let Some(body) = body_node(gui, root) {
        paint_gui_into(
            paint, ime, bit_font, shell_art, dialogs, rules, strings, atlas, gui, body, scale,
            covered, style,
        );
    }
    if parts.natural_wrap
        && let Some(atlas) = atlas
        && let Some(white) = atlas.white_pixel
        && let Some(rect) = body_text_scrim(&paint.texts[body_start..], bit_font.raster(), parts)
    {
        let depth = (look.depths.background + look.depths.button) * 0.5;
        paint.draw(Material::Controls, |out, _| {
            out.push(crate::render::shell_paint::wide_shade(
                white, rect, 0.58, depth,
            ));
        });
    }
    // Only the box's own buttons, each once: a host's dialog may hold more
    // (a list, the verify's boxes), and the hidden IDOK may share an id.
    let mut painted = 0u64;
    for &node in gui.tree().children(root).unwrap_or_default() {
        let id = gui.id_of(node).and_then(|id| u16::try_from(id).ok());
        let index = id.and_then(|id| shell_box.buttons.iter().position(|b| b.id == id));
        let Some(bit) = index.and_then(|index| 1u64.checked_shl(index as u32)) else {
            continue;
        };
        if painted & bit == 0 {
            painted |= bit;
            paint_gui_into(
                paint, ime, bit_font, shell_art, dialogs, rules, strings, atlas, gui, node, scale,
                covered, style,
            );
        }
    }
}

/// Subtle dark backing behind a natural-wrap notice's text: full body width
/// with symmetric padding, top pinned to the body, bottom hugging the last
/// drawn line without crowding the buttons.
fn body_text_scrim(
    texts: &[ShellTextDraw],
    raster: TextRaster,
    parts: &BoxParts,
) -> Option<RectPx> {
    if raster.scale <= 0.0 {
        return None;
    }
    let mut max_y = f32::NEG_INFINITY;
    for text in texts {
        for instance in &text.instances {
            let y1 = (instance.position[1] + instance.size[1] - raster.origin[1]) / raster.scale
                + raster.camera[1];
            max_y = max_y.max(y1);
        }
    }
    if !max_y.is_finite() {
        return None;
    }
    let scale = parts.scale.factor();
    let pad_x = (8.0 * scale).round() as i32;
    let pad_y = (6.0 * scale).round() as i32;
    let inset = (10.0 * scale).round() as i32;
    let left = (parts.body.x - pad_x).max(parts.dialog.x + inset);
    let right = (parts.body.x + parts.body.w + pad_x).min(parts.dialog.x + parts.dialog.w - inset);
    let top = (parts.body.y - pad_y).max(parts.dialog.y + inset);
    let bottom_limit = parts
        .buttons
        .iter()
        .map(|(_, rect)| rect.y)
        .min()
        .map_or(parts.dialog.y + parts.dialog.h - inset, |button_y| {
            button_y - pad_y
        });
    let bottom = ((max_y.ceil() as i32) + pad_y).min(bottom_limit);
    let (w, h) = (right - left, bottom - top);
    (w > 0 && h > 0).then_some(RectPx::new(left, top, w, h))
}

/// `shell_box` on `parts` from its widgets in `tree`, `pressed` telling
/// which buttons show pushed. Without `atlas` only its texts paint.
pub fn paint_shell_box(
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    dialogs: &DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: Option<&SkirmishShellChromeAtlas>,
    tree: BoxTree<'_>,
    shell_box: &ShellBox,
    parts: &BoxParts,
    pressed: impl Fn(u16) -> bool,
    look: BoxLook<'_>,
) -> ModalDraw {
    let mut paint = HudPaint::default();
    paint_box_into(
        &mut paint, ime, bit_font, shell_art, dialogs, rules, strings, atlas, tree, shell_box,
        parts, &pressed, look,
    );
    ModalDraw {
        sprites: paint.take_lane(Material::Controls),
        text: paint.texts,
    }
}

/// A Skirmish-family box's draws: its sprites, its texts, and its rect,
/// which the texts queued before them give up when the host asks
/// ([`Self::push_texts`]).
pub struct SkirmishBoxDraw {
    paint: HudPaint,
    dialog: RectPx,
    raster: TextRaster,
}

impl SkirmishBoxDraw {
    /// Its sprites after `out`'s.
    pub fn push_sprites(&mut self, out: &mut Vec<SpriteInstance>) {
        self.paint.drain_lane(Material::Controls, out);
    }

    /// Its texts after `out`'s, which give up the box's rect first when
    /// `exclude_under`.
    pub fn push_texts(&mut self, out: &mut Vec<ShellTextDraw>, exclude_under: bool) {
        if exclude_under {
            super::text::exclude_text_under(out, self.dialog, self.raster);
        }
        out.append(&mut self.paint.texts);
    }
}

/// A Skirmish-family box's rects at retail size in a `w`x`h` window.
pub fn skirmish_parts(shell_box: &ShellBox, (w, h): (i32, i32)) -> BoxParts {
    shell_box.parts(w, h, crate::ui::shell::geom::RETAIL_SCALE)
}

/// A Skirmish-family box on `parts` ([`skirmish_parts`]) from its widgets
/// in `tree`, after what `paint` holds: over a solid panel when its art is
/// missing.
#[allow(clippy::too_many_arguments)]
fn skirmish_box_into(
    mut paint: HudPaint,
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    dialogs: &DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: Option<&SkirmishShellChromeAtlas>,
    tree: BoxTree<'_>,
    shell_box: &ShellBox,
    parts: &BoxParts,
    pressed: &dyn Fn(u16) -> bool,
    look: BoxLook<'_>,
) -> SkirmishBoxDraw {
    if let (Some(atlas), None) = (atlas, look.background) {
        let (at, edge) = (parts.dialog, OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68);
        paint.draw(Material::Controls, |out, _| {
            push_solid_rect(
                out,
                atlas,
                at,
                SHELL_MODAL_PANEL_RGB,
                look.depths.background,
            );
            push_rect_outline(out, atlas, at, edge, SHELL_DROPDOWN_DEPTH - 0.00015);
        });
    }
    paint_box_into(
        &mut paint, ime, bit_font, shell_art, dialogs, rules, strings, atlas, tree, shell_box,
        parts, pressed, look,
    );
    SkirmishBoxDraw {
        paint,
        dialog: parts.dialog,
        raster: bit_font.raster(),
    }
}

/// A Skirmish-family box on `parts` from its widgets in `tree`
/// ([`SkirmishBoxDraw`]).
#[allow(clippy::too_many_arguments)]
pub fn skirmish_box(
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    dialogs: &DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: Option<&SkirmishShellChromeAtlas>,
    tree: BoxTree<'_>,
    shell_box: &ShellBox,
    parts: &BoxParts,
    pressed: impl Fn(u16) -> bool,
    look: BoxLook<'_>,
) -> SkirmishBoxDraw {
    let paint = HudPaint::default();
    skirmish_box_into(
        paint, ime, bit_font, shell_art, dialogs, rules, strings, atlas, tree, shell_box, parts,
        &pressed, look,
    )
}

/// [`skirmish_box`]'s sprites into `sprites` and its texts into `texts`,
/// which give up the box's rect first when `exclude_under`.
#[allow(clippy::too_many_arguments)]
pub fn push_skirmish_box(
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    dialogs: &DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: Option<&SkirmishShellChromeAtlas>,
    tree: BoxTree<'_>,
    shell_box: &ShellBox,
    parts: &BoxParts,
    pressed: impl Fn(u16) -> bool,
    look: BoxLook<'_>,
    sprites: &mut Vec<SpriteInstance>,
    (texts, exclude_under): (&mut Vec<ShellTextDraw>, bool),
) {
    let mut draw = skirmish_box(
        ime, bit_font, shell_art, dialogs, rules, strings, atlas, tree, shell_box, parts, pressed,
        look,
    );
    draw.push_sprites(sprites);
    draw.push_texts(texts, exclude_under);
}

/// The window a Skirmish-family box centres in: the render size.
pub fn render_size(renderer: &RendererState, screen: &GameScreen) -> (i32, i32) {
    (
        renderer.window_chrome_width(screen) as i32,
        renderer.window_chrome_height(screen) as i32,
    )
}

/// Use Map's two-button box over the chooser as it shows: its body and
/// captions in the current language.
pub fn choose_map_prompt_shell_box(
    maps: &Maps,
    strings: &Strings,
    prompt: &crate::ui::skirmish_shell::ChooseMapPrompt,
) -> ShellBox {
    let (body, ok) = super::text::choose_map_prompt_labels(maps, strings, prompt);
    let cancel = strings.label("GUI:Cancel", "Cancel");
    prompt.shell_box(body, ok, cancel)
}

/// Use Map's box `shell_box` ([`choose_map_prompt_shell_box`]) on `parts`
/// from its widgets on the shell controller. gamemd's eject-AI question and VERA's
/// random-map failure draw gamemd's art; VERA's map-library download boxes
/// Red Alert 2's, with how much has arrived under the text. Its texts give
/// up the box's rect.
pub fn choose_map_prompt_box(
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    dialogs: &DialogController,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: Option<&SkirmishShellChromeAtlas>,
    prompt: &crate::ui::skirmish_shell::ChooseMapPrompt,
    shell_box: &ShellBox,
    parts: &BoxParts,
) -> SkirmishBoxDraw {
    use crate::ui::skirmish_shell::ChooseMapPromptKind as Kind;
    let background = atlas.and_then(|atlas| {
        match prompt.kind {
            Kind::EjectAi | Kind::RandomMapFailed => None,
            _ => atlas.ra2_dialog_background,
        }
        .or_else(|| atlas.mode_two_dialog_background(None))
    });
    let mut paint = HudPaint::default();
    if let (Some(atlas), Kind::Downloading) = (atlas, prompt.kind)
        && let Some(progress) = maps.library().download_progress()
    {
        let track = parts.progress_track();
        let depth = BoxLook::skirmish(None).depths.button;
        let (white, rgb) = (atlas.white_pixel, super::SHELL_LABEL_TEXT_RGB);
        paint.draw(Material::Controls, |out, _| {
            super::gui_paint::push_progress(out, white, track, rgb, progress, depth)
        });
    }
    // Its widgets' captured button keeps its pushed look off the pointer too.
    let controller = dialogs;
    let held = crate::ui::shell::menu_page::pressed_id(controller, shell_box.dialog);
    let pressed = |id| held == Some(id);
    let look = BoxLook::prompt(background);
    let tree = controller_tree(controller, shell_box.dialog);
    skirmish_box_into(
        paint, ime, bit_font, shell_art, dialogs, rules, strings, atlas, tree, shell_box, parts,
        &pressed, look,
    )
}

#[cfg(all(test, tests_app_frontend_render))]
mod tests {
    use super::*;
    use crate::render::shell_text::{TextRect, draw_in_rect_scaled};
    use crate::ui::shell::geom::ShellAlign;

    #[test]
    fn skirmish_box_draw_push_texts_excludes_underlying_in_font_raster() {
        let font = crate::render::bit_font::tests::make_test_font(&[(b'A' as u16, 6)], 4);
        let raster = TextRaster {
            scale: 2.0,
            origin: [32.0, 16.0],
            camera: [0.0, 0.0],
        };
        font.set_raster(raster);

        let shell_box = ShellBox::message(
            "Delete saved game?".into(),
            "Yes".into(),
            "No".into(),
            String::new(),
        );
        let parts = skirmish_parts(&shell_box, (800, 600));
        // An underlying saved-game list row sitting squarely under the confirmation dialog,
        // plus a wider row extending past the dialog's left edge.
        let covered_row = RectPx::new(
            parts.dialog.x + 20,
            parts.dialog.y + 30,
            (parts.dialog.w - 40).max(16),
            18,
        );
        let partial_row = RectPx::new((parts.dialog.x - 40).max(0), parts.dialog.y + 60, 80, 18);
        let mut texts = vec![
            draw_in_rect_scaled(
                &font,
                "AAA",
                TextRect::of(covered_row),
                SHELL_TEXT_RGB_ENABLED,
                ShellAlign::NONE,
                [0.0, 0.0],
                super::super::SHELL_CONTROL_TEXT_DEPTH,
                1.0,
            ),
            draw_in_rect_scaled(
                &font,
                "AAA",
                TextRect::of(partial_row),
                SHELL_TEXT_RGB_ENABLED,
                ShellAlign::NONE,
                [0.0, 0.0],
                super::super::SHELL_CONTROL_TEXT_DEPTH,
                1.0,
            ),
        ];

        let ime = ImeState::default();
        let shell_art = ShellArt::default();
        let mut dialogs = DialogController::default();
        let root = dialogs
            .gui_mut()
            .create(vera20k_gui::NodeKind::Dialog, None)
            .unwrap();
        crate::ui::shell::page::ensure_built(dialogs.gui_mut(), root, || shell_box.nodes());
        shell_box.sync(dialogs.gui_mut(), root, &parts);
        let strings = Strings::new(None);
        let mut draw = skirmish_box(
            &ime,
            &font,
            &shell_art,
            &dialogs,
            None,
            &strings,
            None,
            Some((dialogs.gui(), root)),
            &shell_box,
            &parts,
            |_| false,
            BoxLook::prompt(None),
        );
        let expected_box_texts = draw.paint.texts.len();
        assert!(
            expected_box_texts > 0,
            "synced dialog must emit its own text"
        );
        draw.push_texts(&mut texts, true);

        // Covered row is dropped; partial row keeps only the strip left of the dialog;
        // the box's own texts are appended intact afterward.
        let dialog_left = (raster.origin[0] + parts.dialog.x as f32 * raster.scale).round() as u32;
        assert_eq!(texts.len(), 1 + expected_box_texts);
        assert_eq!(texts[0].scissor.x + texts[0].scissor.w, dialog_left);
    }

    #[test]
    fn readable_notice_draws_unsqueezed_text_with_bounded_scrim() {
        let glyphs: Vec<_> = (0x20u16..0x7fu16).map(|cp| (cp, 6)).collect();
        let font = crate::render::bit_font::tests::make_test_font(&glyphs, 4);
        let body = "Loading Failed\n\nrulesmd.ini: Included file 'rules_minimap_terrain_colors.ini' is missing";
        let shell_box = ShellBox::readable_notice(body.into(), "OK".into());
        let parts = skirmish_parts(&shell_box, (800, 600));

        let ime = ImeState::default();
        let shell_art = ShellArt::default();
        let mut dialogs = DialogController::default();
        let root = dialogs
            .gui_mut()
            .create(vera20k_gui::NodeKind::Dialog, None)
            .unwrap();
        crate::ui::shell::page::ensure_built(dialogs.gui_mut(), root, || shell_box.nodes());
        shell_box.sync(dialogs.gui_mut(), root, &parts);
        let strings = Strings::new(None);
        let draw = paint_shell_box(
            &ime,
            &font,
            &shell_art,
            &dialogs,
            None,
            &strings,
            None,
            Some((dialogs.gui(), root)),
            &shell_box,
            &parts,
            |_| false,
            BoxLook::new(
                None,
                ModalDepths {
                    background: 0.00050,
                    button: 0.00045,
                    text: 0.00040,
                },
            ),
        );
        let scrim = body_text_scrim(&draw.text[..1], font.raster(), &parts).expect("scrim rect");
        let ok = parts.button(0);
        assert_eq!(scrim.x, parts.dialog.x + 16);
        assert_eq!(scrim.x + scrim.w, parts.dialog.x + parts.dialog.w - 16);
        assert_eq!(scrim.y, parts.dialog.y + 18);
        assert!(scrim.y + scrim.h <= ok.y - 6);
        assert!(scrim.h < parts.body.h, "short notice scrim hugs its lines");

        let line_count = draw.text[0]
            .instances
            .iter()
            .map(|inst| inst.position[1].round() as i32)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        assert!(line_count >= 3, "expected header, blank row, and wrapped detail");
        assert!(body_text_scrim(&[], font.raster(), &parts).is_none());

        // Non-native raster coordinates map back cleanly and tall content clamps above OK.
        let scaled_parts = crate::app::frontend::shell_layout::shell_box_parts_at(
            (1920, 1080),
            &shell_box,
        );
        let scaled_raster = TextRaster {
            scale: 2.0,
            origin: [16.0, 24.0],
            camera: [4.0, 8.0],
        };
        let overflow_y = (scaled_parts.dialog.y + scaled_parts.dialog.h + 40) as f32;
        let overflow = [ShellTextDraw {
            instances: vec![SpriteInstance {
                position: scaled_raster.point([scaled_parts.body.x as f32, overflow_y]),
                size: [12.0 * scaled_raster.scale, 16.0 * scaled_raster.scale],
                ..Default::default()
            }],
            scissor: crate::render::shell_text::ScissorRect::default(),
        }];
        let clamped = body_text_scrim(&overflow, scaled_raster, &scaled_parts).expect("clamped");
        let pad_y = (6.0 * scaled_parts.scale.factor()).round() as i32;
        assert_eq!(clamped.y + clamped.h, scaled_parts.button(0).y - pad_y);
        assert!(clamped.w > 0 && clamped.h > 0);
    }
}
