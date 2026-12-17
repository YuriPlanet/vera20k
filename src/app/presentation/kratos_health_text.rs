//! Kratos `HealthText` rendering (`Ext/TechnoType/HealthText.cpp` and
//! `Ext/Common/PrintTextManager.cpp`).
//!
//! The native `TechnoClass::DrawHealthBar` hooks at `0x6F65D1` (buildings) and
//! `0x6F683C` (mobiles) call `HealthText::DrawHealthBar`. VERA builds the
//! glyphs and custom-SHP digit instances here because the GAME.FNT atlas and
//! custom SHP strips live on the renderer, and submits them with the status
//! strip. The anchor, colour-state selection, style text and alignment follow
//! the native formulas; the text measurements use VERA's GAME.FNT `BitFont`
//! (retail cell height 17, native `BitFont__MeasureText` widths).

use crate::app::presentation::frame::ObjectRecord;
use crate::app::presentation::ui_overlays::{
    BuildingBarGeometry, StatusTextOverlayInstances, StatusViewport,
    health_bar_drawable_with_permanent,
};
use crate::map::entities::EntityCategory;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::selection_overlay::SelectionOverlay;
use crate::rules::kratos_health_text::{
    HealthTextAlign, HealthTextBand, HealthTextState, HealthTextStyle,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;
use crate::util::native_x87::MaskedX87Chop53 as X87;

/// Native mobile health-bar length (`DrawHealthBar`'s `barLength`): 8 for an
/// Infantry, 17 for a Vehicle or Aircraft.
const INFANTRY_BAR_LENGTH: i32 = 8;
const VEHICLE_BAR_LENGTH: i32 = 17;

pub(crate) struct HealthTextInstances {
    pub text: StatusTextOverlayInstances,
    pub shapes: Option<(String, Vec<SpriteInstance>)>,
}

/// Build the Kratos health text this parent shows, if any.
pub(crate) fn health_text_instances(
    sim: &Simulation,
    entity: &ObjectRecord,
    rules: &RuleSet,
    overlay: &SelectionOverlay,
    font: &BitFont,
    hovered_id: Option<u64>,
    local_owner: Option<&str>,
    viewport: StatusViewport,
) -> Option<HealthTextInstances> {
    if !rules.kratos() {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    if !health_bar_drawable_with_permanent(
        sim,
        entity,
        hovered_id,
        local_owner,
        object.health_bar_permanent(),
        rules.ares(),
    ) {
        return None;
    }
    let data = object.kratos_health_text();
    if data.hidden {
        return None;
    }
    let is_building = entity.category() == EntityCategory::Structure;
    let is_infantry = entity.category() == EntityCategory::Infantry;
    let band = health_band(entity, object, rules);
    let state = data.state(band);
    if state.hidden {
        return None;
    }
    // Kratos computes `pTechno->Owner->IsCurrentPlayer()`. Observer views have
    // no current player house, matching DigitalDisplay's viewer resolution.
    let player = (!sim.session().is_observer_view())
        .then(|| {
            local_owner
                .and_then(|name| sim.interner().get(name))
                .filter(|&viewer| !sim.session().is_observer_house(viewer))
        })
        .flatten();
    let own = player.is_some_and(|player| entity.owner() == player);
    if !own && !state.show_enemy {
        return None;
    }
    let selected = entity.selection.is_selected();
    // `HealthText::PrintHealthText` gates unselected objects on `ShowHover`
    // alone; stock bar admission already limits that to hovered objects, while
    // Phobos' permanent bars also pass through here.
    if !selected && !state.show_hover {
        return None;
    }
    let style = if selected {
        state.style
    } else {
        state.hover_style
    };

    let style_text = health_text_for_style(
        style,
        is_building,
        entity.health.current(),
        object.strength,
        entity.health,
    );
    if style_text.is_empty() {
        return None;
    }

    let coord = entity.hud.get_coords;
    let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let (bar_width, base) = if is_building {
        let geometry = BuildingBarGeometry::new(rules, object);
        if geometry.num_pips <= 0 {
            return None;
        }
        (
            geometry.num_pips * 4 + 6,
            [
                sx + geometry.edge.0 as f32 - 2.0,
                sy + geometry.upper_y as f32 - 2.0,
            ],
        )
    } else {
        let bar_length = if is_infantry {
            INFANTRY_BAR_LENGTH
        } else {
            VEHICLE_BAR_LENGTH
        };
        let mut x = sx - bar_length as f32 + 3.0;
        let mut y = sy - 28.0 + object.pixel_selection_bracket_delta as f32;
        if is_infantry {
            x += 1.0;
        } else {
            y -= 1.0;
        }
        (bar_length * 2, [x, y])
    };
    let mut pos = [
        base[0] + state.offset[0] as f32,
        base[1] + state.offset[1] as f32,
    ];
    let align = if is_building {
        // User specification: buildings always use left alignment.
        HealthTextAlign::Left
    } else {
        state.align
    };

    if state.use_shp {
        build_shp(
            state,
            &style_text,
            &mut pos,
            bar_width,
            align,
            is_building,
            overlay,
            viewport,
        )
    } else {
        build_text(
            state,
            &style_text,
            &mut pos,
            bar_width,
            align,
            is_building,
            font,
            viewport,
        )
    }
}

fn health_band(
    entity: &ObjectRecord,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> HealthTextBand {
    health_band_for(
        entity.health.current(),
        object.strength,
        rules.general.condition_red,
        rules.general.condition_yellow,
    )
}

fn health_band_for(current: i32, strength: i32, red: f64, yellow: f64) -> HealthTextBand {
    // Kratos calls `TechnoClass::GetHealthStatus` for every category, the same
    // native predicate that selects the stock health-bar colour.
    match crate::sim::combat::health_category(current, strength, red, yellow) {
        0 => HealthTextBand::Red,
        1 => HealthTextBand::Yellow,
        _ => HealthTextBand::Green,
    }
}

fn health_text_for_style(
    style: HealthTextStyle,
    is_building: bool,
    health: i32,
    strength: i32,
    health_state: crate::sim::combat::Health,
) -> String {
    match style {
        HealthTextStyle::Full => {
            if is_building {
                format!("{health}|{strength}")
            } else {
                format!("{health}/{strength}")
            }
        }
        HealthTextStyle::Percent => {
            let percent = X87::ftol_i32_low_masked(X87::mul(
                health_state.ratio(strength),
                X87::load_i32(100),
            ));
            format!("{percent}%")
        }
        HealthTextStyle::Short => health.to_string(),
    }
}

pub(super) fn rounded_even(width: u32) -> i32 {
    let width = width as i32;
    if width % 2 == 0 { width } else { width + 1 }
}

pub(super) fn font_size(font: &BitFont) -> [i32; 2] {
    // PrintTextManager::GetFontSize: average the 15 glyph widths of the
    // digit/operator corpus (integer/cell width from native measurement), then
    // round up to an even width, and use the font's cell height.
    let width = (font.text_width("0123456789+-*/%") / 15) as i32;
    let width = if width % 2 == 0 { width } else { width + 1 };
    [width, font.cell_height() as i32]
}

pub(super) fn text_step_x(font: &BitFont, ch: char) -> i32 {
    let mut encoded = [0u8; 4];
    rounded_even(font.text_width(ch.encode_utf8(&mut encoded)))
}

pub(super) fn text_tint(color: [u8; 3]) -> [f32; 3] {
    // Native DrawText writes the colour through the 16-bit presentation
    // surface (`RGB_To_Int`), so match the RGB565 round trip.
    let rgba = crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION
        .quantize_rgba8([color[0], color[1], color[2], 255]);
    [rgba[0], rgba[1], rgba[2]].map(|channel| f32::from(channel) / 255.0)
}

fn align_position(
    pos: &mut [f32; 2],
    text_width: i32,
    bar_width: i32,
    align: HealthTextAlign,
    is_building: bool,
    use_shp: bool,
    font_width: i32,
) {
    let offset = bar_width - text_width;
    match align {
        HealthTextAlign::Center => {
            pos[0] += (offset / 2) as f32;
            if is_building {
                pos[1] -= (offset / 4) as f32;
            }
        }
        HealthTextAlign::Right => {
            pos[0] += offset as f32;
            if !use_shp {
                pos[0] += (font_width / 2) as f32;
            }
            if is_building {
                pos[1] -= (offset / 2) as f32;
            }
        }
        HealthTextAlign::Left => {}
    }
}

fn build_text(
    state: &HealthTextState,
    text: &str,
    pos: &mut [f32; 2],
    bar_width: i32,
    align: HealthTextAlign,
    is_building: bool,
    font: &BitFont,
    viewport: StatusViewport,
) -> Option<HealthTextInstances> {
    let font_size = font_size(font);
    pos[1] -= (font_size[1] - 5) as f32;
    if align != HealthTextAlign::Left {
        // `Drawing::GetTextDimensions(text, Empty, 0, 2, 0).Width` includes
        // the 2 px horizontal margin on both sides.
        let text_width = font.compute_text_rect(text, [0, 0], 0, [2, 0])[2];
        align_position(
            pos,
            text_width,
            bar_width,
            align,
            is_building,
            false,
            font_size[0],
        );
    } else if is_building {
        pos[0] += font_size[0] as f32;
    } else {
        pos[0] -= (font_size[0] / 2) as f32;
    }
    let total_width = font.text_width(text) as f32;
    let diagonal = if is_building { total_width / 2.0 } else { 0.0 };
    let height = font.cell_height() + state.shadow_offset[1].max(0) as f32;
    if !crate::app::presentation::instances::in_view(
        pos[0],
        pos[1] - diagonal,
        total_width + state.shadow_offset[0].max(0) as f32 + 2.0,
        height + diagonal + 2.0,
        viewport.camera[0],
        viewport.camera[1],
        viewport.size[0],
        viewport.size[1],
        48.0,
    ) {
        return None;
    }
    let mut out = StatusTextOverlayInstances::default();
    let main = text_tint(state.color);
    let shadow = text_tint(state.shadow_color);
    let mut cursor = *pos;
    for ch in text.chars() {
        let mut encoded = [0u8; 4];
        let ch_text = ch.encode_utf8(&mut encoded);
        if state.shadow_offset != [0, 0] {
            out.text.extend(font.build_text(
                ch_text,
                cursor[0] + state.shadow_offset[0] as f32,
                cursor[1] + state.shadow_offset[1] as f32,
                1.0,
                0.0,
                shadow,
                [0.0; 2],
            ));
        }
        out.text
            .extend(font.build_text(ch_text, cursor[0], cursor[1], 1.0, 0.0, main, [0.0; 2]));
        let step = text_step_x(font, ch);
        cursor[0] += step as f32;
        if is_building {
            cursor[1] -= (step / 2) as f32;
        }
    }
    (!out.text.is_empty()).then_some(HealthTextInstances {
        text: out,
        shapes: None,
    })
}

pub(super) fn shp_frame_offset(ch: char) -> i32 {
    match ch {
        '0'..='9' => ch as i32 - '0' as i32,
        '+' => 10,
        '-' => 11,
        '*' => 12,
        '/' | '|' => 13,
        '%' => 14,
        _ => 0,
    }
}

fn build_shp(
    state: &HealthTextState,
    text: &str,
    pos: &mut [f32; 2],
    bar_width: i32,
    align: HealthTextAlign,
    is_building: bool,
    overlay: &SelectionOverlay,
    viewport: StatusViewport,
) -> Option<HealthTextInstances> {
    if state.shp.eq_ignore_ascii_case("none") {
        return None;
    }
    let image = state.image_size;
    let x = if image[0] % 2 == 0 {
        image[0]
    } else {
        image[0] + 1
    };
    let y = if is_building { x / 2 } else { 0 };
    pos[1] -= (image[1] / 2) as f32;
    if align != HealthTextAlign::Left {
        let length = text.chars().count() as i32;
        align_position(pos, length * x, bar_width, align, is_building, true, 0);
    } else if is_building {
        pos[0] += image[0] as f32;
    }
    let shape = overlay.health_text_shape(&state.shp)?;
    let count = text.chars().count() as f32;
    let total_width = count * x as f32;
    let diagonal = if is_building { total_width / 2.0 } else { 0.0 };
    if !crate::app::presentation::instances::in_view(
        pos[0],
        pos[1] - diagonal,
        total_width + image[0].unsigned_abs() as f32 + 2.0,
        image[1].unsigned_abs() as f32 + diagonal + 2.0,
        viewport.camera[0],
        viewport.camera[1],
        viewport.size[0],
        viewport.size[1],
        48.0,
    ) {
        return None;
    }
    let mut shapes = Vec::new();
    let mut cursor = *pos;
    for ch in text.chars() {
        let frame_offset = shp_frame_offset(ch);
        let frame = state.zero_frame_index.wrapping_add(frame_offset);
        if let Ok(frame) = usize::try_from(frame)
            && let Some(instance) = shape.instance(frame, (cursor[0], cursor[1]), 0.0006)
        {
            shapes.push(instance);
        }
        cursor[0] += x as f32;
        cursor[1] -= y as f32;
    }
    (!shapes.is_empty()).then_some(HealthTextInstances {
        text: StatusTextOverlayInstances::default(),
        shapes: Some((state.shp.clone(), shapes)),
    })
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    fn state(style: HealthTextStyle) -> HealthTextState {
        HealthTextState {
            hidden: false,
            show_enemy: false,
            show_hover: false,
            offset: [0, 0],
            align: HealthTextAlign::Left,
            style,
            hover_style: HealthTextStyle::Short,
            color: [0, 252, 0],
            shadow_offset: [1, 1],
            shadow_color: [82, 85, 82],
            use_shp: false,
            shp: "pipsnum.shp".to_owned(),
            image_size: [5, 8],
            zero_frame_index: 0,
        }
    }

    #[test]
    fn style_text_matches_kratos_format() {
        let health = crate::sim::combat::Health::new(75);
        assert_eq!(
            health_text_for_style(HealthTextStyle::Full, true, 75, 100, health),
            "75|100"
        );
        assert_eq!(
            health_text_for_style(HealthTextStyle::Full, false, 75, 100, health),
            "75/100"
        );
        assert_eq!(
            health_text_for_style(HealthTextStyle::Short, false, 75, 100, health),
            "75"
        );
        assert_eq!(
            health_text_for_style(HealthTextStyle::Percent, false, 75, 100, health),
            "75%"
        );
    }

    #[test]
    fn align_position_matches_left_center_right_offsets() {
        let mut center = [10.0, 20.0];
        align_position(
            &mut center,
            40,
            100,
            HealthTextAlign::Center,
            true,
            false,
            12,
        );
        assert_eq!(center, [40.0, 5.0]);

        let mut right = [10.0, 20.0];
        align_position(
            &mut right,
            40,
            100,
            HealthTextAlign::Right,
            false,
            false,
            12,
        );
        assert_eq!(right, [76.0, 20.0]);
    }

    #[test]
    fn shp_frames_follow_digits_and_operator_table() {
        let expected = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 13, 14];
        let actual: Vec<i32> = "0123456789+-*/|%".chars().map(shp_frame_offset).collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn mobile_bands_use_the_stock_health_status_predicate() {
        assert_eq!(health_band_for(25, 100, 0.25, 0.5), HealthTextBand::Red);
        assert_eq!(health_band_for(50, 100, 0.25, 0.5), HealthTextBand::Yellow);
        assert_eq!(health_band_for(51, 100, 0.25, 0.5), HealthTextBand::Green);
        // Native 5F5DD0 does not report red at zero HP.
        assert_eq!(health_band_for(0, 100, 0.25, 0.5), HealthTextBand::Green);
    }

    #[test]
    fn centered_text_width_includes_native_horizontal_margin() {
        let font = crate::render::bit_font::tests::make_test_font(&[('1' as u16, 6)], 4);
        let mut style = state(HealthTextStyle::Short);
        style.shadow_offset = [0, 0];
        // Single glyph width = 6 + 1 spacing = 7; GetTextDimensions(..., 2, 0)
        // adds 4 px, so center alignment over 20 px shifts right by (20-11)/2.
        let mut pos = [10.0, 100.0];
        let viewport = StatusViewport {
            camera: [0.0, 0.0],
            size: [1000.0, 1000.0],
            zoom: 1.0,
            ignore_visibility: false,
        };
        let built = build_text(
            &style,
            "1",
            &mut pos,
            20,
            HealthTextAlign::Center,
            false,
            &font,
            viewport,
        )
        .expect("visible text");
        assert_eq!(built.text.text.len(), 1);
        assert_eq!(built.text.text[0].position[0], 14.0);
    }
}
