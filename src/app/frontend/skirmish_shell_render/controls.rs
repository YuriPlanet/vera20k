//! Owner-draw control sprite helpers for the skirmish shell renderer.
//!
//! Contains NewEdit chrome, checkboxes, trackbars, combo faces,
//! and ComboDropWin popup sprite construction.

use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::shell_text::{self, ShellTextDraw};
use crate::render::skirmish_shell_chrome::{
    ControlChrome, SkirmishShellChromeAtlas, SkirmishShellChromeEntry,
};
use crate::rules::ruleset::RuleSet;
use crate::ui::shell::geom::{ShellAlign, ShellScale};
use crate::ui::skirmish_shell::{
    DropdownScrollbarPart, RectPx, checkbox_icon_rect, combo_arrow_rect, combo_face_rect,
    combo_swatch_rect,
};
use vera20k_gui::shell::trackbar::{PLAQUE_RESERVE, THUMB_W};

use super::chrome::{
    push_entry, push_entry_fitted, push_entry_grown, push_entry_sliced, push_entry_top_clipped,
    push_entry_wrapped_centered, push_ownerdraw_two_pixel_bevel_frame,
    push_ownerdraw_two_pixel_bevel_frame_px, push_solid_rect, push_solid_rect_px,
    push_tinted_entry,
};
use super::{
    OWNERDRAW_SELECTED_RGB_FROM_DAT_00AC4604_PACKED_000000FF, SHELL_CONTROL_DEPTH,
    SHELL_DROPDOWN_BG_RGB_PENDING_COMBODROPWIN_SOURCE_CAPTURE, SHELL_DROPDOWN_DEPTH,
    SHELL_EDIT_CARET_DEPTH, SHELL_EDIT_FRAME_DEPTH, SHELL_LABEL_TEXT_RGB,
    SHELL_SCROLLBAR_TRACK_RGB_PENDING_SCROLLBAR_SOURCE_CAPTURE, SHELL_SWATCH_DEPTH,
};

/// Original61E700 group and6208F0 plain frames both use two bevel rings and
/// averaged mixed corners. A group's top edge leaves the native caption gap.
pub fn frame_segments(
    rect: RectPx,
    caption_width: Option<i32>,
    outer_light: bool,
) -> Vec<(RectPx, [u8; 3])> {
    let light = [0xc5, 0xbe, 0xa7];
    let dark = [0x80, 0x7a, 0x68];
    let mixed = [0xa2, 0x9c, 0x87];
    let mut out = Vec::new();
    for ring in 0..2 {
        let l = rect.x + ring;
        let t = rect.y + ring;
        let r = rect.x + rect.w - ring - 1;
        let b = rect.y + rect.h - ring - 1;
        let (tl, br) = if outer_light == (ring == 0) {
            (light, dark)
        } else {
            (dark, light)
        };
        if let Some(width) = caption_width.filter(|width| *width > 0) {
            out.push((RectPx::new(l, t, rect.x + 8 - l + 1, 1), tl));
            let start = rect.x + width + 12;
            out.push((RectPx::new(start, t, (r - start + 1).max(0), 1), tl));
        } else {
            out.push((RectPx::new(l, t, r - l, 1), tl));
        }
        out.push((RectPx::new(l, t + 1, 1, b - t), tl));
        out.push((RectPx::new(l, b, r - l + 1, 1), br));
        out.push((RectPx::new(r, t + 1, 1, (b - t - 1).max(0)), br));
        out.push((RectPx::new(r, t, 1, 1), mixed));
        out.push((RectPx::new(l, b, 1, 1), mixed));
    }
    out
}

/// Original61E700's group window split: the frame starts half a font cell
/// below the window top, and the caption sits 10px in, one cell tall.
/// Derive both rectangles in authored pixels before mapping them to the window,
/// so the caption's clip and the frame grow together. `cell_height` is unscaled.
pub fn group_box_geometry(
    group: RectPx,
    cell_height: i32,
    scale: ShellScale,
) -> (RectPx, RectPx) {
    let top = cell_height / 2;
    (
        scale.derive_rect(group, |group| {
            RectPx::new(group.x, group.y + top, group.w, group.h - top)
        }),
        scale.derive_rect(group, |group| {
            RectPx::new(group.x + 10, group.y, group.w - 10, cell_height)
        }),
    )
}

/// Paint the shared61E700/6208F0 bevel from a window-space frame. Caption
/// width is in authored pixels; map each ring and its gap to the window once.
pub fn push_group_or_plain_frame(
    out: &mut Vec<SpriteInstance>,
    white_pixel: Option<SkirmishShellChromeEntry>,
    rect: RectPx,
    caption_width: Option<i32>,
    outer_light: bool,
    scale: ShellScale,
) {
    let rect = if scale.is_unscaled() {
        rect
    } else {
        scale.base_rect(rect)
    };
    for (index, (rect, rgb)) in frame_segments(rect, caption_width, outer_light)
        .into_iter()
        .enumerate()
    {
        push_solid_rect_px(
            out,
            white_pixel,
            scale.scale_rect(rect),
            rgb.map(|c| f32::from(c) / 255.0),
            SHELL_CONTROL_DEPTH - index as f32 * 0.0000001,
        );
    }
}

/// A NewEdit's frame, caret and text, as NewEdit__DrawTextAndCaret
/// `0x00623880` paints them in BB, BC/BD, C2/C9 and `0x10F`: the frame two
/// pixels round `rect`, the text inside it from the first visible unit, and
/// an open IME composition spliced in at the caret in the composition colour
/// (`app::input::ime`), the rest in `rgb`.
#[allow(clippy::too_many_arguments)]
pub fn push_new_edit(
    controls: &mut Vec<SpriteInstance>,
    texts: &mut Vec<ShellTextDraw>,
    atlas: &SkirmishShellChromeAtlas,
    font: &BitFont,
    edit: &vera20k_gui::shell::new_edit::NewEdit,
    composition: Option<(&[u16], usize)>,
    rect: RectPx,
    caret_visible: bool,
    rgb: [f32; 3],
    text_depth: f32,
    frame_right_px: i32,
    scale: ShellScale,
) {
    let frame = scale.derive_rect(rect, |r| RectPx::new(r.x - 2, r.y - 2, r.w + 5, r.h + 5));
    let frame = RectPx::new(frame.x, frame.y, frame.w + frame_right_px, frame.h);
    let field = scale.derive_rect(rect, |r| RectPx::new(r.x + 2, r.y, r.w - 1, r.h + 1));
    let (rects, look) = ((frame, field), (caret_visible, rgb, text_depth));
    push_framed_edit(
        controls,
        texts,
        atlas,
        font,
        edit,
        composition,
        rects,
        look,
        scale,
    );
}

/// [`push_new_edit`] with the frame and the text field given (a framed
/// edit's `TextInset`); `caret` shows the caret, `rgb` and `depth` the text.
#[allow(clippy::too_many_arguments)]
pub fn push_framed_edit(
    controls: &mut Vec<SpriteInstance>,
    texts: &mut Vec<ShellTextDraw>,
    atlas: &SkirmishShellChromeAtlas,
    font: &BitFont,
    edit: &vera20k_gui::shell::new_edit::NewEdit,
    composition: Option<(&[u16], usize)>,
    (frame, field): (RectPx, RectPx),
    (caret, rgb, text_depth): (bool, [f32; 3], f32),
    scale: ShellScale,
) {
    let available = (scale.base_rect(field).w - 2).max(0) as u32;
    let composed = composition.map(|(units, cursor)| {
        edit.with_composition(units, cursor, available, |text| font.text_width(text))
    });
    let (view, composed_units) = match &composed {
        Some((view, units)) => (view, units.clone()),
        None => (edit, 0..0),
    };
    push_ownerdraw_two_pixel_bevel_frame(controls, atlas, frame, SHELL_EDIT_FRAME_DEPTH);
    if caret {
        let depth = SHELL_EDIT_CARET_DEPTH;
        push_new_edit_caret(controls, atlas, font, view, field, depth, scale);
    }
    let first = view.first_visible_unit.min(view.units.len());
    let (start, end) = (
        composed_units.start.max(first),
        composed_units.end.max(first),
    );
    let composition_rgb = crate::app::types::COMPOSITION_RGB.map(|c| f32::from(c) / 255.0);
    let mut x = 0;
    for (units, rgb) in [
        (first..start, rgb),
        (start..end, composition_rgb),
        (end..view.units.len(), rgb),
    ] {
        if units.is_empty() {
            continue;
        }
        let text = view.painted_range(units.start, units.end);
        let at = scale.derive_rect(field, |f| RectPx::new(f.x + x, f.y, f.w - x, f.h));
        texts.push(shell_text::draw_in_rect_scaled(
            font,
            &text,
            shell_text::TextRect::of(at),
            rgb,
            ShellAlign::V_CENTER,
            [0.0; 2],
            text_depth,
            scale.factor(),
        ));
        x += font.text_width(&text) as i32;
    }
}

/// The NewEdit caret alone, for an editor painted inside another control's
/// face (the WOL login's editable combo).
pub fn push_new_edit_caret(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    font: &BitFont,
    editor: &vera20k_gui::shell::new_edit::NewEdit,
    text: RectPx,
    depth: f32,
    scale: ShellScale,
) {
    if !editor.focused {
        return;
    }
    let field = scale.base_rect(text);
    let caret = editor.caret.min(editor.units.len());
    let start = editor.first_visible_unit.min(caret);
    let prefix = editor.painted_range(start, caret);
    let x = field.x + font.text_width(&prefix) as i32;
    if x < field.x + field.w {
        push_solid_rect(
            out,
            atlas,
            scale.scale_rect(RectPx::new(x, field.y + 2, 2, (field.h - 4).max(1))),
            SHELL_LABEL_TEXT_RGB,
            depth,
        );
    }
}

/// The native columns a 3-sliced combo face keeps at its left and right
/// ends (the right one holds the arrow's bevel).
const SLICED_FACE_CAPS: (i32, i32) = (8, 12);

pub fn combo_face_entry(
    chrome: &ControlChrome,
    rect: RectPx,
    scale: ShellScale,
) -> Option<SkirmishShellChromeEntry> {
    combo_face_by_width(chrome, scale.base_rect(rect).w)
}

/// The combo face art authored `width` wide.
fn combo_face_by_width(chrome: &ControlChrome, width: i32) -> Option<SkirmishShellChromeEntry> {
    match width {
        249 => chrome.combo_face_249,
        207 => chrome.combo_face_207,
        180 => chrome.combo_face_180,
        150 => chrome.combo_face_150,
        151 => chrome.combo_face_151,
        118 => chrome.combo_face_118,
        42 => chrome.combo_face_42,
        39 => chrome.combo_face_39,
        213 => chrome.combo_face_213,
        117 => chrome.combo_face_117,
        44 => chrome.combo_face_44,
        38 => chrome.combo_face_38,
        _ => None,
    }
}

/// The widest face art that still fits `rect`'s base width, for a cell no
/// face was authored for: its bevel ends are kept and its middle stretched
/// ([`push_entry_sliced`]).
fn combo_face_entry_fitting(
    chrome: &ControlChrome,
    rect: RectPx,
    scale: ShellScale,
) -> Option<SkirmishShellChromeEntry> {
    const WIDTHS: [i32; 12] = [249, 213, 207, 180, 151, 150, 118, 117, 44, 42, 39, 38];
    let width = scale.base_rect(rect).w;
    WIDTHS
        .into_iter()
        .filter(|authored| *authored <= width)
        .find_map(|authored| combo_face_by_width(chrome, authored))
        // The compact room cells can shrink below the narrowest retail
        // face. Keep the field at every width by slicing the 38px face too;
        // its bevel caps share the available pixels when the cell is tighter.
        .or_else(|| combo_face_by_width(chrome, 38))
}

pub fn push_scrollbar_thumb(
    out: &mut Vec<SpriteInstance>,
    chrome: &ControlChrome,
    rect: RectPx,
    scale: ShellScale,
    depth: f32,
) {
    let top_h = chrome
        .scrollbar_thumb_top
        .map(|entry| scale.art_size(entry.pixel_size[0], entry.pixel_size[1])[1].round() as i32)
        .unwrap_or(0);
    let bottom_h = chrome
        .scrollbar_thumb_bottom
        .map(|entry| scale.art_size(entry.pixel_size[0], entry.pixel_size[1])[1].round() as i32)
        .unwrap_or(0);
    if let Some(top) = chrome.scrollbar_thumb_top {
        push_entry_grown(out, top, rect.x, rect.y, scale, depth);
    }
    if let Some(bottom) = chrome.scrollbar_thumb_bottom {
        push_entry_grown(
            out,
            bottom,
            rect.x,
            rect.y + rect.h - bottom_h,
            scale,
            depth,
        );
    }
    if let Some(mid) = chrome.scrollbar_thumb_mid {
        let mid_y = rect.y + top_h;
        let mid_h = rect.h - top_h - bottom_h;
        if mid_h > 0 {
            push_entry(out, mid, RectPx::new(rect.x, mid_y, rect.w, mid_h), depth);
        }
    }
}

pub fn scrollbar_arrow_entry(
    released: Option<SkirmishShellChromeEntry>,
    pressed: Option<SkirmishShellChromeEntry>,
    is_pressed: bool,
) -> Option<SkirmishShellChromeEntry> {
    if is_pressed {
        pressed.or(released)
    } else {
        released
    }
}

/// YR's eight lobby colours' fixed owner-draw swatches.
///
/// The active native initializer copies these eight packed RGB values from
/// `0x008316A8`; gameplay `[Colors]` schemes do not feed this UI table.
const SKIRMISH_SWATCH_RGB: [[u8; 3]; 8] = [
    [221, 226, 13],
    [255, 25, 25],
    [42, 116, 226],
    [62, 209, 46],
    [255, 160, 25],
    [50, 215, 230],
    [149, 40, 189],
    [255, 154, 235],
];

/// Resolve a selectable lobby colour priority to its owner-draw swatch.
///
/// YR's eight read the fixed table whatever `rules` hold. gamemd has no
/// swatch for VERA's extra colours, so theirs is the colour gamemd prints
/// their House's text in: the scheme's own H,S,V (`house_text_rgb`). Anything
/// else has no player swatch.
fn lobby_swatch_rgb(rules: Option<&RuleSet>, index: usize) -> Option<[u8; 3]> {
    SKIRMISH_SWATCH_RGB.get(index).copied().or_else(|| {
        let rules = rules?;
        let priority = i32::try_from(index).ok()?;
        let colors = rules.skirmish_colors();
        colors.is_lobby_priority(priority).then(|| {
            crate::rules::house_colors::house_text_rgb(
                &rules.color_schemes,
                crate::rules::house_colors::HouseColorIndex(
                    colors.entry_for_priority(priority) as u8
                ),
            )
        })
    })
}

pub fn house_color_tint(rules: Option<&RuleSet>, index: usize) -> [f32; 3] {
    lobby_swatch_rgb(rules, index)
        .unwrap_or([96, 96, 96])
        .map(|v| f32::from(v) / 255.0)
}

/// Hue in degrees round the RGB colour wheel. Very low saturation has no
/// useful hue; near-grey swatches share a separate family.
fn swatch_hue(rgb: [u8; 3]) -> Option<i32> {
    let [r, g, b] = rgb.map(i32::from);
    let high = r.max(g).max(b);
    let chroma = high - r.min(g).min(b);
    if 8 * chroma <= high {
        return None;
    }
    let hue = if r == high {
        60 * (g - b) / chroma
    } else if g == high {
        120 + 60 * (b - r) / chroma
    } else {
        240 + 60 * (r - g) / chroma
    };
    Some(hue.rem_euclid(360))
}

/// Each seat votes for the closest of the eight lobby swatch hues or grey.
/// The caption takes the mean colour of the strict majority's swatches or,
/// with no majority, of every seat's.
pub fn team_caption_tint(rules: Option<&RuleSet>, colors: &[u8]) -> Option<[f32; 3]> {
    const GREY: usize = SKIRMISH_SWATCH_RGB.len();
    let hues = SKIRMISH_SWATCH_RGB.map(|rgb| swatch_hue(rgb).unwrap_or_default());
    let mut families = [(0usize, [0u32; 3]); GREY + 1];
    let mut every = (0usize, [0u32; 3]);
    for &priority in colors {
        let Some(rgb) = lobby_swatch_rgb(rules, usize::from(priority)) else {
            continue;
        };
        let family = swatch_hue(rgb)
            .and_then(|hue| {
                (0..hues.len()).min_by_key(|&i| {
                    let gap = (hue - hues[i]).abs();
                    gap.min(360 - gap)
                })
            })
            .unwrap_or(GREY);
        for (count, sum) in [&mut families[family], &mut every] {
            *count += 1;
            for (channel, value) in sum.iter_mut().zip(rgb) {
                *channel += u32::from(value);
            }
        }
    }
    // Team Colors gives each player on a team a hue of its own from the
    // team's range, so a team of two or more holds no majority: its caption
    // mixes every seat's swatch, warm or cool as the range is.
    let votes = every.0;
    let (count, sum) = families
        .into_iter()
        .find(|(count, _)| *count > votes / 2)
        .unwrap_or(every);
    if count == 0 {
        return None;
    }
    let mut rgb = sum.map(|v| v as f32 / (255.0 * count as f32));
    // First raise the value of dark shades (such as navy) keeping their saturation.
    // Mix in white only when the hue itself is too dark for the small text.
    let mut luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    const MIN_LUMA: f32 = 0.55;
    if luma > 0.0 && luma < MIN_LUMA {
        let peak = rgb[0].max(rgb[1]).max(rgb[2]);
        let gain = (MIN_LUMA / luma).min(1.0 / peak);
        rgb = rgb.map(|v| v * gain);
        luma *= gain;
    }
    if luma < MIN_LUMA {
        let white = (MIN_LUMA - luma) / (1.0 - luma);
        rgb = rgb.map(|v| v + (1.0 - v) * white);
    }
    Some(rgb)
}

/// The value plaque of `ShellTrackbar__WndProc`'s paint
/// (`0x0061DE92..0x0061E008`): TROFM through `0x006BA3E0` into the 50 columns
/// `{x + W - 49, y - 1}` at TROFM's own height, which shows TROFM's middle
/// columns and none of its red edge rows past the frames; TROFL at the
/// plaque's left, TROFR at `x + W + 1 - its width`, both at `y - 1`.
pub fn paint_trackbar_plaque(
    out: &mut Vec<SpriteInstance>,
    chrome: &ControlChrome,
    rect: RectPx,
    depth: f32,
    scale: ShellScale,
) {
    // The plaque's offsets are authored numbers, so they are computed on the
    // window's base rect and each piece is stretched into device space. That
    // keeps the art on the same rect as [`value_text_rect`].
    let base = scale.base_rect(rect);
    let x = base.x + base.w - (PLAQUE_RESERVE - 1);
    let y = base.y - 1;
    if let Some(mid) = chrome.trackbar_plaque_mid_trofm {
        let h = mid.pixel_size[1].round() as i32;
        push_entry_wrapped_centered(
            out,
            mid,
            scale.scale_rect(RectPx::new(x, y, PLAQUE_RESERVE, h)),
            scale,
            depth,
        );
    }
    if let Some(left) = chrome.trackbar_plaque_left_trofl {
        push_entry(
            out,
            left,
            scale.scale_rect(RectPx::new(
                x,
                y,
                left.pixel_size[0].round() as i32,
                left.pixel_size[1].round() as i32,
            )),
            depth - 0.00001,
        );
    }
    if let Some(right) = chrome.trackbar_plaque_right_trofr {
        let w = right.pixel_size[0].round() as i32;
        push_entry(
            out,
            right,
            scale.scale_rect(RectPx::new(
                base.x + base.w + 1 - w,
                y,
                w,
                right.pixel_size[1].round() as i32,
            )),
            depth - 0.00001,
        );
    }
}

/// Render-side per-control paint state for the Slice 4 dispatch seam (O1: a
/// data-enum match like `ButtonPolicy`, NOT a trait). One variant per painted
/// control kind (mirrors `ui::shell::ControlKind`); each carries only the RESOLVED
/// per-control STATE (a checkbox's checked flag, a trackbar's thumb pixel offset) +
/// its rect — `paint_control` looks the glyphs up itself from the `ControlChrome`
/// subset (the atlas-taking seam shape). App-layer because the emitters + skirmish
/// layout live here (`render/` must not depend on the app layer, so the seam can't
/// sit in `render/shell_paint.rs` as the original draft assumed). 4A lands
/// `Checkbox`; 4B adds `Trackbar`; 4C adds the collapsed `Combo` face; 4D adds the
/// shared `ScrollBar` (combo dropdown + choose-map listbox); later steps add listbox arms.
pub enum ControlPaint {
    Checkbox {
        checked: bool,
        rect: RectPx,
    },
    /// A checkbox in dual-state mode (message 0x4E5) or disabled: Diplomacy
    /// 0x73's Allies and Chat boxes.
    StatefulCheckbox {
        face: crate::ui::shell::checkbox::CheckboxFace,
        disabled: bool,
        rect: RectPx,
    },
    /// A trackbar window with its thumb's window-relative left edge
    /// ([`vera20k_gui::shell::trackbar::TrackbarRange::thumb_left`]). `plaque` is off where
    /// the owner sends `0x4AC` with 0 (Options Detail/Difficulty/Scroll, BBB).
    /// `disabled` is the window's `WS_DISABLED` style (`0x0061E0B0`).
    Trackbar {
        rect: RectPx,
        thumb_left: i32,
        plaque: bool,
        disabled: bool,
    },
    Combo {
        rect: RectPx,
        swatch: Option<[f32; 3]>,
        open: bool,
        disabled: bool,
        /// The swatch is a 12x12 chip in the field, not the field stretched.
        square_swatch: bool,
        /// The chip's ring colour while the cell is lit.
        ring: Option<[f32; 3]>,
        /// 3-slice the face art that fits, instead of stretching one face.
        slice_face: bool,
    },
    ScrollBar {
        scrollbar: RectPx,
        thumb: RectPx,
        pressed_part: Option<DropdownScrollbarPart>,
    },
}

/// Slice 4 paint seam: emit one control, selecting the emitter by `ControlPaint`
/// variant (the per-control-kind dispatch) and resolving its glyphs from the
/// `ControlChrome` subset. Re-homes what were direct per-family emitter calls into
/// one match; emission ORDER (entry / rect / depth) is byte-identical to the
/// pre-seam code.
pub fn paint_control(
    out: &mut Vec<SpriteInstance>,
    chrome: &ControlChrome,
    paint: ControlPaint,
    scale: ShellScale,
) {
    match paint {
        ControlPaint::Checkbox { checked, rect } => {
            let face = if checked {
                crate::ui::shell::checkbox::CheckboxFace::Checked
            } else {
                crate::ui::shell::checkbox::CheckboxFace::Unchecked
            };
            paint_checkbox_face(out, chrome, face, false, rect, scale);
        }
        ControlPaint::StatefulCheckbox {
            face,
            disabled,
            rect,
        } => paint_checkbox_face(out, chrome, face, disabled, rect, scale),
        ControlPaint::Trackbar {
            rect,
            thumb_left,
            plaque,
            disabled,
        } => {
            // The paint blits the plaque and the thumb, then draws two
            // adjacent border-2 frames; the frame entry includes their
            // two-pixel outside expansion. TRAKGRIP goes through a plain
            // blit into `{x + thumb_left, y, 12, H}`, so a shorter window
            // clips it rather than scaling it.
            if plaque {
                paint_trackbar_plaque(out, chrome, rect, SHELL_CONTROL_DEPTH, scale);
            }
            if let Some(thumb) = chrome.trackbar_thumb_trakgrip {
                let before = out.len();
                push_entry_top_clipped(
                    out,
                    thumb,
                    RectPx::new(
                        rect.x + thumb_left,
                        rect.y,
                        (THUMB_W as f32 * scale.factor()).round() as i32,
                        rect.h,
                    ),
                    scale.factor(),
                    SHELL_CONTROL_DEPTH - 0.00002,
                );
                // A disabled window darkens the thumb rect with the overlay
                // alpha (`0x0061E0B0..0x0061E0D4`). RESIDUAL: native also
                // darkens the backdrop under TRAKGRIP's transparent texels.
                // Only the thumb's own quad: a clipped-away thumb pushes
                // none, and what is before it in `out` is not the thumb's.
                if disabled {
                    for sprite in &mut out[before..] {
                        sprite.tint = [DISABLED_OVERLAY_KEEP; 3];
                    }
                }
            }
            let base = scale.base_rect(rect);
            if let Some(frame) = crate::render::skirmish_shell_chrome::drawn_trackbar_frame_slot(
                plaque, base.w, base.h, scale,
            )
            .and_then(|slot| chrome.trackbar_frames[slot])
            {
                push_entry(
                    out,
                    frame,
                    scale.scale_rect(RectPx::new(
                        base.x - 2,
                        base.y - 2,
                        frame.pixel_size[0].round() as i32,
                        frame.pixel_size[1].round() as i32,
                    )),
                    SHELL_CONTROL_DEPTH - 0.00003,
                );
            }
        }
        ControlPaint::Combo {
            rect,
            swatch,
            open,
            disabled,
            square_swatch,
            ring,
            slice_face,
        } => {
            // Emission order preserved byte-for-byte from the pre-seam
            // push_combo_face: face glyph → swatch (color faces only) → arrow, at
            // the same depths. The caller resolves the swatch RGB so the arm stays
            // chrome-only.
            if slice_face {
                // The face keeps its bevel ends at any cell width.
                if let Some(face) = combo_face_entry_fitting(chrome, rect, scale) {
                    let face_rect = combo_face_rect(rect, scale);
                    push_entry_sliced(
                        out,
                        face,
                        face_rect,
                        (SLICED_FACE_CAPS.0, SLICED_FACE_CAPS.1),
                        scale,
                        SHELL_CONTROL_DEPTH,
                    );
                }
            } else if let Some(face) = combo_face_entry(chrome, rect, scale) {
                push_entry(out, face, combo_face_rect(rect, scale), SHELL_CONTROL_DEPTH);
            }
            if let (Some(tint), Some(white)) = (swatch, chrome.white_pixel) {
                if square_swatch {
                    let chip = scale.derive_rect(rect, |rect| {
                        RectPx::new(rect.x + 3, rect.y + (rect.h - 12).div_euclid(2), 12, 12)
                    });
                    if let Some(ring) = ring {
                        let ring_rect = RectPx::new(chip.x - 1, chip.y - 1, chip.w + 2, chip.h + 2);
                        push_tinted_entry(out, white, ring_rect, ring, SHELL_SWATCH_DEPTH);
                    }
                    push_tinted_entry(out, white, chip, tint, SHELL_SWATCH_DEPTH);
                } else {
                    push_tinted_entry(
                        out,
                        white,
                        combo_swatch_rect(rect, scale),
                        tint,
                        SHELL_SWATCH_DEPTH,
                    );
                }
            }
            let arrow = match (disabled, open) {
                (true, true) => chrome.combo_arrow_down_gray_pressed,
                (true, false) => chrome.combo_arrow_down_gray_released,
                (false, true) => chrome.combo_arrow_down_pressed,
                (false, false) => chrome.combo_arrow_down_released,
            };
            if let Some(arrow) = arrow {
                // The arrow grows with its face: the anchor and the glyph's own
                // authored box both stretch, so the gaps to the face's right and
                // top edges keep their authored size in stretched pixels too.
                // Compared in device pixels: a face of the native height,
                // scaled and read back through `base_rect`, can come back a
                // pixel short at a fractional scale and fall into the squeezed
                // arrow below, drawn off its face's border.
                let native_face_h = scale
                    .scale_rect(RectPx::new(
                        0,
                        0,
                        0,
                        vera20k_gui::shell::combobox::COMBO_FACE_H,
                    ))
                    .h;
                if rect.h < native_face_h {
                    // Compact roster cells are shorter than a retail combo
                    // face. Fit the arrow into that row, so neither its art
                    // nor its click area intrudes into the row below.
                    let face = combo_face_rect(rect, scale);
                    let arrow_bounds = scale.derive_rect(face, |face| {
                        RectPx::new(
                            face.x + face.w - vera20k_gui::shell::combobox::COMBO_ARROW_RESERVE_W
                                + 1,
                            face.y + 1,
                            vera20k_gui::shell::combobox::COMBO_ARROW_RESERVE_W - 2,
                            (face.h - 2).max(0),
                        )
                    });
                    push_entry_fitted(
                        out,
                        arrow,
                        arrow_bounds,
                        scale,
                        SHELL_CONTROL_DEPTH - 0.00001,
                    );
                } else {
                    let arrow_rect = combo_arrow_rect(rect, scale);
                    push_entry_grown(
                        out,
                        arrow,
                        arrow_rect.x,
                        arrow_rect.y,
                        scale,
                        SHELL_CONTROL_DEPTH - 0.00001,
                    );
                }
            }
        }
        ControlPaint::ScrollBar {
            scrollbar,
            thumb,
            pressed_part,
        } => {
            // Byte-for-byte the pre-seam push_dropdown_scrollbar_instances: track fill
            // → up arrow → down arrow → thumb(top/mid/bottom) → bevel frame, at the
            // hardcoded SHELL_DROPDOWN_DEPTH offsets the shared emitter used for BOTH
            // the combo popup and the choose-map listbox.
            push_solid_rect_px(
                out,
                chrome.white_pixel,
                scrollbar,
                SHELL_SCROLLBAR_TRACK_RGB_PENDING_SCROLLBAR_SOURCE_CAPTURE,
                SHELL_DROPDOWN_DEPTH - 0.00004,
            );
            let up_entry = scrollbar_arrow_entry(
                chrome.scrollbar_arrow_up_released,
                chrome.scrollbar_arrow_up_pressed,
                pressed_part == Some(DropdownScrollbarPart::UpArrow),
            );
            if let Some(up) = up_entry {
                push_entry_grown(
                    out,
                    up,
                    scrollbar.x,
                    scrollbar.y,
                    scale,
                    SHELL_DROPDOWN_DEPTH - 0.00005,
                );
            }
            let down_entry = scrollbar_arrow_entry(
                chrome.scrollbar_arrow_down_released,
                chrome.scrollbar_arrow_down_pressed,
                pressed_part == Some(DropdownScrollbarPart::DownArrow),
            );
            if let Some(down) = down_entry {
                push_entry_grown(
                    out,
                    down,
                    scrollbar.x,
                    scrollbar.y + scrollbar.h
                        - vera20k_gui::shell::list::ListMetrics::scaled(scale).arrow_h,
                    scale,
                    SHELL_DROPDOWN_DEPTH - 0.00005,
                );
            }
            push_scrollbar_thumb(out, chrome, thumb, scale, SHELL_DROPDOWN_DEPTH - 0.00006);
            push_ownerdraw_two_pixel_bevel_frame_px(
                out,
                chrome.white_pixel,
                scrollbar,
                SHELL_DROPDOWN_DEPTH - 0.00007,
            );
        }
    }
}

#[cfg(all(test, tests_app_frontend_render))]
mod tests {
    use super::*;
    use crate::render::skirmish_shell_chrome::{TRACKBAR_FRAMES, trackbar_frame_slot};

    #[test]
    fn skirmish_swatches_match_the_native_fixed_table() {
        for (slot, rgb) in SKIRMISH_SWATCH_RGB.into_iter().enumerate() {
            let expected = [
                rgb[0] as f32 / 255.0,
                rgb[1] as f32 / 255.0,
                rgb[2] as f32 / 255.0,
            ];
            assert_eq!(house_color_tint(None, slot), expected, "slot {slot}");
        }
    }

    #[test]
    fn checkbox_paint_seam_emits_icon_at_icon_rect_with_control_depth() {
        // Draw-list assertion (Slice 4 §1.4): the per-control-kind seam emits
        // exactly one instance, at the 18x18 icon rect, at SHELL_CONTROL_DEPTH,
        // carrying the resolved checked-icon entry's uv — byte-identical to the
        // pre-seam push_checkbox_instances emission. The seam resolves the icon
        // from the ControlChrome subset itself (the atlas-taking seam shape).
        let entry = SkirmishShellChromeEntry {
            uv_origin: [0.1, 0.2],
            uv_size: [0.3, 0.4],
            pixel_size: [18.0, 18.0],
        };
        let chrome = ControlChrome {
            checkbox_checked_cce_i: Some(entry),
            ..Default::default()
        };
        let rect = RectPx::new(71, 286, 150, 16);
        let icon = checkbox_icon_rect(rect, crate::ui::shell::geom::RETAIL_SCALE);

        let mut out = Vec::new();
        paint_control(
            &mut out,
            &chrome,
            ControlPaint::Checkbox {
                checked: true,
                rect,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].position, [icon.x as f32, icon.y as f32]);
        assert_eq!(out[0].size, [icon.w as f32, icon.h as f32]);
        assert_eq!(out[0].uv_origin, entry.uv_origin);
        assert_eq!(out[0].uv_size, entry.uv_size);
        assert_eq!(out[0].depth, SHELL_CONTROL_DEPTH);

        // Missing icon → no instance (matches the pre-seam `else continue`).
        let mut empty = Vec::new();
        paint_control(
            &mut empty,
            &ControlChrome::default(),
            ControlPaint::Checkbox {
                checked: true,
                rect,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert!(empty.is_empty());
    }

    fn entry(origin: f32, width: f32, height: f32) -> SkirmishShellChromeEntry {
        SkirmishShellChromeEntry {
            uv_origin: [origin, origin + 0.01],
            uv_size: [0.2, 0.1],
            pixel_size: [width, height],
        }
    }

    #[test]
    fn trackbar_paint_places_the_native_plaque_thumb_and_frames() {
        // Retail art sizes: TROFM 114x24, TROFL 8x24, TROFR 10x24,
        // TRAKGRIP 12x22; the Skirmish Credits window 129x22.
        let mid = entry(0.1, 114.0, 24.0);
        let left = entry(0.2, 8.0, 24.0);
        let right = entry(0.3, 10.0, 24.0);
        let thumb = entry(0.4, 12.0, 22.0);
        let frame = entry(0.5, 133.0, 26.0);
        let mut chrome = ControlChrome {
            trackbar_plaque_mid_trofm: Some(mid),
            trackbar_plaque_left_trofl: Some(left),
            trackbar_plaque_right_trofr: Some(right),
            trackbar_thumb_trakgrip: Some(thumb),
            ..Default::default()
        };
        chrome.trackbar_frames[trackbar_frame_slot(true, 129, 22).unwrap()] = Some(frame);
        let rect = RectPx::new(404, 314, 129, 22);
        for thumb_left in [1, 34, 67] {
            let mut out = Vec::new();
            paint_control(
                &mut out,
                &chrome,
                ControlPaint::Trackbar {
                    rect,
                    thumb_left,
                    plaque: true,
                    disabled: false,
                },
                crate::ui::shell::geom::RETAIL_SCALE,
            );
            assert_eq!(out.len(), 5, "plaque (mid, left, right), thumb, frame");
            // TROFM's middle 50 columns (32..82) at its own height: its red
            // first and last rows land under the frames, not inside them.
            assert_eq!(out[0].position, [484.0, 313.0]);
            assert_eq!(out[0].size, [50.0, 24.0]);
            assert_eq!(out[0].uv_origin, [0.1 + 0.2 * 32.0 / 114.0, 0.11]);
            assert_eq!(out[0].uv_size, [0.2 * (50.0 / 114.0), 0.1]);
            assert_eq!(out[0].depth, SHELL_CONTROL_DEPTH);
            assert_eq!(out[1].position, [484.0, 313.0]);
            assert_eq!(out[1].size, left.pixel_size);
            assert_eq!(out[2].position, [524.0, 313.0]);
            assert_eq!(out[2].size, right.pixel_size);
            assert_eq!(out[3].position, [(404 + thumb_left) as f32, 314.0]);
            assert_eq!(out[3].size, [12.0, 22.0]);
            assert_eq!(out[3].uv_size, thumb.uv_size);
            assert_eq!(out[3].depth, SHELL_CONTROL_DEPTH - 0.00002);
            assert_eq!(out[4].position, [402.0, 312.0]);
            assert_eq!(out[4].size, frame.pixel_size);
            assert_eq!(out[4].uv_origin, frame.uv_origin);
            assert_eq!(out[4].depth, SHELL_CONTROL_DEPTH - 0.00003);
        }

        // A 21-pixel window (in-game B8) clips the 22-pixel thumb.
        let mut out = Vec::new();
        paint_control(
            &mut out,
            &chrome,
            ControlPaint::Trackbar {
                rect: RectPx::new(236, 98, 263, 21),
                thumb_left: 1,
                plaque: false,
                disabled: false,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert_eq!(out.len(), 1, "no plaque, no frame of this size");
        assert_eq!(out[0].size, [12.0, 21.0]);
        assert_eq!(out[0].uv_size, [0.2, 0.1 * (21.0 / 22.0)]);

        let mut empty = Vec::new();
        paint_control(
            &mut empty,
            &ControlChrome::default(),
            ControlPaint::Trackbar {
                rect,
                thumb_left: 1,
                plaque: true,
                disabled: false,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert!(empty.is_empty());
    }

    #[test]
    fn each_trackbar_window_takes_its_own_frame() {
        let mut chrome = ControlChrome::default();
        for (slot, &(width, height, _)) in TRACKBAR_FRAMES.iter().enumerate() {
            chrome.trackbar_frames[slot] = Some(entry(
                slot as f32 / 10.0,
                (width + 4) as f32,
                (height + 4) as f32,
            ));
        }
        for &(width, height, reserve) in &TRACKBAR_FRAMES {
            let mut out = Vec::new();
            paint_control(
                &mut out,
                &chrome,
                ControlPaint::Trackbar {
                    rect: RectPx::new(236, 98, width, height),
                    thumb_left: 1,
                    plaque: reserve > 0,
                    disabled: false,
                },
                crate::ui::shell::geom::RETAIL_SCALE,
            );
            assert_eq!(out.len(), 1, "{width}x{height}");
            assert_eq!(out[0].position, [234.0, 96.0]);
            assert_eq!(out[0].size, [(width + 4) as f32, (height + 4) as f32]);
        }
        // The resource sizes before the runtime growth have no frame.
        assert!(chrome.trackbar_frame(true, 128, 21).is_none());
        assert!(chrome.trackbar_frame(false, 180, 21).is_none());
    }

    #[test]
    fn lan_setup_layouts_resolve_and_paint_every_combo_face() {
        use crate::ui::multiplayer_setup::MultiplayerSetupLayout;

        let face = |width| SkirmishShellChromeEntry {
            uv_origin: [width as f32 / 1000.0, 0.2],
            uv_size: [0.1, 0.1],
            pixel_size: [width as f32, 24.0],
        };
        let chrome = ControlChrome {
            combo_face_151: Some(face(151)),
            combo_face_118: Some(face(118)),
            combo_face_42: Some(face(42)),
            combo_face_39: Some(face(39)),
            ..Default::default()
        };
        use crate::ui::multiplayer_setup::{SetupDialog, SetupFlavor};
        for dialog in [SetupFlavor::Lan, SetupFlavor::Wol]
            .into_iter()
            .flat_map(|flavor| {
                [false, true].map(|host| SetupDialog {
                    host,
                    flavor,
                    modern: false,
                })
            })
        {
            for (width, height, responsive) in [
                (640, 480, false),
                (800, 600, false),
                (1024, 768, false),
                (1280, 960, true),
            ] {
                let layout = MultiplayerSetupLayout::new(dialog, width, height, responsive);
                for rect in layout.combos.into_iter().flatten() {
                    let entry = combo_face_entry(&chrome, rect, layout.page.scale)
                        .expect("every BC/BD combo window must resolve an atlas face");
                    assert_eq!(
                        entry.pixel_size[0] as i32,
                        layout.page.scale.base_rect(rect).w
                    );
                    for disabled in [false, true] {
                        let mut out = Vec::new();
                        paint_control(
                            &mut out,
                            &chrome,
                            ControlPaint::Combo {
                                rect,
                                swatch: None,
                                open: false,
                                disabled,
                                square_swatch: false,
                                ring: None,
                                slice_face: false,
                            },
                            layout.page.scale,
                        );
                        assert_eq!(out.len(), 1, "missing BC/BD face at {rect:?}");
                        assert_eq!(out[0].uv_origin, entry.uv_origin);
                        let target = combo_face_rect(rect, layout.page.scale);
                        assert_eq!(out[0].position, [target.x as f32, target.y as f32]);
                        assert_eq!(out[0].size, [target.w as f32, target.h as f32]);
                    }
                }
            }
        }
    }

    #[test]
    fn combo_face_fitting_uses_the_widest_face_that_fits() {
        let face_207 = entry(0.2, 207.0, 24.0);
        let face_213 = entry(0.3, 213.0, 24.0);
        let chrome = ControlChrome {
            combo_face_207: Some(face_207),
            combo_face_213: Some(face_213),
            ..Default::default()
        };
        let rect = RectPx::new(0, 0, 220, 24);

        assert_eq!(
            combo_face_entry_fitting(&chrome, rect, crate::ui::shell::geom::RETAIL_SCALE),
            Some(face_213),
        );
    }

    #[test]
    fn roster_combo_face_keeps_a_sliced_field_under_38_pixels() {
        let face = entry(0.2, 38.0, 24.0);
        let white = entry(0.3, 1.0, 1.0);
        let chrome = ControlChrome {
            combo_face_38: Some(face),
            white_pixel: Some(white),
            ..Default::default()
        };
        let rect = RectPx::new(10, 20, 26, 20);
        let chosen = combo_face_entry_fitting(&chrome, rect, crate::ui::shell::geom::RETAIL_SCALE)
            .expect("the narrowest face can be sliced to the compact roster cell");
        assert_eq!(chosen, face);
        let mut out = Vec::new();
        paint_control(
            &mut out,
            &chrome,
            ControlPaint::Combo {
                rect,
                swatch: Some([0.2, 0.4, 0.8]),
                open: false,
                disabled: false,
                square_swatch: true,
                ring: Some([1.0, 1.0, 1.0]),
                slice_face: true,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert_eq!(out.len(), 5, "three face slices, swatch ring and chip");
        assert_eq!(
            out.iter().take(3).map(|part| part.size[0]).sum::<f32>(),
            rect.w as f32
        );
    }

    #[test]
    fn keyboard_category_uses_its_wide_native_face() {
        let face = SkirmishShellChromeEntry {
            uv_origin: [0.4, 0.2],
            uv_size: [0.3, 0.1],
            pixel_size: [207.0, 24.0],
        };
        let chrome = ControlChrome {
            combo_face_207: Some(face),
            ..Default::default()
        };
        let mut out = Vec::new();
        paint_control(
            &mut out,
            &chrome,
            ControlPaint::Combo {
                rect: RectPx::new(95, 135, 207, 24),
                swatch: None,
                open: false,
                disabled: false,
                square_swatch: false,
                ring: None,
                slice_face: false,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].position, [95.0, 135.0]);
        assert_eq!(out[0].size, [207.0, 24.0]);
        assert_eq!(out[0].uv_origin, face.uv_origin);
    }

    #[test]
    fn combo_face_paint_seam_emits_face_swatch_arrow() {
        // Draw-list assertion (Slice 4 §1.4): the collapsed combo seam emits face
        // glyph → swatch (color faces only) → arrow variant, in the exact
        // order/positions/depths of the pre-seam push_combo_face emitter, across the
        // four face shapes — (a) color open, (b) color closed, (c) plain, (d)
        // disabled. Geometry is pinned via the same layout helpers the emitter uses.
        let face = SkirmishShellChromeEntry {
            uv_origin: [0.01, 0.02],
            uv_size: [0.03, 0.04],
            pixel_size: [150.0, 24.0],
        };
        let white = SkirmishShellChromeEntry {
            uv_origin: [0.11, 0.12],
            uv_size: [0.13, 0.14],
            pixel_size: [1.0, 1.0],
        };
        let arrow_released = SkirmishShellChromeEntry {
            uv_origin: [0.21, 0.22],
            uv_size: [0.23, 0.24],
            pixel_size: [16.0, 16.0],
        };
        let arrow_pressed = SkirmishShellChromeEntry {
            uv_origin: [0.31, 0.32],
            uv_size: [0.33, 0.34],
            pixel_size: [16.0, 16.0],
        };
        let arrow_gray_released = SkirmishShellChromeEntry {
            uv_origin: [0.41, 0.42],
            uv_size: [0.43, 0.44],
            pixel_size: [16.0, 16.0],
        };
        let arrow_gray_pressed = SkirmishShellChromeEntry {
            uv_origin: [0.51, 0.52],
            uv_size: [0.53, 0.54],
            pixel_size: [16.0, 16.0],
        };
        let chrome = ControlChrome {
            combo_face_150: Some(face),
            white_pixel: Some(white),
            combo_arrow_down_released: Some(arrow_released),
            combo_arrow_down_pressed: Some(arrow_pressed),
            combo_arrow_down_gray_released: Some(arrow_gray_released),
            combo_arrow_down_gray_pressed: Some(arrow_gray_pressed),
            ..Default::default()
        };
        // w=150 selects combo_face_150 via combo_face_entry.
        let rect = RectPx::new(176, 100, 150, 24);
        let face_rect = combo_face_rect(rect, crate::ui::shell::geom::RETAIL_SCALE);
        let swatch_rect = combo_swatch_rect(rect, crate::ui::shell::geom::RETAIL_SCALE);
        let arrow_rect = combo_arrow_rect(rect, crate::ui::shell::geom::RETAIL_SCALE);
        let tint = [0.25, 0.5, 0.75];

        let assert_face = |inst: &SpriteInstance| {
            assert_eq!(inst.position, [face_rect.x as f32, face_rect.y as f32]);
            assert_eq!(inst.size, [face_rect.w as f32, face_rect.h as f32]);
            assert_eq!(inst.uv_origin, face.uv_origin);
            assert_eq!(inst.depth, SHELL_CONTROL_DEPTH);
        };
        let assert_arrow = |inst: &SpriteInstance, entry: SkirmishShellChromeEntry| {
            assert_eq!(inst.position, [arrow_rect.x as f32, arrow_rect.y as f32]);
            assert_eq!(inst.size, entry.pixel_size);
            assert_eq!(inst.uv_origin, entry.uv_origin);
            assert_eq!(inst.depth, SHELL_CONTROL_DEPTH - 0.00001);
        };

        // (a) color face open: face → swatch → pressed arrow.
        let mut a = Vec::new();
        paint_control(
            &mut a,
            &chrome,
            ControlPaint::Combo {
                rect,
                swatch: Some(tint),
                open: true,
                disabled: false,
                square_swatch: false,
                ring: None,
                slice_face: false,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert_eq!(a.len(), 3, "face + swatch + arrow");
        assert_face(&a[0]);
        assert_eq!(a[1].position, [swatch_rect.x as f32, swatch_rect.y as f32]);
        assert_eq!(a[1].size, [swatch_rect.w as f32, swatch_rect.h as f32]);
        assert_eq!(a[1].uv_origin, white.uv_origin);
        assert_eq!(a[1].tint, tint);
        assert_eq!(a[1].depth, SHELL_SWATCH_DEPTH);
        assert_arrow(&a[2], arrow_pressed);

        // (b) color face closed: face → swatch → released arrow.
        let mut b = Vec::new();
        paint_control(
            &mut b,
            &chrome,
            ControlPaint::Combo {
                rect,
                swatch: Some(tint),
                open: false,
                disabled: false,
                square_swatch: false,
                ring: None,
                slice_face: false,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert_eq!(b.len(), 3);
        assert_face(&b[0]);
        assert_eq!(b[1].tint, tint);
        assert_eq!(b[1].depth, SHELL_SWATCH_DEPTH);
        assert_arrow(&b[2], arrow_released);

        // (c) plain face (no swatch): face → released arrow.
        let mut c = Vec::new();
        paint_control(
            &mut c,
            &chrome,
            ControlPaint::Combo {
                rect,
                swatch: None,
                open: false,
                disabled: false,
                square_swatch: false,
                ring: None,
                slice_face: false,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert_eq!(c.len(), 2, "face + arrow, no swatch");
        assert_face(&c[0]);
        assert_arrow(&c[1], arrow_released);

        // (d) disabled face (no swatch): face → gray released arrow.
        let mut d = Vec::new();
        paint_control(
            &mut d,
            &chrome,
            ControlPaint::Combo {
                rect,
                swatch: None,
                open: false,
                disabled: true,
                square_swatch: false,
                ring: None,
                slice_face: false,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert_eq!(d.len(), 2);
        assert_face(&d[0]);
        assert_arrow(&d[1], arrow_gray_released);

        // (e) the same face stretched 2x: the arrow grows with the face, so its
        // authored 3x1 gap to the face's right/top edges keeps its proportion.
        let double = crate::ui::shell::geom::shell_scale(1600, 1200);
        let wide = double.scale_rect(rect);
        let wide_arrow = combo_arrow_rect(wide, double);
        let mut e = Vec::new();
        paint_control(
            &mut e,
            &chrome,
            ControlPaint::Combo {
                rect: wide,
                swatch: None,
                open: false,
                disabled: false,
                square_swatch: false,
                ring: None,
                slice_face: false,
            },
            double,
        );
        assert_eq!(e.len(), 2, "the authored face width still selects 150");
        assert_eq!(e[0].size, [wide.w as f32, wide.h as f32]);
        assert_eq!(e[1].position, [wide_arrow.x as f32, wide_arrow.y as f32]);
        assert_eq!(e[1].size, [32.0, 32.0]);
        assert_eq!((wide.x + wide.w - (wide_arrow.x + 32)) / 2, 3);
        assert_eq!((wide_arrow.y - wide.y) / 2, 1);

        // Empty chrome (no glyphs) → nothing emitted.
        let mut empty = Vec::new();
        paint_control(
            &mut empty,
            &ControlChrome::default(),
            ControlPaint::Combo {
                rect,
                swatch: Some(tint),
                open: true,
                disabled: false,
                square_swatch: false,
                ring: None,
                slice_face: false,
            },
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        assert!(empty.is_empty());
    }

    #[test]
    fn checkbox_icon_rect_right_edge_is_half_open() {
        // The toggle keys off the 18x18 icon rect via RectPx::contains
        // (half-open): the last interior px (icon.x+17) HITS, the right edge
        // (icon.x+18) MISSES — the boundary the input toggle branch relies on.
        let rect = RectPx::new(71, 286, 150, 16);
        let icon = checkbox_icon_rect(rect, crate::ui::shell::geom::RETAIL_SCALE);
        assert_eq!(icon.w, 18, "C-Checkbox icon width is 18px");
        assert!(
            icon.contains(icon.x + icon.w - 1, icon.y),
            "last interior px hits"
        );
        assert!(
            !icon.contains(icon.x + icon.w, icon.y),
            "right edge (x+18) misses"
        );
    }
}

/// A disabled owner-draw control's `AlphaBlendRect` colour 0 at the overlay
/// alpha `[0xAC4898]` = 0x60 (`0x0060FAB9`) keeps `(255 - 0x60) / 256` of each
/// channel. As a tint it skips the RGB565 truncation (at most one unit per
/// channel).
const DISABLED_OVERLAY_KEEP: f32 = (255 - 0x60) as f32 / 256.0;

/// Owner-draw checkbox 0x006163A0's WM_PAINT: the face PCX for its check
/// and dual-state flags at the control's origin, then for a disabled window
/// the overlay ([`DISABLED_OVERLAY_KEEP`]).
fn paint_checkbox_face(
    out: &mut Vec<SpriteInstance>,
    chrome: &ControlChrome,
    face: crate::ui::shell::checkbox::CheckboxFace,
    disabled: bool,
    rect: RectPx,
    scale: ShellScale,
) {
    use crate::ui::shell::checkbox::CheckboxFace;
    let entry = match face {
        CheckboxFace::Unchecked => chrome.checkbox_unchecked_cue_i,
        CheckboxFace::Checked => chrome.checkbox_checked_cce_i,
        CheckboxFace::CheckedAlone => chrome.checkbox_dual_left_cce_il,
        CheckboxFace::AnsweredAlone => chrome.checkbox_dual_right_cce_ir,
    };
    let Some(entry) = entry else {
        return;
    };
    let icon = checkbox_icon_rect(rect, scale);
    if disabled {
        push_tinted_entry(
            out,
            entry,
            icon,
            [DISABLED_OVERLAY_KEEP; 3],
            SHELL_CONTROL_DEPTH,
        );
    } else {
        push_entry(out, entry, icon, SHELL_CONTROL_DEPTH);
    }
}

/// A shell dialog's list (`0x00618D40`) of its `(selected, top, pushed
/// arrow)`: the frame, the selected row's fill and the scrollbar.
pub fn list_view_controls(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    geometry: vera20k_gui::shell::list::ShellListGeometry,
    (selected, top, pressed): (
        Option<usize>,
        usize,
        Option<vera20k_gui::shell::list::ListScrollPart>,
    ),
    scale: ShellScale,
) {
    // Frame lines and scrollbar geometry are shared with all native lists.
    // Their backing remains the composed parent. Its one-RGB565-unit darkening
    // is a small presentation residual until the common atlas carries it.
    for (line, tone) in vera20k_gui::shell::list::list_frame_lines(scale.base_rect(geometry.outer))
    {
        push_solid_rect(
            out,
            atlas,
            scale.scale_rect(line),
            tone.rgb().map(|c| f32::from(c) / 255.0),
            SHELL_CONTROL_DEPTH,
        );
    }
    if let Some(index) = selected
        && let Some(visible) = index.checked_sub(top)
        && visible < geometry.visible_rows
    {
        push_solid_rect(
            out,
            atlas,
            geometry.row(visible),
            OWNERDRAW_SELECTED_RGB_FROM_DAT_00AC4604_PACKED_000000FF,
            SHELL_CONTROL_DEPTH - 0.00001,
        );
    }
    if let (Some(scrollbar), Some(thumb)) = (geometry.scrollbar, geometry.thumb) {
        paint_control(
            out,
            &atlas.control_chrome(),
            ControlPaint::ScrollBar {
                scrollbar,
                thumb,
                pressed_part: pressed.map(dropdown_scroll_part),
            },
            scale,
        );
    }
}

/// Shared ComboDropWin paint60E0C0: background, hot row, optional swatches,
/// scrollbar and two bevel rings. Callers supply their control's row model.
pub fn push_popup_instances(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    rect: RectPx,
    selected: Option<RectPx>,
    swatches: impl IntoIterator<Item = (RectPx, [f32; 3])>,
    scrollbar: Option<(RectPx, RectPx)>,
    pressed: Option<DropdownScrollbarPart>,
    scale: ShellScale,
    frame_depth: f32,
) {
    push_solid_rect(
        out,
        atlas,
        rect,
        SHELL_DROPDOWN_BG_RGB_PENDING_COMBODROPWIN_SOURCE_CAPTURE,
        SHELL_DROPDOWN_DEPTH,
    );
    if let Some(row) = selected {
        push_solid_rect(
            out,
            atlas,
            row,
            OWNERDRAW_SELECTED_RGB_FROM_DAT_00AC4604_PACKED_000000FF,
            SHELL_DROPDOWN_DEPTH - 0.00001,
        );
    }
    for (rect, rgb) in swatches {
        push_solid_rect(out, atlas, rect, rgb, SHELL_DROPDOWN_DEPTH - 0.00002);
    }
    if let Some((scrollbar, thumb)) = scrollbar {
        paint_control(
            out,
            &atlas.control_chrome(),
            ControlPaint::ScrollBar {
                scrollbar,
                thumb,
                pressed_part: pressed,
            },
            scale,
        );
    }
    push_ownerdraw_two_pixel_bevel_frame(out, atlas, rect, frame_depth);
}
pub fn dropdown_scroll_part(
    part: vera20k_gui::shell::list::ListScrollPart,
) -> DropdownScrollbarPart {
    use vera20k_gui::shell::list::ListScrollPart;
    match part {
        ListScrollPart::Up => DropdownScrollbarPart::UpArrow,
        ListScrollPart::Down => DropdownScrollbarPart::DownArrow,
        ListScrollPart::Thumb => DropdownScrollbarPart::Thumb,
        ListScrollPart::Track => DropdownScrollbarPart::Track,
    }
}
