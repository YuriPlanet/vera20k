//! Choose Map's two-line scenario rows. Both rendering passes walk the
//! same visible slice used for hit testing and scrolling.

use super::{
    BitFont, ChooseMapModalLayout, Config, Maps, Material, ProcessAssets, RectPx, RendererState,
    SHELL_CONTROL_DEPTH, SHELL_CONTROL_TEXT_DEPTH, SHELL_LABEL_TEXT_RGB, ShellArt,
    SkirmishShellChromeAtlas, Strings, chrome, preview,
};
use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
use crate::render::batch::BatchTexture;
use crate::render::hud_paint::HudPaint;
use crate::render::shell_paint::PaintLabel;
use crate::render::shell_text::{self, TextRect};
use crate::ui::shell::geom::ShellAlign;
use crate::ui::skirmish_shell::ChooseMapModalState;

struct Row<'a> {
    index: usize,
    record: &'a SkirmishScenarioRecord,
    selected: bool,
    bounds: RectPx,
    picture: RectPx,
}

fn rows<'a>(
    modal: &'a ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    maps: &'a Maps,
) -> impl Iterator<Item = Row<'a>> {
    let geometry = modal.map_geometry(layout);
    let scale = layout.scale.factor();
    let px = move |n: i32| (n as f32 * scale).round() as i32;
    let width = px(if layout.authored_width() == 640 {
        43
    } else {
        53
    });
    modal
        .filtered_record_indices
        .iter()
        .skip(modal.map_top_index)
        .take(geometry.visible_rows)
        .enumerate()
        .filter_map(move |(i, &index)| {
            let bounds = geometry.row(i);
            Some(Row {
                index,
                record: maps.catalog().records().get(index)?,
                selected: modal.highlighted_filtered_index == Some(modal.map_top_index + i),
                bounds,
                picture: RectPx::new(bounds.x + px(6), bounds.y + px(4), width, bounds.h - px(8)),
            })
        })
}

/// Use only existing preview packs. Browsing must never download a map
/// or schedule the full-resolution picture of every visible scenario.
pub(super) fn pictures(
    config: &Config,
    renderer: &RendererState,
    art: &mut ShellArt,
    modal: &ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    maps: &Maps,
    assets: &ProcessAssets,
) -> Option<(Vec<BatchTexture>, wgpu::Buffer)> {
    if !modal.shows_map_pictures() || modal.is_hidden() {
        return None;
    }
    let mut textures = Vec::new();
    let mut instances = Vec::new();
    for row in rows(modal, layout, maps) {
        let info = &row.record.preview;
        let shape = info
            .decoded
            .as_ref()
            .map(|d| (d.width, d.height))
            .or(info.size.filter(|_| info.has_packed_preview));
        let Some(instance) =
            shape.and_then(|(w, h)| preview::build_preview_surface_instance(row.picture, w, h))
        else {
            continue;
        };
        let size = (instance.size[0] as i32, instance.size[1] as i32);
        let texture = art.map_row_texture(renderer, row.record, size, || {
            if let Some(decoded) = &info.decoded {
                return Some(decoded.clone());
            }
            match row.record.source {
                SkirmishScenarioSource::Online(_) | SkirmishScenarioSource::Bundled => {
                    crate::app::map_library::catalog_preview(maps, row.index)
                }
                _ => preview::decode_preview_for_map_entry(
                    maps.catalog().shell_maps().get(row.index)?,
                    crate::app::config::ra2_dir(config, assets),
                    assets.manager(),
                ),
            }
        });
        if let Some(texture) = texture {
            textures.push(texture);
            instances.push(instance);
        }
    }
    let (buffer, _) = renderer
        .batch_renderer
        .create_instance_buffer(&renderer.gpu, &instances)?;
    Some((textures, buffer))
}

fn download_size(maps: &Maps, index: usize) -> Option<String> {
    maps.online_map(index)
        .map(|map| format!("{} KB", map.byte_length.div_ceil(1024)))
}

/// Keep the complete scenario title (including authors and variants) available
/// even when a shorter caption or an ellipsis is needed above.
pub(super) fn selection_label(
    modal: &ChooseMapModalState,
    maps: &Maps,
    rect: RectPx,
) -> Option<PaintLabel<'static>> {
    let index = modal.selected_record_index()?;
    let record = maps.catalog().records().get(index)?;
    let prefix = download_size(maps, index)
        .map(|s| format!("↓ {s}     "))
        .unwrap_or_default();
    Some(PaintLabel {
        text: format!("{prefix}{}", record.display_name).into(),
        rect,
        align: ShellAlign::SINGLE_LINE,
        rgb: SHELL_LABEL_TEXT_RGB,
        path_a_reveal: None,
    })
}

/// Keep an authored player range when it agrees with the number of seats.
/// A different number, e.g. a custom survival rule, stays in the title.
fn columns(name: &str, capacity: i32) -> (&str, String) {
    if let Some((title, suffix)) = name.rsplit_once(" (")
        && let Some(range) = suffix.strip_suffix(')')
        && let Some((min, max)) = range.split_once('-')
        && max.parse::<i32>().ok() == Some(capacity)
        && min.parse::<i32>().is_ok_and(|n| n > 0 && n < capacity)
    {
        return (title.trim_end(), range.to_string());
    }
    (
        name,
        if capacity > 0 {
            capacity.to_string()
        } else {
            String::new()
        },
    )
}

pub(super) fn paint(
    paint: &mut HudPaint,
    font: &BitFont,
    strings: &Strings,
    atlas: &SkirmishShellChromeAtlas,
    modal: &ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    maps: &Maps,
) {
    let scale = layout.scale.factor();
    let px = |n: i32| (n as f32 * scale).round() as i32;
    let line = ShellAlign::V_CENTER | ShellAlign::SINGLE_LINE;
    let right = line | ShellAlign::H_RIGHT;
    let text = |paint: &mut HudPaint, value: &str, rect: RectPx, color, align| {
        if value.is_empty() || rect.w <= 0 {
            return;
        }
        let width = (rect.w as f32 / scale) as u32;
        let shorter;
        let value = if font.text_width(value) > width {
            shorter = font.truncate_with_ellipsis(value, width, "...");
            &shorter
        } else {
            value
        };
        paint.texts.push(shell_text::draw_in_rect_scaled(
            font,
            value,
            TextRect::of(rect),
            color,
            align,
            [0.0; 2],
            SHELL_CONTROL_TEXT_DEPTH,
            scale,
        ));
    };
    let header = layout.rect(0x7132);
    let content = modal.map_geometry(layout).content;
    let end = content.x + content.w - px(10);
    let depth = SHELL_CONTROL_DEPTH - 0.00002;
    if let Some(pixel) = atlas.white_pixel {
        let band = RectPx::new(header.x, header.y - px(3), header.w, header.h + px(6));
        paint.draw(Material::Controls, |out, _| {
            out.push(crate::render::shell_paint::wide_shade(
                pixel, band, 0.64, depth,
            ));
        });
    }
    let mut heading = strings.label("GUI:GameMap", "Game Map");
    if modal.online_maps_selected() {
        heading.insert_str(0, "↓ ");
    }
    let players = crate::i18n::tr("VERA:BrowsePlayers");
    let player_w = px(font.text_width(&players) as i32 + 2).min(content.w / 2);
    let start = content.x + px(6);
    text(
        paint,
        &heading,
        RectPx::new(start, header.y, end - player_w - px(6) - start, header.h),
        SHELL_LABEL_TEXT_RGB,
        line,
    );
    text(
        paint,
        &players,
        RectPx::new(end - player_w, header.y, player_w, header.h),
        SHELL_LABEL_TEXT_RGB,
        right,
    );
    for row in rows(modal, layout, maps) {
        let r = row.bounds;
        paint.draw(Material::Controls, |out, _| {
            if !row.selected
                && let Some(pixel) = atlas.white_pixel
            {
                out.push(crate::render::shell_paint::wide_shade(
                    pixel, r, 0.76, depth,
                ));
                chrome::push_solid_rect(
                    out,
                    atlas,
                    RectPx::new(r.x + px(6), r.y + r.h - 1, r.w - px(12), 1),
                    [0.31, 0.19, 0.12],
                    depth,
                );
            }
            chrome::push_solid_rect(out, atlas, row.picture, [0.0; 3], depth);
        });
        let record = row.record;
        let title = modal.map_title(record);
        let (name, players) = columns(title.name, record.player_capacity);
        let starred;
        let name = if !modal.favorites_selected() && modal.is_favorite(record) {
            starred = format!("* {name}");
            &starred
        } else {
            name
        };
        let details = if let Some(size) = download_size(maps, row.index) {
            if modal.online_maps_selected() {
                size
            } else {
                format!("↓ {size}")
            }
        } else if let Some([w, h]) = modal.dimensions(record) {
            format!("{w}x{h}")
        } else {
            record.author.clone().unwrap_or_default()
        };
        let subtitle = match (title.version, details.is_empty()) {
            ("", _) => details,
            (version, true) => version.to_string(),
            (version, false) => format!("{version}   /   {details}"),
        };
        let x = row.picture.x + row.picture.w + px(9);
        let half = r.h / 2;
        let top = r.y + if subtitle.is_empty() { half / 2 } else { px(1) };
        let count = px(font.text_width(&players) as i32 + 8).min(r.w / 4);
        let muted = if row.selected {
            [1.0; 3]
        } else {
            [0.82, 0.76, 0.66]
        };
        text(
            paint,
            name,
            RectPx::new(x, top, end - count - x, half),
            SHELL_LABEL_TEXT_RGB,
            line,
        );
        text(
            paint,
            &subtitle,
            RectPx::new(x, r.y + half - px(2), end - x, half),
            muted,
            line,
        );
        if record.player_capacity > 0 {
            text(
                paint,
                &players,
                RectPx::new(end - count, top, count, half),
                muted,
                right,
            );
        }
    }
}

#[cfg(all(test, tests_app_frontend_render))]
mod tests {
    use super::*;

    #[test]
    fn a_verified_range_moves_out_of_the_map_name() {
        assert_eq!(
            columns("Moon Patrol (2-4)", 4),
            ("Moon Patrol", "2-4".into())
        );
        assert_eq!(columns("Base (2-4)", 5), ("Base (2-4)", "5".into()));
        assert_eq!(columns("Lake (Night)", 120), ("Lake (Night)", "120".into()));
        assert_eq!(columns("Unknown", 0), ("Unknown", String::new()));
    }
}
