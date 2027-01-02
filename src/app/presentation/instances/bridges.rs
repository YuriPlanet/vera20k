//! Cell overlay shadow sweep and high-bridge body instances.
//!
//! Reads live CellClass bridge fields and ordinary overlay-grid state, emitting sprite
//! instances for the bridge body and body shadow passes per the
//! per-frame draw chain in `BRIDGE_DISPLAY_TABLE_GHIDRA_REPORT.md` §3.3, §3.4.
//!
//! Shadow caller/raster execution: `tools/spatial_oracle/bridge_shadow_render.md`.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.
//! - Read-only access to sim state via `MatchState`.

use std::collections::BTreeMap;

use crate::app::PlatformState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::world::PresentationMatch;
use crate::app::renderer_state::RendererState;
use crate::map::lighting::CellLightGrid;
use crate::map::overlay::OverlayEntry;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::map::terrain::{self, TILE_HEIGHT, TILE_WIDTH};
use crate::render::batch::SpriteInstance;
use crate::render::bridge_atlas::{BridgeAtlasLookup, is_high_bridge_body_identity};
use crate::render::cell_window::{AnchorBounds, ArtExtent, CellWindow};
use crate::render::overlay_atlas::OverlaySpriteEntry;
use crate::render::palette_light::PaletteLight;
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::ui::game_screen::GameScreen;
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS;

use super::helpers::{compute_sprite_depth_params, in_view};
use super::{CellBody, CellBodyAtlas, CellBodyDraw, cell_sweep_key};

/// `0x0047F7DA..0x0047F80B`: a high-bridge body is a `0x4E00` SHP draw that
/// reads and writes Z, as an ordinary body is.
pub(crate) const HIGH_BRIDGE_BODY_DRAW: CellBodyDraw = CellBodyDraw {
    atlas: CellBodyAtlas::Bridge,
    render_z: RenderZPolicy::ReadWrite,
};

/// Latin-square jitter for healthy bridge body frames at base state byte 0
/// (NS) or 9 (EW). Verified raw memory read at gamemd's `g_LatinSquare`
/// (RE doc §5; ledger #1).
const BRIDGE_BODY_LATIN_SQUARE: [u8; 16] = [0, 1, 2, 3, 3, 2, 1, 0, 2, 3, 0, 1, 1, 0, 3, 2];

/// Body Y offset for bridge state bytes 0..=8.
/// Verified in `CellClass__Get_Draw_Offset @ 0x00480110`: HasBridge applies
/// `-0x10`, and only state bytes 9..=17 receive the extra `-0x0f`.
const BRIDGE_BODY_Y_OFFSET_STATE_0_TO_8: f32 = -16.0;
/// Body Y offset for bridge state bytes 9..=17.
/// This follows the state byte, not the flipped SHP frame range.
/// [`cell_overlay_y_offset`]'s most negative term.
pub(super) const BRIDGE_BODY_Y_OFFSET_STATE_9_TO_17: f32 = -31.0;

/// Shadow X displacement on EW states 9..17.
///
/// Settled at -15: the native overlay-shadow draw subtracts 0xF from the draw
/// X for bridge cells whose state byte is in 9..=0x11, in the same branch that
/// adds the +7 to Y. The RE doc's open question between -15 and -45 is closed.
pub const BRIDGE_SHADOW_EW_DX: i32 = -15;
/// Shadow Y displacement on flagged EW states 9..17: original 0047F510 adds 7.
/// Full caller execution is pinned in tools/spatial_oracle/bridge_shadow_render.json.
pub const BRIDGE_SHADOW_EW_DY: i32 = 7;

/// CellClass::DrawOverlay_Body @ 0047F6A0 uses the raw +11E byte.
/// Only states 0 and 9 add g_LatinSquare; native caller controls exercise
/// every table entry in tools/spatial_oracle/bridge_body_render.json.
fn compute_bridge_body_shp_frame(state: u8, rx: u16, ry: u16) -> u8 {
    if state == 0 || state == 9 {
        state + BRIDGE_BODY_LATIN_SQUARE[usize::from((ry & 3) * 4 + (rx & 3))]
    } else {
        state
    }
}

/// State-dependent Y term in CellClass::Get_Draw_Offset480110.
/// Projection owns signed level/camera; the atlas owns OverlayType Y bias.
/// The unraised EF identity has its own -15 term, independently of IsRubble.
pub(super) fn cell_overlay_y_offset(
    overlay: crate::rules::overlay_types::OverlayId,
    flags: u32,
    state: u8,
) -> f32 {
    if flags & crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF != 0 {
        match state {
            9..=17 => BRIDGE_BODY_Y_OFFSET_STATE_9_TO_17,
            _ => BRIDGE_BODY_Y_OFFSET_STATE_0_TO_8,
        }
    } else if overlay == crate::sim::overlay_grid::RUBBLE_OVERLAY_INDEX {
        -15.0 // original480144..48014D
    } else {
        0.0
    }
}

/// An explicit span has its own OverlayData equivalent, even when a different
/// span owns the topmost anchor or a resource occupies the ground.
fn span_art(
    terrain: &ResolvedTerrainGrid,
    window: CellWindow,
) -> impl Iterator<Item = (&ResolvedTerrainCell, u16, u8, u8)> {
    terrain.bridge_spans().into_iter().flat_map(move |spans| {
        spans
            .cells()
            .filter(move |&(x, y)| window.contains(x, y))
            .flat_map(move |p| {
                spans.decks(p).filter_map(move |d| {
                    if d.slot != crate::map::bridge_facts::BridgeStampSlot::Anchor {
                        return None;
                    }
                    let span = spans.span(d.section.span)?;
                    Some((
                        terrain.cell(p.0, p.1)?,
                        span.overlay(),
                        spans.frame(d.section)?,
                        (d.level - 4) as u8,
                    ))
                })
            })
    })
}

/// Build the high-bridge bodies for the cell body sweep (RE doc §3.3, Step 5
/// pass 1). Native bridge bodies use the live CellClass identity and state
/// byte in `live_grid`. Explicit spans carry their own section state.
///
/// Takes only the fields the body builder actually needs from `MatchState`
/// so the function is exercisable in unit tests with a pure-data mock atlas
/// (`BridgeAtlasLookup` trait). The shadow builder uses the same lookup seam.
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_bridge_body_instances_inner(
    terrain: &ResolvedTerrainGrid,
    live_grid: Option<&crate::sim::overlay_grid::OverlayGrid>,
    atlas: &dyn BridgeAtlasLookup,
    overlay_names: &BTreeMap<crate::rules::overlay_types::OverlayId, String>,
    lighting_grid: &CellLightGrid,
    origin_y: f32,
    world_height: f32,
    cam_x: f32,
    cam_y: f32,
    sw: f32,
    sh: f32,
    out: &mut Vec<CellBody>,
) {
    build_bridge_body_instances_inner_with_smooth(
        terrain,
        live_grid,
        atlas,
        overlay_names,
        lighting_grid,
        origin_y,
        world_height,
        cam_x,
        cam_y,
        sw,
        sh,
        false,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_bridge_body_instances_inner_with_smooth(
    terrain: &ResolvedTerrainGrid,
    live_grid: Option<&crate::sim::overlay_grid::OverlayGrid>,
    atlas: &dyn BridgeAtlasLookup,
    overlay_names: &BTreeMap<crate::rules::overlay_types::OverlayId, String>,
    lighting_grid: &CellLightGrid,
    origin_y: f32,
    world_height: f32,
    cam_x: f32,
    cam_y: f32,
    sw: f32,
    sh: f32,
    smooth_lighting: bool,
    out: &mut Vec<CellBody>,
) {
    // 0047F6A0 tests live Cell.flags 0x80, not structural admission or a
    // decoded simulation damage state. Frozen overlays retain these live
    // fields. The sweep orders the bodies (bridge_body_render.json scenes[0]).
    let admitted = |window: CellWindow| {
        window
            .terrain_cells_where(terrain, move |rx, ry| {
                live_grid.is_some_and(|grid| grid.cell(rx, ry).overlay_id.is_some())
            })
            .filter_map(move |cell| {
                if cell.bridge_facts.raw_flags & crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF
                    == 0
                {
                    return None;
                }
                let (rx, ry) = (cell.rx, cell.ry);
                let live = live_grid?.cell(rx, ry);
                let overlay = live.overlay_id?;
                let name = overlay_names.get(&overlay)?;
                if !is_high_bridge_body_identity(overlay, name) {
                    return None;
                }
                let frame = compute_bridge_body_shp_frame(live.overlay_data, rx, ry);
                let y_offset =
                    cell_overlay_y_offset(overlay, cell.bridge_facts.raw_flags, live.overlay_data);
                // Get_Draw_Offset (0x00480110) projects the signed base level.
                // On a corrected span the artwork retains its built-in deck lift.
                let base_level = cell.high_bridge_art_base_level();
                let (sx, sy) = terrain::iso_to_screen(rx, ry, base_level);
                let sy = sy + y_offset;
                in_view(sx, sy, 120.0, 120.0, cam_x, cam_y, sw, sh, 120.0)
                    .then_some((cell, name, frame, sx, sy, base_level))
            })
    };
    // The cull above admits anchors inside its 120 px box and margin, moved
    // up by at most the state 9..=17 body offset from the projected base.
    // The grid's level span includes retained bases after terrain restore.
    let window = CellWindow::covering(
        AnchorBounds {
            left: cam_x - 240.0,
            top: cam_y - 240.0,
            right: cam_x + sw + 120.0,
            bottom: cam_y + sh + 120.0 - BRIDGE_BODY_Y_OFFSET_STATE_9_TO_17,
        },
        terrain.level_span(),
    );
    debug_assert!(
        admitted(window)
            .map(|(cell, ..)| (cell.rx, cell.ry))
            .eq(admitted(CellWindow::Whole).map(|(cell, ..)| (cell.rx, cell.ry))),
        "the bridge body window dropped an admitted cell"
    );
    let extra = span_art(terrain, window).filter_map(|(cell, overlay, state, base_level)| {
        let name = overlay_names.get(&overlay)?;
        let (rx, ry) = (cell.rx, cell.ry);
        let frame = compute_bridge_body_shp_frame(state, rx, ry);
        let (sx, sy) = terrain::iso_to_screen(rx, ry, base_level);
        let sy = sy
            + cell_overlay_y_offset(
                overlay,
                crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF,
                state,
            );
        in_view(sx, sy, 120., 120., cam_x, cam_y, sw, sh, 120.)
            .then_some((cell, name, frame, sx, sy, base_level))
    });
    for (cell, name, frame, sx, sy, base_level) in admitted(window).chain(extra) {
        let (rx, ry) = (cell.rx, cell.ry);
        let Some(spr) = atlas.body_entry(name, u16::from(frame)) else {
            log::warn!("bridge body atlas miss: name={name} frame={frame} cell=({rx},{ry})");
            continue;
        };

        let body_x = sx + TILE_WIDTH / 2.0 + spr.offset_x;
        let body_y = sy + TILE_HEIGHT / 2.0 + spr.offset_y;
        // 0047F7DA..0047F80B: signed base + four levels, gradient 0,
        // no z-shape. Matching the base's screen lift in both depth paths
        // preserves the native row depth and the body's extra deck bias.
        let z_adjust = crate::render::native_z::ground_anchored_z_adjust(
            i32::from(base_level as i8) + BRIDGE_DECK_HEIGHT_LEVELS,
            crate::render::native_z::SHP_DRAW_Z_ADJUST_PX,
        );
        let depth = compute_sprite_depth_params(origin_y, world_height, body_y, base_level);
        // The tint uses the common scalar, but the high bridge uses bottom brightness.
        let (tint, palette_light) = if smooth_lighting {
            let deck_lift_px = (i32::from(base_level as i8) + BRIDGE_DECK_HEIGHT_LEVELS) * 15;
            PaletteLight::cell_smooth_with_tint(
                lighting_grid,
                (rx, ry),
                crate::map::lighting::CellLight::base_bottom_no_lights,
                deck_lift_px,
                crate::render::palette_light::SMOOTH_MODE_LIFT,
            )
        } else {
            PaletteLight::cell_with_tint(lighting_grid, (rx, ry), |light| light.bottom_scalar)
        };
        let draw = CellBodyDraw {
            atlas: if spr.page == 1 {
                CellBodyAtlas::Bridge4x
            } else {
                CellBodyAtlas::Bridge
            },
            render_z: HIGH_BRIDGE_BODY_DRAW.render_z,
        };
        out.push(CellBody {
            cell: (rx, ry),
            draw,
            instance: SpriteInstance {
                position: [body_x, body_y],
                size: spr.pixel_size,
                uv_origin: spr.uv_origin,
                uv_size: spr.uv_size,
                depth,
                tint,
                palette_light,
                alpha: 1.0,
                z_adjust: z_adjust as f32,
                z_gradient: crate::render::native_z::ZGradient::Flat as u32,
                ..Default::default()
            },
        });
    }
}

/// Thin `MatchState` wrapper around `build_bridge_body_instances_inner`. Pulls
/// the live fields the inner function needs out of `match_state` and forwards.
pub(crate) fn build_bridge_body_instances(
    match_state: PresentationMatch<'_>,
    sw: f32,
    sh: f32,
    smooth_lighting: bool,
    out: &mut Vec<CellBody>,
) {
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return;
    };
    let Some(terrain) = sim.resolved_terrain() else {
        return;
    };
    let Some(atlas) = match_state.match_presentation.atlases().bridge_atlas() else {
        return;
    };
    let (origin_y, world_height) = match_state
        .match_presentation
        .map_view()
        .terrain_grid()
        .map(|g| (g.origin_y, g.world_height))
        .unwrap_or((0.0, 1.0));
    build_bridge_body_instances_inner_with_smooth(
        terrain,
        sim.overlay_grid(),
        atlas,
        match_state.match_presentation.map_view().overlay_names(),
        match_state.match_presentation.effects().lighting().grid(),
        origin_y,
        world_height,
        match_state.input.camera_x(),
        match_state.input.camera_y(),
        sw,
        sh,
        smooth_lighting,
        out,
    );
}

/// The cells whose shadow can reach the view of
/// [`build_bridge_shadow_instances_inner`] when every shadow sprite lies in
/// `art`. Its cull admits a sprite drawn half a tile from the anchor, after
/// [`cell_overlay_y_offset`] (up to 31 px up) and the east-west shift
/// (15 px left, 7 down).
pub(crate) fn bridge_shadow_window(
    terrain: &ResolvedTerrainGrid,
    art: ArtExtent,
    cam_x: f32,
    cam_y: f32,
    sw: f32,
    sh: f32,
) -> CellWindow {
    // The terrain range includes the art base (deck minus four) and
    // the lowest ground. The projection can start at the deck itself.
    let mut levels = terrain.level_span();
    if terrain.bridge_spans().is_some() {
        levels.max = levels.max.saturating_add(BRIDGE_DECK_HEIGHT_LEVELS as i8);
    }
    CellWindow::covering(
        AnchorBounds {
            left: cam_x - TILE_WIDTH / 2.0 - art.right,
            top: cam_y - TILE_HEIGHT / 2.0 - art.bottom - BRIDGE_SHADOW_EW_DY as f32,
            right: cam_x + sw - TILE_WIDTH / 2.0 - art.left - BRIDGE_SHADOW_EW_DX as f32,
            bottom: cam_y + sh - TILE_HEIGHT / 2.0 - art.top - BRIDGE_BODY_Y_OFFSET_STATE_9_TO_17,
        },
        levels,
    )
}

/// CellClass::DrawOverlay_Shadow @ 0047F510, called by the second
/// Tactical cell sweep (006D7031..006D71CD). Read live overlay/state;
/// structural deck admission and body frame jitter do not apply to shadows.
/// Native execution: tools/spatial_oracle/bridge_shadow_render.py.
///
/// Only cells and entries inside `window` are candidates; a window from
/// [`bridge_shadow_window`] holds every one the view admits. Returns the
/// number of trailing explicit-span shadows projected from their decks.
pub(crate) fn build_bridge_shadow_instances_inner(
    window: CellWindow,
    terrain: &ResolvedTerrainGrid,
    atlas: &dyn BridgeAtlasLookup,
    overlay_names: &BTreeMap<crate::rules::overlay_types::OverlayId, String>,
    overlay_entries: &[OverlayEntry],
    live_grid: Option<&crate::sim::overlay_grid::OverlayGrid>,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    rubble_types: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
    origin_y: f32,
    world_height: f32,
    cam_x: f32,
    cam_y: f32,
    sw: f32,
    sh: f32,
    out: &mut Vec<SpriteInstance>,
) -> u32 {
    // 0047F510 pairs the stencil's projection level with its Z adjustment.
    // Ordinary overlays still project from the live ground.
    let anchor = |cell: &ResolvedTerrainCell,
                  overlay: crate::rules::overlay_types::OverlayId,
                  raw_state: u8,
                  level: u8,
                  flags: u32| {
        let (mut sx, mut sy) = terrain::iso_to_screen(cell.rx, cell.ry, level);
        sy += cell_overlay_y_offset(overlay, flags, raw_state);
        if flags & crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF != 0 {
            if (9..=17).contains(&raw_state) {
                sx += BRIDGE_SHADOW_EW_DX as f32;
                sy += BRIDGE_SHADOW_EW_DY as f32;
            }
        }
        [sx, sy]
    };
    let mut cells: Vec<_> = window
        .terrain_cells_where(terrain, move |rx, ry| {
            live_grid.is_some_and(|grid| grid.cell(rx, ry).overlay_id.is_some())
        })
        .filter_map(|cell| {
            let live = live_grid?.cell(cell.rx, cell.ry);
            let overlay = live.overlay_id?;
            let name = overlay_names.get(&overlay)?;
            if !is_high_bridge_body_identity(overlay, name) {
                return None;
            }
            let sprite = atlas.shadow_entry(name, u16::from(live.overlay_data))?;
            let level = cell.high_bridge_art_base_level();
            Some((
                cell,
                anchor(
                    cell,
                    overlay,
                    live.overlay_data,
                    level,
                    cell.bridge_facts.raw_flags,
                ),
                sprite,
                None,
                level,
                false,
            ))
        })
        .collect();
    cells.extend(
        span_art(terrain, window).filter_map(|(cell, overlay, state, base)| {
            let sprite = atlas.shadow_entry(overlay_names.get(&overlay)?, u16::from(state))?;
            // Keep the original stencil UVs. Its quad spans every possible
            // receiver from this deck to the lowest ground, including gaps
            // in intervening bridges. The fragment selects one source row.
            let level = base + BRIDGE_DECK_HEIGHT_LEVELS as u8;
            Some((
                cell,
                anchor(
                    cell,
                    overlay,
                    state,
                    level,
                    crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF,
                ),
                sprite,
                None,
                level,
                // The receiving surface retains its depth for later vehicles.
                true,
            ))
        }),
    );
    // Wall damage owns its current identity/data in OverlayGrid. The published
    // index supplies iteration anchors, including paid construction and erased
    // tombstones; its cached frame is not live state.
    // Original 0047F510 has no Wall exclusion (concrete_wall_render.json).
    for entry in overlay_entries
        .iter()
        .filter(|entry| window.contains(entry.rx, entry.ry))
    {
        let live_cell = live_grid.map(|grid| grid.cell(entry.rx, entry.ry));
        let Some((overlay, frame)) =
            super::overlays::overlay_render_identity(entry.overlay_id, entry.frame, live_cell)
        else {
            continue;
        };
        let Some(flags) = registry.and_then(|registry| registry.flags(overlay)) else {
            continue;
        };
        let Some(name) = overlay_names.get(&overlay) else {
            continue;
        };
        // High identities are already represented by their retained geometry.
        if is_high_bridge_body_identity(overlay, name) {
            continue;
        }
        let Some(cell) = terrain.cell(entry.rx, entry.ry) else {
            continue;
        };
        // Native47F5DA tests Crate before IsRubble. A crate uses its own
        // image, independently of any recorded BuildingType.
        let (sprite, proxy) = if flags.is_rubble && !flags.crate_type {
            let Some(type_id) = live_cell.and_then(|cell| cell.rubble_building_type) else {
                continue;
            };
            let Some((rules, interner)) = rubble_types else {
                continue;
            };
            let Some(art) = rules.building_rubble_art(interner.resolve(type_id)) else {
                continue;
            };
            // Tactical6D70CF -> Cell47FDE0 uses the overlay image's own
            // shadow rectangle BEFORE Cell47F65C selects building art.
            // Out-of-range retained data or a missing proxy must stay silent.
            let Some(proxy) = atlas.shadow_entry(name, u16::from(frame)) else {
                continue;
            };
            let Some(sprite) = atlas.shadow_entry(
                &crate::render::overlay_atlas::rubble_image_name(&art.shp),
                art.shadow_frame,
            ) else {
                continue;
            };
            (sprite, Some(proxy))
        } else {
            // Original Tactical6D70BC..6D719F and Cell47F641..47F649
            // admit every ordinary overlay by its actual shadow frame,
            // without a Wall/Crate/IsARock predicate.
            let Some(sprite) = atlas.shadow_entry(
                name,
                // BOTH drawing47F5E2 and outer bounds47FE3F force0 for
                // Crate, despite live Mark dataFF; this same selected entry
                // supplies the crop for viewport admission and drawing.
                u16::from(if flags.crate_type { 0 } else { frame }),
            ) else {
                continue;
            };
            (sprite, None)
        };
        // Empty resource shadow frames do not enter the diagonal sort. The
        // atlas owns this immutable stencil; retain its entry rather than a
        // second name/frame lookup or a per-frame image copy.
        cells.push((
            cell,
            anchor(
                cell,
                overlay,
                frame,
                cell.level,
                if terrain
                    .bridge_spans()
                    .is_some_and(|s| !s.column((cell.rx, cell.ry)).is_empty())
                {
                    0
                } else {
                    cell.bridge_facts.raw_flags
                },
            ),
            sprite,
            proxy,
            cell.level,
            false,
        ));
    }
    // Tactical6D70D0 -> 47FDE0 -> 421B60 requires positive intersection.
    // A crate uses the same forced-data0 crop for this gate and drawing;
    // rubble additionally has an independent overlay-image proxy.
    let shadow_size = |entry: &OverlaySpriteEntry, level: u8, projected: bool| {
        let mut size = entry.pixel_size;
        if projected {
            size[1] +=
                (f32::from(level) - f32::from(terrain.level_span_min())) * terrain::HEIGHT_STEP;
        }
        size
    };
    cells.retain(|&(_, [sx, sy], spr, proxy, level, projected)| {
        let intersects_view = |entry: &OverlaySpriteEntry| {
            let x = sx + TILE_WIDTH / 2.0 + entry.offset_x;
            let y = sy + TILE_HEIGHT / 2.0 + entry.offset_y;
            x + entry.pixel_size[0] > cam_x
                && x < cam_x + sw
                && y + shadow_size(entry, level, projected)[1] > cam_y
                && y < cam_y + sh
        };
        proxy.is_none_or(|proxy| intersects_view(proxy)) && intersects_view(spr)
    });
    // The native shadow sweep descends diagonals (X+Y, 0x006D7023), advancing
    // X within each (0x006D7006/0x006D700F). Neither elevation, atlas frame
    // nor the compatibility depth scalar owns the order in which an overlap
    // reads the previous color and Z stores. Explicit spans share a single
    // snapshot after the native sweep, so keep them contiguous in the buffer.
    cells.sort_by_key(|(cell, _, _, _, _, projected)| {
        (*projected, cell_sweep_key(cell.rx, cell.ry))
    });
    let mut projected_count = 0;
    for (_, [sx, sy], spr, _, level, projected) in cells {
        projected_count += u32::from(projected);
        let position = [
            sx + TILE_WIDTH / 2.0 + spr.offset_x,
            sy + TILE_HEIGHT / 2.0 + spr.offset_y,
        ];
        let z_adjust = crate::render::native_z::ground_anchored_z_adjust(
            i32::from(level as i8),
            crate::render::native_z::SHP_DRAW_Z_ADJUST_PX,
        );
        out.push(SpriteInstance {
            position,
            size: shadow_size(spr, level, projected),
            uv_origin: spr.uv_origin,
            uv_size: spr.uv_size,
            depth: compute_sprite_depth_params(origin_y, world_height, position[1], level),
            z_adjust: z_adjust as f32,
            z_gradient: crate::render::native_z::ZGradient::Flat as u32,
            ..Default::default()
        });
    }
    projected_count
}

pub(crate) fn build_bridge_shadow_instances(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    settings: &RetailOptionsProfile,
    out: &mut Vec<SpriteInstance>,
) -> u32 {
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return 0;
    };
    let Some(terrain) = sim.resolved_terrain() else {
        return 0;
    };
    let Some(atlas) = match_state.match_presentation.atlases().bridge_atlas() else {
        return 0;
    };
    let (origin_y, world_height) = match_state
        .match_presentation
        .map_view()
        .terrain_grid()
        .map(|g| (g.origin_y, g.world_height))
        .unwrap_or((0.0, 1.0));
    let (cam_x, cam_y) = (match_state.input.camera_x(), match_state.input.camera_y());
    // The shadow window is cut from the camera, the frame's corner, so it
    // takes the centring size: the battlefield and its offset on both sides.
    let (width, height) = crate::app::input::camera::tactical_centring_size(
        platform,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    let zoom = match_state.input.zoom_level().max(f32::EPSILON);
    let (sw, sh) = (width as f32 / zoom, height as f32 / zoom);
    let window = bridge_shadow_window(terrain, atlas.shadow_extent(), cam_x, cam_y, sw, sh);
    // The shadow sweep needs the same visibility check as the body sweep.
    let concealment = (config.fog_conceals_objects(sim.session())
        && !match_state.sandbox_full_visibility())
        .then(|| {
            let viewer =
                crate::app::input::commands::preferred_local_owner_name(&match_state.sim_runtime)
                    .as_deref()
                    .and_then(|name| sim.interner().get(name));
            (
                viewer,
                overlay_registry,
                super::helpers::effective_fog_of_war(sim, viewer),
            )
        });
    let shown = |entry: &&OverlayEntry| {
        let Some((viewer, registry, fog_of_war)) = concealment else {
            return true;
        };
        let live_cell = sim.overlay_grid().map(|grid| grid.cell(entry.rx, entry.ry));
        let Some((overlay, _)) =
            super::overlays::overlay_render_identity(entry.overlay_id, entry.frame, live_cell)
        else {
            return true;
        };
        !super::overlays::translucent_fog_conceals_overlay(
            registry.and_then(|registry| registry.flags(overlay)),
            live_cell.and_then(|cell| cell.wall_owner),
            (entry.rx, entry.ry),
            viewer,
            Some(sim.fog()),
            fog_of_war,
            Some(terrain),
        )
    };
    let overlays = match_state.match_presentation.map_view().overlays();
    let build = |window: CellWindow, entries: &[OverlayEntry], out: &mut Vec<SpriteInstance>| {
        build_bridge_shadow_instances_inner(
            window,
            terrain,
            atlas,
            match_state.match_presentation.map_view().overlay_names(),
            entries,
            sim.overlay_grid(),
            overlay_registry,
            rules.map(|rules| (rules, sim.interner())),
            origin_y,
            world_height,
            cam_x,
            cam_y,
            sw,
            sh,
            out,
        )
    };
    let start = out.len();
    let entries: Vec<_> = overlays.entries_in(window).filter(shown).copied().collect();
    let projected_count = build(window, &entries, out);
    if cfg!(debug_assertions) && window != CellWindow::Whole {
        let entries: Vec<_> = overlays.iter().filter(shown).copied().collect();
        let mut whole = Vec::new();
        assert_eq!(
            projected_count,
            build(CellWindow::Whole, &entries, &mut whole)
        );
        assert!(
            bytemuck::cast_slice::<_, u8>(&out[start..]) == bytemuck::cast_slice::<_, u8>(&whole),
            "the shadow window changed the shadow sweep"
        );
    }
    projected_count
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;

    #[test]
    fn elevated_bridge_bodies_and_shadows_share_an_anchor_without_an_overlay_grid() {
        use crate::map::bridge_spans::BridgeSpans;
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        use crate::rules::ini_parser::IniFile;
        struct Atlas(OverlaySpriteEntry);
        impl BridgeAtlasLookup for Atlas {
            fn body_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                Some(&self.0)
            }
            fn shadow_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                Some(&self.0)
            }
        }
        let atlas = Atlas(OverlaySpriteEntry {
            uv_origin: [0.; 2],
            uv_size: [1.; 2],
            pixel_size: [60., 30.],
            offset_x: 0.,
            offset_y: 0.,
            draw_point_offset: [0; 2],
            extended: false,
            page: 0,
        });
        let names = BTreeMap::from([(24, "BRIDGE1".to_string()), (238, "BRIDGE4".to_string())]);
        let mut t = test_grid(32, 32, test_flat_cell);
        let ini = IniFile::from_str(
            "[Map]\nSize=0,0,16,16\n[VERABridgeSpans]\n1=Concrete,X,13,16,19,16,4\n2=Wood,Y,16,13,16,19,8",
        );
        let spans = BridgeSpans::parse(&ini, &crate::map::map_file::parse_header(&ini).unwrap())
            .unwrap()
            .unwrap();
        let lower = spans.at_level((16, 16), 4).unwrap().section;
        t.install_bridge_spans(spans);
        for count in [14, 13] {
            let mut bodies = vec![];
            let mut shadows = vec![];
            build_bridge_body_instances_inner(
                &t,
                None,
                &atlas,
                &names,
                &CellLightGrid::new(),
                0.,
                5000.,
                -500.,
                0.,
                1000.,
                1000.,
                &mut bodies,
            );
            let projected_count = build_bridge_shadow_instances_inner(
                CellWindow::Whole,
                &t,
                &atlas,
                &names,
                &[],
                None,
                None,
                None,
                0.,
                5000.,
                -500.,
                0.,
                1000.,
                1000.,
                &mut shadows,
            );
            assert_eq!(bodies.len(), count);
            assert_eq!(shadows.len(), count);
            assert_eq!(projected_count as usize, count);
            for shadow in &shadows {
                assert_eq!(shadow.uv_size, [1.; 2]);
                match shadow.z_adjust {
                    -62.0 => assert_eq!(shadow.size, [60., 90.]),
                    -122.0 => assert_eq!(shadow.size, [60., 150.]),
                    _ => panic!("unexpected deck height"),
                }
            }
            let shared: Vec<_> = bodies.iter().filter(|b| b.cell == (16, 16)).collect();
            assert_eq!(shared.len(), count - 12);
            if count == 14 {
                assert!(shared[0].instance.position[1] > shared[1].instance.position[1]);
                assert!(t.damage_span_section(lower, true));
            }
        }
    }

    #[test]
    fn rubble_origin_emits_its_building_shadow_in_the_cell_sweep() {
        use crate::map::overlay::OverlayEntry;
        use crate::render::overlay_atlas::OverlaySpriteEntry;
        use crate::rules::{ini_parser::IniFile, overlay_types::OverlayTypeRegistry};

        struct Atlas {
            proxy: OverlaySpriteEntry,
            building: OverlaySpriteEntry,
        }
        impl BridgeAtlasLookup for Atlas {
            fn body_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                None
            }
            fn shadow_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
                match (name, frame) {
                    ("RUBBLE", 0) => Some(&self.proxy),
                    ("__rubble::CTHSE05.SHP", 7) => Some(&self.building),
                    _ => None,
                }
            }
        }
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str("[OverlayTypes]\n0=RUBBLE\n[RUBBLE]\nIsRubble=yes\n"),
            None,
        );
        let terrain = crate::map::resolved_terrain::test_grid(
            8,
            8,
            crate::map::resolved_terrain::test_flat_cell,
        );
        let mut interner = crate::sim::intern::StringInterner::new();
        let building = interner.intern("CAHSE05");
        let mut rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n0=CAHSE05\n",
        ))
        .unwrap();
        rules.set_building_rubble_art_for_test(
            "CAHSE05",
            crate::rules::building_rubble::RubbleArt {
                shp: "CTHSE05.SHP".into(),
                body_frame: 3,
                shadow_frame: 7,
                picture: None,
            },
        );
        let mut grid = crate::sim::overlay_grid::OverlayGrid::new(8, 8);
        let entries: Vec<_> = [(4, 4), (4, 5)]
            .into_iter()
            .map(|(rx, ry)| {
                grid.cell_mut_for_test(rx, ry).overlay_id = Some(0);
                OverlayEntry {
                    rx,
                    ry,
                    overlay_id: 0,
                    frame: 0,
                }
            })
            .collect();
        grid.cell_mut_for_test(4, 4).rubble_building_type = Some(building);
        let atlas = Atlas {
            proxy: OverlaySpriteEntry {
                uv_origin: [0.0; 2],
                uv_size: [1.0; 2],
                pixel_size: [29.0, 15.0],
                offset_x: -4.0,
                offset_y: -7.0,
                draw_point_offset: [0; 2],
                extended: false,
                page: 0,
            },
            building: OverlaySpriteEntry {
                uv_origin: [0.0; 2],
                uv_size: [1.0; 2],
                pixel_size: [74.0, 37.0],
                offset_x: -50.0,
                offset_y: 1.0,
                draw_point_offset: [0; 2],
                extended: false,
                page: 0,
            },
        };
        let emit = |grid: &crate::sim::overlay_grid::OverlayGrid, viewport: [f32; 4]| {
            let mut out = Vec::new();
            build_bridge_shadow_instances_inner(
                CellWindow::Whole,
                &terrain,
                &atlas,
                &BTreeMap::from([(0, "RUBBLE".into())]),
                &entries,
                Some(&grid),
                Some(&registry),
                Some((&rules, &interner)),
                0.0,
                5000.0,
                viewport[0],
                viewport[1],
                viewport[2],
                viewport[3],
                &mut out,
            );
            out
        };
        let viewport = [-1000.0, -1000.0, 4000.0, 4000.0];
        let out = emit(&grid, viewport);
        // Original 47F641..47F696 admits IsRubble only at Cell+40's
        // recorded building type; the other foundation cell has no draw.
        assert_eq!(
            out.len(),
            1,
            "the destroyed building's origin owns its shadow"
        );
        grid.cell_mut_for_test(4, 4).rubble_building_type = None;
        assert!(emit(&grid, viewport).is_empty(), "cleared origin type");
        grid.cell_mut_for_test(4, 4).rubble_building_type = Some(building);
        grid.cell_mut_for_test(4, 4).overlay_id = None;
        assert!(emit(&grid, viewport).is_empty(), "erased live overlay");
        grid.cell_mut_for_test(4, 4).overlay_id = Some(0);
        grid.cell_mut_for_test(4, 4).overlay_data = 255;
        assert!(
            emit(&grid, viewport).is_empty(),
            "retained data misses the proxy frame"
        );
        grid.cell_mut_for_test(4, 4).overlay_data = 0;
        let cell = terrain.cell(4, 4).unwrap();
        let point = crate::map::terrain::iso_to_screen(4, 4, cell.level);
        let outside_proxy = [point.0 + 30.0 - 45.0, point.1 + 15.0 - 10.0, 10.0, 100.0];
        assert!(
            emit(&grid, outside_proxy).is_empty(),
            "building stencil overlap cannot bypass native rock-proxy admission"
        );
    }

    #[test]
    fn live_overlays_and_high_bridges_share_native_shadow_sweep_order() {
        use crate::map::overlay::OverlayEntry;
        use crate::render::overlay_atlas::OverlaySpriteEntry;
        use crate::rules::{ini_parser::IniFile, overlay_types::OverlayTypeRegistry};
        struct Atlas(BTreeMap<u16, OverlaySpriteEntry>);
        impl BridgeAtlasLookup for Atlas {
            fn body_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                None
            }
            fn shadow_entry(&self, _: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
                self.0.get(&frame)
            }
        }
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str(
                "[OverlayTypes]\n0=WALL\n1=OTHER\n[WALL]\nWall=yes\n[OTHER]\nWall=no\n",
            ),
            None,
        );
        let terrain = crate::map::resolved_terrain::test_grid(
            8,
            8,
            crate::map::resolved_terrain::test_flat_cell,
        );
        let mut grid = crate::sim::overlay_grid::OverlayGrid::new(8, 8);
        let high = grid.cell_mut_for_test(5, 5);
        high.overlay_id = Some(0x18);
        high.overlay_data = 9;
        let mut entries = Vec::new();
        for (rx, ry, published_id, live_id, frame) in [
            (4, 4, 0, Some(0), 36),
            (5, 6, 0, Some(0), 20),
            (6, 6, 0, None, 0),
            (7, 6, 0, Some(1), 5),
            (7, 7, 1, Some(1), 5),
        ] {
            entries.push(OverlayEntry {
                rx,
                ry,
                overlay_id: published_id,
                frame: 5,
            });
            let cell = grid.cell_mut_for_test(rx, ry);
            cell.overlay_id = live_id;
            cell.overlay_data = frame;
        }
        let atlas = Atlas(
            [5, 9, 20, 36]
                .into_iter()
                .map(|frame| {
                    (
                        frame,
                        OverlaySpriteEntry {
                            uv_origin: [f32::from(frame), 0.0],
                            uv_size: [1.0; 2],
                            pixel_size: [1.0; 2],
                            offset_x: 0.0,
                            offset_y: 0.0,
                            draw_point_offset: [0; 2],
                            extended: false,
                            page: 0,
                        },
                    )
                })
                .collect(),
        );
        let mut instances = Vec::new();
        build_bridge_shadow_instances_inner(
            CellWindow::Whole,
            &terrain,
            &atlas,
            &BTreeMap::from([
                (0, "WALL".into()),
                (1, "OTHER".into()),
                (0x18, "BRIDGE1".into()),
            ]),
            &entries,
            Some(&grid),
            Some(&registry),
            None,
            0.0,
            5000.0,
            -1000.0,
            -1000.0,
            4000.0,
            4000.0,
            &mut instances,
        );
        // Original Tactical traversal descends diagonals across every type.
        // Tags observe actual submissions, not the cache lookup order. Live
        // damage overrides cached5; erased/replaced anchors emit no stale
        // WALL artwork and the published OTHER emits its own ordinary shadow.
        assert_eq!(
            instances
                .iter()
                .map(|sprite| sprite.uv_origin[0])
                .collect::<Vec<_>>(),
            [5.0, 20.0, 9.0, 36.0],
        );
    }

    #[test]
    fn high_body_live_fields_match_original_caller_controls() {
        use crate::render::overlay_atlas::OverlaySpriteEntry;
        struct Atlas {
            entry: OverlaySpriteEntry,
            frames: std::cell::RefCell<Vec<u16>>,
        }
        impl BridgeAtlasLookup for Atlas {
            fn body_entry(&self, _: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
                self.frames.borrow_mut().push(frame);
                Some(&self.entry)
            }
            fn shadow_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                None
            }
        }
        let packet: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/bridge_body_render.json",
        ))
        .unwrap();
        for row in packet["controls"].as_array().unwrap() {
            let input = &row["input"];
            let flags = input["flags"].as_u64().unwrap() as u32;
            // The unraised ordinary-image arm belongs to the ordinary overlay owner.
            if flags & crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF == 0 {
                continue;
            }
            let rx = input["coords"][0].as_u64().unwrap() as u16;
            let ry = input["coords"][1].as_u64().unwrap() as u16;
            let (mut terrain, overlays) =
                test_bridge_grid(&[((rx, ry), 0x18, input["state"].as_u64().unwrap() as u8)]);
            let cell = terrain.cell_mut_for_test(rx, ry).unwrap();
            cell.level = input["level"].as_i64().unwrap() as u8;
            cell.bridge_facts.raw_flags = flags;
            // Deliberately stale derived deck height must never own body geometry.
            cell.bridge_deck_level = 99;
            let atlas = Atlas {
                entry: OverlaySpriteEntry {
                    uv_origin: [0.0; 2],
                    uv_size: [1.0; 2],
                    pixel_size: [60.0, 30.0],
                    offset_x: 0.0,
                    offset_y: 0.0,
                    draw_point_offset: [0; 2],
                    extended: false,
                    page: 0,
                },
                frames: Default::default(),
            };
            let mut out = Vec::new();
            build_bridge_body_instances_inner(
                &terrain,
                Some(&overlays),
                &atlas,
                &BTreeMap::from([(0x18, "BRIDGE1".into())]),
                &CellLightGrid::new(),
                0.0,
                5000.0,
                -1000.0,
                -1000.0,
                4000.0,
                4000.0,
                &mut out,
            );
            let draw = &row["draws"][0];
            assert_eq!(
                *atlas.frames.borrow(),
                vec![draw["frame"].as_u64().unwrap() as u16],
                "{}",
                row["name"]
            );
            assert_eq!(out.len(), 1, "{}", row["name"]);
            assert_eq!(
                out[0].instance.z_adjust,
                draw["z_adjust"].as_i64().unwrap() as f32,
                "{}",
                row["name"]
            );
            assert_eq!(
                out[0].instance.z_gradient,
                draw["gradient"].as_u64().unwrap() as u32
            );
        }
    }

    /// A fixed deck can lift the body into view even above the grid's
    /// ground-level span. Its shadow stays on the ground. A wide stock
    /// shadow still reaches into the view from columns to its left.
    #[test]
    fn view_windows_keep_level_lifted_and_wide_boundary_bridges() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::render::overlay_atlas::OverlaySpriteEntry;
        struct Atlas(OverlaySpriteEntry);
        impl BridgeAtlasLookup for Atlas {
            fn body_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                Some(&self.0)
            }
            fn shadow_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                Some(&self.0)
            }
        }
        // (cell, level, state). Only its 8 levels (120 px) lift the east-west
        // bridge's body into the cull, from rows below the view; the other
        // anchor sits 240 px left of the view, where only its 300 px shadow
        // reaches in.
        let bridges = [((26, 16), 8, 9), ((3, 10), 0, 0)];
        let mut terrain = crate::map::resolved_terrain::test_grid(40, 40, |rx, ry| {
            let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
            if let Some(&(_, level, _)) = bridges.iter().find(|(at, ..)| *at == (rx, ry)) {
                cell.level = level;
                cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                    | crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF;
            }
            cell
        });
        let lifted = bridges[0].0;
        terrain.apply_runtime_bridge_mark_stamp(
            BridgeFlagStamp::new(lifted, 6, true),
            BridgeStampFamily::Nesw,
        );
        // Rebuild the level span from the lowered ground, as on terrain
        // restore. The stamped bridge facts carry the old base level.
        let mut cells: Vec<_> = terrain.iter().cloned().collect();
        cells
            .iter_mut()
            .find(|cell| (cell.rx, cell.ry) == lifted)
            .unwrap()
            .level = 0;
        let terrain = ResolvedTerrainGrid::from_cells(40, 40, cells);
        assert_eq!(terrain.level_span().max, 8);
        assert_eq!(terrain.corrected_high_bridge_deck_level(lifted), Some(12));

        let mut live = crate::sim::overlay_grid::OverlayGrid::new(40, 40);
        for ((rx, ry), _, state) in bridges {
            let cell = live.cell_mut_for_test(rx, ry);
            cell.overlay_id = Some(if state == 9 { 0x19 } else { 0x18 });
            cell.overlay_data = state;
        }
        let atlas = Atlas(OverlaySpriteEntry {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [300.0, 160.0],
            offset_x: -60.0,
            offset_y: -150.0,
            draw_point_offset: [0; 2],
            extended: false,
            page: 0,
        });
        let names = BTreeMap::from([(0x18, "BRIDGE1".into()), (0x19, "BRIDGE2".into())]);
        let [cam_x, cam_y, sw, sh] = [0.0, 0.0, 600.0, 400.0];
        let mut lights = CellLightGrid::new();
        lights.insert_profiled_light(lifted, [1.; 3], 0.5);
        let mut light = lights.cell_light_at(lifted).unwrap().clone();
        light.bottom_scalar = 725;
        lights.insert_light(lifted, light);
        let mut bodies = Vec::new();
        build_bridge_body_instances_inner(
            &terrain,
            Some(&live),
            &atlas,
            &names,
            &lights,
            0.0,
            5000.0,
            cam_x,
            cam_y,
            sw,
            sh,
            &mut bodies,
        );
        assert_eq!(
            bodies.iter().map(|body| body.cell).collect::<Vec<_>>(),
            [(3, 10), (26, 16)]
        );
        let body = &bodies[1].instance;
        assert_eq!(body.tint, [0.5; 3]);
        assert_eq!(body.palette_light.brightness(), 725);
        assert_eq!(bodies[0].instance.palette_light.brightness(), 1000);
        assert_eq!(body.position, [240.0, 359.0]);
        assert_eq!(body.z_adjust, -182.0);
        assert_eq!(
            body.depth,
            crate::render::native_z::depth_for_row(479.0, 0.0, 5000.0)
        );

        let shadows = |window| {
            let mut out = Vec::new();
            build_bridge_shadow_instances_inner(
                window,
                &terrain,
                &atlas,
                &names,
                &[],
                Some(&live),
                None,
                None,
                0.0,
                5000.0,
                cam_x,
                cam_y,
                sw,
                sh,
                &mut out,
            );
            out
        };
        let window =
            bridge_shadow_window(&terrain, ArtExtent::of([&atlas.0]), cam_x, cam_y, sw, sh);
        assert!(!window.contains(0, 39), "the window is a strict subset");
        let windowed = shadows(window);
        assert_eq!(windowed.len(), 2);
        assert_eq!(windowed[0].position, [225.0, 366.0]);
        assert_eq!(windowed[0].z_adjust, -122.0);
        assert_eq!(windowed[1].position, [-270.0, 59.0]);
        assert_eq!(windowed[1].z_adjust, -2.0);
        assert!(
            bytemuck::cast_slice::<_, u8>(&windowed)
                == bytemuck::cast_slice::<_, u8>(&shadows(CellWindow::Whole))
        );
    }

    fn test_bridge_grid(
        cells: &[((u16, u16), crate::rules::overlay_types::OverlayId, u8)],
    ) -> (ResolvedTerrainGrid, crate::sim::overlay_grid::OverlayGrid) {
        let width = cells.iter().map(|c| c.0.0).max().unwrap() + 1;
        let height = cells.iter().map(|c| c.0.1).max().unwrap() + 1;
        let mut terrain = crate::map::resolved_terrain::test_grid(
            width,
            height,
            crate::map::resolved_terrain::test_flat_cell,
        );
        let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(width, height);
        for &((x, y), overlay, state) in cells {
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                | crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF;
            let live = overlays.cell_mut_for_test(x, y);
            live.overlay_id = Some(overlay);
            live.overlay_data = state;
        }
        (terrain, overlays)
    }

    #[test]
    fn startup_numeric_high_identity_emits_custom_named_body_and_shadow() {
        use crate::map::lighting::CellLightGrid;
        use crate::render::overlay_atlas::OverlaySpriteEntry;

        struct MockAtlas {
            entry: OverlaySpriteEntry,
            body_queries: std::cell::RefCell<Vec<(String, u16)>>,
            shadow_queries: std::cell::RefCell<Vec<(String, u16)>>,
        }
        impl BridgeAtlasLookup for MockAtlas {
            fn body_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
                self.body_queries
                    .borrow_mut()
                    .push((name.to_string(), frame));
                (name == "HIGHANCHOR" && frame == 1).then_some(&self.entry)
            }

            fn shadow_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
                self.shadow_queries
                    .borrow_mut()
                    .push((name.to_string(), frame));
                (name == "HIGHANCHOR" && frame == 1).then_some(&self.entry)
            }
        }

        // Healthy NS variant 1 is state byte 1.
        let (terrain, overlays) = test_bridge_grid(&[((5, 5), 0x18, 1)]);
        let atlas = MockAtlas {
            entry: OverlaySpriteEntry {
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                pixel_size: [60.0, 30.0],
                offset_x: 0.0,
                offset_y: 0.0,
                draw_point_offset: [0; 2],
                extended: false,
                page: 0,
            },
            body_queries: std::cell::RefCell::new(Vec::new()),
            shadow_queries: std::cell::RefCell::new(Vec::new()),
        };
        let overlay_names = BTreeMap::from([(0x18, "HIGHANCHOR".to_string())]);
        let lighting_grid = CellLightGrid::new();
        let (cell_x, cell_y) = terrain::iso_to_screen(5, 5, 4);
        let (cam_x, cam_y) = (cell_x - 400.0, cell_y - 300.0);
        let mut bodies = Vec::new();
        let mut shadows = Vec::new();

        build_bridge_body_instances_inner(
            &terrain,
            Some(&overlays),
            &atlas,
            &overlay_names,
            &lighting_grid,
            0.0,
            5000.0,
            cam_x,
            cam_y,
            800.0,
            600.0,
            &mut bodies,
        );
        build_bridge_shadow_instances_inner(
            CellWindow::Whole,
            &terrain,
            &atlas,
            &overlay_names,
            &[],
            Some(&overlays),
            None,
            None,
            0.0,
            5000.0,
            cam_x,
            cam_y,
            800.0,
            600.0,
            &mut shadows,
        );

        assert_eq!(bodies.len(), 1, "numeric high identity must emit one body");
        assert_eq!(
            shadows.len(),
            1,
            "numeric high identity must emit one shadow"
        );
        assert_eq!(
            atlas.body_queries.into_inner(),
            vec![("HIGHANCHOR".to_string(), 1)]
        );
        assert_eq!(
            atlas.shadow_queries.into_inner(),
            vec![("HIGHANCHOR".to_string(), 1)]
        );
    }
}
