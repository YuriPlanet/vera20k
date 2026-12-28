//! The target outline belongs to the selected surface, even when a nearer
//! object covers it. Keep its absolute map height next to the pointer.
use super::planning_lines::{emit_rect, emit_solid_segment};
use crate::app::input::context_order::bridge_picker::BridgeTarget;
use crate::app::presentation::target_lines::TacticalViewport;
use crate::app::presentation::upgrade_icons::DIGITS;
use crate::map::terrain::{TILE_HEIGHT, TILE_WIDTH, iso_to_screen};
use crate::render::surface_line::SurfaceStroke;

pub(super) fn draw(
    out: &mut Vec<SurfaceStroke>,
    view: TacticalViewport,
    pointer: (f32, f32),
    target: BridgeTarget,
    available: bool,
) {
    let [left, top, width, height] = view.clip;
    let project = |(x, y): (f32, f32)| {
        [
            x.floor() as i32 - view.camera[0] + left,
            y.floor() as i32 - view.camera[1] + top,
        ]
    };
    let (rx, ry) = target.cell;
    let [x, y] = project(iso_to_screen(rx, ry, target.level as u8));
    let (w, h) = (TILE_WIDTH as i32 / 2, TILE_HEIGHT as i32 / 2);
    let [cx, cy] = [x + w, y + h];
    let corners = [[cx, y], [cx + w, cy], [cx, cy + h], [x, cy], [cx, y]];
    let [px, py] = project(pointer);
    let color = if available {
        [74, 255, 220]
    } else {
        [255, 92, 72]
    };
    let shadow = [10, 22, 28];
    for (rgb, thickness) in [(shadow, 4), (color, 2)] {
        if (py - cy).abs() > h {
            let edge = cy + (py - cy).signum() * h;
            emit_solid_segment(out, [px, py], [cx, edge], rgb, thickness - 1, view);
        }
        for edge in corners.windows(2) {
            emit_solid_segment(out, edge[0], edge[1], rgb, thickness, view);
        }
        if !available {
            for sign in [-1, 1] {
                emit_solid_segment(
                    out,
                    [cx - 6, cy - 6 * sign],
                    [cx + 6, cy + 6 * sign],
                    rgb,
                    thickness,
                    view,
                );
            }
        }
    }

    let text = target.level.to_string();
    let badge_width = 8 * text.len() as i32 + 6;
    let x = if px + 38 + badge_width <= left + width {
        px + 38
    } else {
        px - 38 - badge_width
    };
    let y = (py - 8).clamp(top, (top + height - 16).max(top));
    emit_rect(out, [x, y, badge_width, 16], shadow, view);
    emit_rect(out, [x, y, 2, 16], color, view);
    for (i, digit) in text.bytes().enumerate() {
        for (j, row) in DIGITS[usize::from(digit - b'0')].iter().enumerate() {
            for (k, bit) in row.bytes().enumerate() {
                if bit == b'#' {
                    emit_rect(
                        out,
                        [
                            x + 5 + 8 * i as i32 + 2 * k as i32,
                            y + 3 + 2 * j as i32,
                            2,
                            2,
                        ],
                        color,
                        view,
                    );
                }
            }
        }
    }
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;

    #[test]
    fn bridge_picker_projects_the_selected_deck_and_clips_the_badge() {
        let view = TacticalViewport {
            camera: [-150, 300],
            clip: [0, 0, 180, 200],
        };
        let pointer = (-60.0, 420.0);
        for (level, cy) in [(8, 120), (4, 180)] {
            let mut strokes = Vec::new();
            draw(
                &mut strokes,
                view,
                pointer,
                BridgeTarget {
                    cell: (16, 18),
                    level,
                },
                true,
            );
            let mut pixels = Vec::new();
            for s in strokes {
                s.for_each_rect(|[x, y, w, h]| {
                    pixels.push([x - view.camera[0], y - view.camera[1], w, h])
                });
            }
            assert!(
                pixels
                    .iter()
                    .any(|&[x, y, w, h]| x <= 90 && x + w > 90 && y <= cy + 15 && y + h > cy + 15)
            );
            assert!(pixels.iter().any(|&[x, _, _, _]| x >= 128));
            assert!(
                pixels
                    .iter()
                    .all(|&[x, y, w, h]| x >= 0 && y >= 0 && x + w <= 180 && y + h <= 200)
            );
        }
    }
}
