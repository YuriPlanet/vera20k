//! Static building pictures drawn separately from live buildings.
//! Campaigns use saved records. Matches remember enemy sites and show
//! unseen civilian houses in their original, unoccupied colours.

use crate::app::PlatformState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::render::draw_plan_lowering::{
    ObjectLayerPass, ObjectPieceInstance, ObjectTexture, lower_fogged_object_pieces,
};
use crate::app::presentation::world::PresentationMatch;
use crate::app::renderer_state::RendererState;
use crate::map::houses::HouseColorMap;
use crate::map::lighting::CellLightGrid;
use crate::render::batch::{DepthAxis, SpriteInstance};
use crate::render::locomotor_visual::HighTerrainLift;
use crate::render::native_z::{self, ZGradient, pack_z_gradient};
use crate::render::palette_light::PaletteLight;
use crate::render::sprite_atlas::{ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey, SpriteAtlas};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::rules::house_colors::{HouseColorIndex, NO_REMAP};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::vision::{
    FoggedDrawKind, FoggedObjectFootprintRecord, FoggedObjectId, FrozenBuilding,
};
use crate::ui::game_screen::GameScreen;
use smol_str::StrExt;

pub(crate) fn build_fogged_instances(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    frame: Option<&crate::app::presentation::frame::PresentationFrame>,
    settings: &RetailOptionsProfile,
    high_terrain: HighTerrainLift,
) -> ObjectLayerPass {
    let (Some(runtime), Some(atlas)) = (
        match_state.sim_runtime.presentation(),
        match_state.match_presentation.atlases().sprite_atlas(),
    ) else {
        return ObjectLayerPass::default();
    };
    if match_state.sandbox_full_visibility() {
        return ObjectLayerPass::default();
    }
    let sim = &runtime.simulation;
    let Some(viewer) =
        crate::app::input::commands::preferred_local_owner_name(&match_state.sim_runtime)
            .and_then(|owner| sim.interner().get(&owner))
    else {
        return ObjectLayerPass::default();
    };
    if !super::helpers::effective_fog_of_war(sim, Some(viewer)) {
        return ObjectLayerPass::default();
    }
    let presentation = &match_state.match_presentation;
    let input = FrozenDrawInputs {
        interner: sim.interner(),
        terrain: sim.resolved_terrain(),
        rules: &runtime.resources.rules,
        atlas,
        lighting: presentation.effects().lighting().grid(),
        house_colors: presentation.effective_house_color_map(),
        axis: super::depth_axis(&match_state.match_presentation),
        building_zshape: presentation
            .atlases()
            .building_zshape()
            .map(|zshape| zshape.frame_offset),
        view_left: crate::app::presentation::render::tactical_world_view(
            platform,
            renderer,
            screen,
            match_state,
            settings,
        )
        .camera[0],
        detail_level: presentation.in_game_options().detail_level as i32,
        high_terrain,
        smooth_lighting: renderer.smooth_lightmap.is_enabled(),
    };
    // A saved picture far off the view puts no pixel on it: its cell passes
    // it by before its pieces are built and uploaded. DrawAll4D1890's order
    // among the rest stands.
    let zoom = match_state.input.zoom_level();
    let camera = [match_state.input.camera_x(), match_state.input.camera_y()];
    let viewport = [
        renderer.render_width(screen) as f32 / zoom,
        renderer.render_height(screen) as f32 / zoom,
    ];
    let window = frozen_building_window(sim.resolved_terrain(), camera, viewport);
    if sim.session().uses_match_fog() {
        // The hidden garrison has no live draw, flag, health or occupant pips.
        // Render only the original civilian shell, even during a sight change.
        let skips = renderer.unit_frame.zshape_skips();
        let mut pictures: Vec<_> = frame
            .into_iter()
            .flat_map(|frame| frame.structures())
            .filter_map(|building| {
                let owner = building.structure_art()?.civilian_exterior?;
                if building.lifecycle.in_limbo()
                    || !building.is_object_alive()
                    || !window.contains(building.position.rx(), building.position.ry())
                {
                    return None;
                }
                let location = building.hud.location;
                let level = location.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
                let pieces = building_picture_pieces(
                    &input,
                    owner,
                    location,
                    level,
                    BuildingPicture::Civilian(building.type_ref()),
                    skips,
                );
                Some((building.stable_id(), pieces))
            })
            .collect();
        let sight = sim.fog().client_sight(viewer);
        for (id, site) in presentation.fog_memory().ghosts(viewer) {
            let (x, y) = site.cell;
            if !window.contains(x, y)
                || !input
                    .interner
                    .object_type(site.kind, input.rules)
                    .is_some_and(|kind| {
                        sight.shows_foundation(site.cell, &kind.foundation, false, input.terrain)
                    })
            {
                continue;
            }
            let level = site.location.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
            let pieces = building_picture_pieces(
                &input,
                site.owner,
                site.location,
                level,
                BuildingPicture::LastSeen(site),
                skips,
            );
            pictures.push((id, pieces));
        }
        for (id, at, contact) in presentation.radar_coverage().echoes(viewer) {
            let (x, y) = (at[0] as u16, at[1] as u16);
            if !window.contains(x, y) || !sight.shows_objects_at(x, y, false, input.terrain) {
                continue;
            }
            pictures.push((
                id,
                mobile_picture(&input, presentation.atlases().unit_atlas(), at, contact),
            ));
        }
        return lower_fogged_object_pieces(pictures);
    }
    // Testing a rejected picture must not consume any of the visible slots.
    let near_view = |draw: &FrozenBuilding| {
        let near = frozen_building_in_window(draw, window);
        debug_assert!(
            near || frozen_building_pieces(&input, draw, &mut Default::default())
                .iter()
                .all(|piece| {
                    let [x, y] = piece.instance.position;
                    let [width, height] = piece.instance.size;
                    x >= camera[0] + viewport[0]
                        || y >= camera[1] + viewport[1]
                        || x + width <= camera[0]
                        || y + height <= camera[1]
                }),
            "the frozen building window left out a picture in view"
        );
        near
    };
    let fog = sim.fog();
    let snapshots = fogged_draw_order(
        fog.fogged_objects().values().filter(|record| {
            !record
                .occupied_cells
                .iter()
                .any(|&cell| fog.unit_sees_cell(viewer, cell, sim.resolved_terrain()))
        }),
        viewer,
        near_view,
    );
    let skips = renderer.unit_frame.zshape_skips();
    lower_fogged_object_pieces(
        snapshots
            .into_iter()
            .map(|(id, draw)| (id, frozen_building_pieces(&input, draw, skips))),
    )
}

/// The cells whose saved building picture can reach `camera`/`viewport`: the
/// view widened by [`super::shp::BUILDING_SLOT_WINDOW_SLACK`].
fn frozen_building_window(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    camera: [f32; 2],
    viewport: [f32; 2],
) -> crate::render::cell_window::CellWindow {
    let slack = super::shp::BUILDING_SLOT_WINDOW_SLACK;
    crate::render::cell_window::CellWindow::covering(
        crate::render::cell_window::AnchorBounds {
            left: camera[0] - slack,
            top: camera[1] - slack,
            right: camera[0] + viewport[0] + slack,
            bottom: camera[1] + viewport[1] + slack,
        },
        terrain.map_or_else(Default::default, |terrain| terrain.level_span()),
    )
}

/// Whether `draw`'s cell lies in `window`; a location off the cell grid
/// stays in, so only a known far cell is passed by.
fn frozen_building_in_window(
    draw: &FrozenBuilding,
    window: crate::render::cell_window::CellWindow,
) -> bool {
    match (
        u16::try_from(draw.location.x >> 8),
        u16::try_from(draw.location.y >> 8),
    ) {
        (Ok(rx), Ok(ry)) => window.contains(rx, ry),
        _ => true,
    }
}

/// FoggedObjectClass::DrawAll @ 0x004D1890 gates each saved picture on its
/// retained visible byte at4D18F7, not current sight or a live source object.
/// Constructor4D0EF0 supplies the signed sort key;4D18C6 sorts with4D2ED0.
/// Only `viewer`'s pictures `near_view` keeps are drawn; the cheap tests go
/// first, and every test only reads.
fn fogged_draw_order<'a>(
    records: impl Iterator<Item = &'a FoggedObjectFootprintRecord>,
    viewer: InternedId,
    near_view: impl Fn(&FrozenBuilding) -> bool,
) -> Vec<(FoggedObjectId, &'a FrozenBuilding)> {
    let mut snapshots: Vec<_> = records
        .filter(|record| record.viewer == viewer)
        .filter_map(|record| record.drawing.as_ref().map(|draw| (record.id, draw)))
        .filter(|(_, draw)| draw.visible && near_view(draw))
        .collect();
    snapshots.sort_by_key(|(_, draw)| {
        i32::MAX
            .wrapping_sub(i32::from((draw.location.x / 256) as i16).wrapping_mul(0x944a))
            .wrapping_sub(i32::from((draw.location.y / 256) as i16).wrapping_mul(0x93b6))
            .wrapping_sub(6)
    });
    snapshots
}

struct FrozenDrawInputs<'a> {
    interner: &'a StringInterner,
    terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &'a RuleSet,
    atlas: &'a SpriteAtlas,
    lighting: &'a CellLightGrid,
    house_colors: &'a HouseColorMap,
    axis: DepthAxis,
    /// The loaded BUILDNGZ frame's offset in its canvas.
    building_zshape: Option<(i32, i32)>,
    /// The world column of the tactical view's left edge.
    view_left: i32,
    detail_level: i32,
    /// Where the saved pictures of buildings on high terrain draw, as the
    /// live ones do (`[graphics] high_terrain_building_lift`).
    high_terrain: HighTerrainLift,
    smooth_lighting: bool,
}

/// A civilian exterior occupies the same depth as the visible building.
/// Only campaign snapshots can use the old, shorter fog mask.
fn picture_mask_anchor(width: u16, use_live_mask: bool) -> Option<(i32, i32)> {
    if use_live_mask {
        (width <= native_z::ZSHAPE_MAX_FOUNDATION_WIDTH).then_some(native_z::ZSHAPE_ANCHOR)
    } else {
        Some(native_z::FOGGED_ZSHAPE_ANCHOR)
    }
}

/// FoggedObjectClass::DrawAll4D1890: body, shadow, bib, then saved anims.
/// Its fixed selectors carry no live tint, buildup, turret, health or pips.
fn frozen_building_pieces(
    input: &FrozenDrawInputs<'_>,
    frozen: &FrozenBuilding,
    skips: &mut crate::render::zshape_skips::ZShapeSkips,
) -> Vec<ObjectPieceInstance> {
    if !frozen.visible {
        return Vec::new();
    }
    building_picture_pieces(
        input,
        frozen.owner,
        frozen.location,
        frozen.level,
        BuildingPicture::Saved(&frozen.records),
        skips,
    )
}

enum BuildingPicture<'a> {
    Civilian(InternedId),
    LastSeen(&'a crate::app::presentation::fog_memory::Site),
    Saved(&'a [crate::sim::vision::FoggedDrawRecord]),
}

const LAST_SEEN_ALPHA: f32 = 0.72;

fn building_picture_pieces(
    input: &FrozenDrawInputs<'_>,
    owner: InternedId,
    location: crate::sim::components::DriveCoord,
    level: i32,
    picture: BuildingPicture<'_>,
    skips: &mut crate::render::zshape_skips::ZShapeSkips,
) -> Vec<ObjectPieceInstance> {
    let mut pieces = Vec::new();
    let (type_ref, frame, no_zshape, animations) = match picture {
        BuildingPicture::Civilian(id) => (id, 0, false, &[][..]),
        BuildingPicture::LastSeen(site) => {
            (site.kind, site.body, false, site.super_frame.as_slice())
        }
        BuildingPicture::Saved([body, rest @ ..]) if body.kind == FoggedDrawKind::Building => {
            let Ok(frame) = u16::try_from(body.frame) else {
                return pieces;
            };
            (body.type_ref, frame, body.no_zshape, rest)
        }
        BuildingPicture::Saved(_) => return pieces,
    };
    let name = input.interner.resolve(type_ref);
    let Some(object) = input.rules.object(name) else {
        return pieces;
    };
    //4D1D49..4D1D5F skips the entire building record list.
    if object.invisible_in_game {
        return pieces;
    }
    let art = input
        .rules
        .art()
        .resolve_metadata_entry(name, &object.image);
    let cell = ((location.x / 256) as u16, (location.y / 256) as u16);
    //DrawAll4D1890 projects (Location.X-128, Location.Y-128, Location.Z).
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(
        location.x.wrapping_sub(128),
        location.y.wrapping_sub(128),
        location.z,
    );
    let correction =
        crate::render::locomotor_visual::building_terrain_correction(level, input.high_terrain);
    let y = y - correction as f32;
    let lift = crate::util::native_x87::adjust_for_z_standard(location.z) + correction;
    let depth = super::compute_sprite_depth_params_lifted(
        input.axis.origin_y,
        input.axis.world_height,
        y,
        lift,
    );
    let house_color = input
        .house_colors
        .get(input.interner.resolve(owner))
        .copied()
        .unwrap_or(NO_REMAP);
    let extra_light = art.map_or(0, |art| i32::from(art.extra_light as i16));
    let brightness = input
        .lighting
        .cell_light_at(cell)
        .map_or(1000, |light| {
            if input.smooth_lighting {
                light.base_top_no_lights()
            } else {
                light.top_scalar
            }
        })
        .wrapping_add(extra_light);
    //4D1E96..4D1EE9 selects cell Convert for TerrainPalette, but keeps the
    // same top-plus-ExtraLight intensity as the house-Convert arm. The owner's
    // ColorScheme Convert (`0x004D1C8A..0x004D1CA4`) carries the scheme RGB,
    // which a cell Convert reset or a load can leave apart from the cells'.
    let mut palette = if art.is_some_and(|art| art.terrain_palette) {
        PaletteLight::cell(input.lighting, cell, false).with_brightness(brightness)
    } else {
        PaletteLight::color_scheme(input.lighting.color_scheme_rgb(), brightness)
    };
    if input.smooth_lighting {
        palette = palette.with_smooth(lift, crate::render::palette_light::SMOOTH_MODE_LIFT);
    }
    let building_palette = art.map_or(ShpPaletteContext::SelectedScheme, |art| {
        crate::render::sprite_atlas::building_art_palette_context(art, Some(input.rules), name)
    });
    // The live body and its shadow are stored under the ordinary object key.
    // A separate saved frame in the civilian scheme may never have existed.
    let last_seen = matches!(picture, BuildingPicture::LastSeen(_));
    let construction = matches!(picture, BuildingPicture::LastSeen(site) if site.construction);
    let mut body_key = ShpSpriteKey {
        palette_context: match picture {
            BuildingPicture::Civilian(_) | BuildingPicture::LastSeen(_) => {
                ShpPaletteContext::Legacy
            }
            BuildingPicture::Saved(_) => building_palette,
        },
        type_id: if construction {
            smol_str::format_smolstr!("{name}_MAKE")
        } else {
            name.into()
        },
        facing: 0,
        frame,
        house_color,
    };
    if last_seen && input.atlas.get(&body_key).is_none() {
        body_key.frame = 0;
    }
    if let Some(entry) = input.atlas.get(&body_key) {
        let mut instance = sprite(entry, [x, y], depth, palette);
        let foundation = object.foundation.dimensions();
        let mask = input
            .building_zshape
            .filter(|_| !no_zshape)
            .zip(picture_mask_anchor(
                foundation.0,
                !matches!(picture, BuildingPicture::Saved(_)) || input.rules.fixes_original_bugs(),
            ));
        let normal_z = if no_zshape {
            0
        } else {
            art.map_or(0, |art| art.normal_z_adjust)
        };
        instance.z_adjust = super::lifted_z_adjust(lift, normal_z.wrapping_sub(2));
        instance.z_gradient = if no_zshape {
            pack_z_gradient(ZGradient::Flat, false)
        } else {
            native_z::pack_building_z_gradient(mask.is_some(), entry.extended)
                | native_z::shp_frame_flag(entry.extended)
        };
        if let Some((frame, anchor)) = mask {
            let origin = native_z::zshape_origin(
                anchor,
                (x as i32, y as i32),
                foundation,
                art.map_or((0, 0), |art| art.z_shape_point_move),
                frame,
            );
            instance.zshape_origin = [origin.0 as f32, origin.1 as f32];
        }
        if instance.z_gradient & native_z::Z_GRADIENT_ZSHAPE_FLAG != 0 {
            let skip = native_z::zshape_lead_skip(input.view_left, instance.position[0]);
            instance.draw_state.fx_params[3] = skips.slot(input.atlas, &body_key, entry, skip);
        }
        if last_seen {
            instance.alpha = LAST_SEEN_ALPHA;
        }
        pieces.push(piece(entry, instance, RenderZPolicy::ReadWrite));
        if let Some(pad) = super::helpers::yard_pad_overlay(
            &instance,
            input.rules.fixes_original_bugs(),
            object.construction_yard,
            foundation,
            art,
            input.terrain,
            cell,
        ) {
            pieces.push(piece(entry, pad, RenderZPolicy::ReadOnly));
        }
    }
    // Only use a frozen animation when it supplies the entire building.
    if last_seen && (!pieces.is_empty() || construction) {
        return pieces;
    }
    //4D1FCB..4D200A always attempts frame + image-frame-count/2. It does
    // not ask the live Techno shadow/visual-state predicate (705E00).
    if !last_seen
        && let Some(shadow_frame) = input
            .atlas
            .object_shp_frame_count(name)
            .and_then(|count| frame.checked_add(count / 2))
    {
        let shadow_key = ShpSpriteKey {
            frame: shadow_frame,
            ..body_key
        };
        if let Some(entry) = input.atlas.get(&shadow_key) {
            let mut instance = sprite(
                entry,
                [x, y],
                depth,
                palette.without_smooth().with_brightness(1000),
            );
            instance.z_adjust = super::lifted_z_adjust(lift, -2);
            instance.z_gradient = pack_z_gradient(ZGradient::Flat, false);
            pieces.push(ObjectPieceInstance {
                target: ObjectTexture::SpriteAtlasEdit(
                    entry.page as usize,
                    crate::render::terrain_draw::TerrainPiece::Shadow,
                ),
                render_z: RenderZPolicy::ReadWrite,
                instance,
            });
        }
    }
    if !last_seen
        && let Some(art) = art
        && let Some(bib) = art.bib_shape.as_deref()
    {
        let key = ShpSpriteKey {
            palette_context: building_palette,
            type_id: bib.to_ascii_uppercase_smolstr(),
            facing: 0,
            frame,
            house_color,
        };
        if let Some(entry) = input.atlas.get(&key) {
            let mut instance = sprite(entry, [x, y], depth, palette);
            instance.z_adjust = super::lifted_z_adjust(lift, -3);
            instance.z_gradient = pack_z_gradient(ZGradient::Flat, false);
            pieces.push(piece(entry, instance, RenderZPolicy::ReadWrite));
        }
    }
    for body in 0..pieces.len() {
        let ObjectPieceInstance {
            target,
            render_z,
            ref instance,
        } = pieces[body];
        if let Some(instance) = super::helpers::soft_edge(input.atlas, target, render_z, instance) {
            pieces.push(ObjectPieceInstance {
                target,
                render_z: RenderZPolicy::ReadOnly,
                instance,
            });
        }
    }
    for record in animations {
        if record.kind != FoggedDrawKind::Animation {
            continue;
        }
        let name = input.interner.resolve(record.type_ref);
        let config = input.rules.art().anim_runtime_config(name);
        if config.is_some_and(|config| config.detail_level > input.detail_level) {
            continue;
        }
        let Ok(frame) = u16::try_from(record.frame) else {
            continue;
        };
        let (context, key_color) = if last_seen {
            crate::render::sprite_atlas::building_anim_palette_key(
                config,
                input.rules.phobos(),
                Some(input.rules),
                house_color,
                HouseColorIndex(0),
            )
        } else {
            let context = crate::render::sprite_atlas::frozen_anim_palette_context(config);
            (
                context,
                if context == ShpPaletteContext::AnimPalette {
                    HouseColorIndex(0)
                } else {
                    house_color
                },
            )
        };
        let key = ShpSpriteKey {
            palette_context: context,
            type_id: name.into(),
            facing: 0,
            frame,
            house_color: key_color,
        };
        let Some(entry) = input.atlas.get(&key) else {
            continue;
        };
        let use_normal = config.is_some_and(|config| config.use_normal_light);
        let smooth_anim = input.smooth_lighting && !use_normal;
        let brightness = if use_normal {
            1000
        } else {
            input.lighting.cell_light_at(cell).map_or(1000, |light| {
                if smooth_anim {
                    light.base_top_no_lights()
                } else {
                    light.top_scalar
                }
            })
        };
        let mut palette = if context == ShpPaletteContext::AnimPalette {
            PaletteLight::plain(53, brightness)
        } else {
            PaletteLight::color_scheme(input.lighting.color_scheme_rgb(), brightness)
        };
        if smooth_anim {
            palette = palette.with_smooth(lift, crate::render::palette_light::SMOOTH_MODE_LIFT);
        }
        // Fogged building animations draw at the building anchor without
        // applying XDrawOffset/YDrawOffset; cancel the offsets that
        // SpriteAtlas baked into the animation entry.
        let (x_draw_offset, y_draw_offset) = if config.is_some_and(|config| !config.art_body_read) {
            (0, 0)
        } else {
            input.rules.art().draw_offsets(name)
        };
        let mut instance = sprite(
            entry,
            [x - x_draw_offset as f32, y - y_draw_offset as f32],
            depth,
            palette,
        );
        instance.z_adjust = super::lifted_z_adjust(lift, record.z_adjust.wrapping_sub(2));
        if last_seen {
            instance.alpha = LAST_SEEN_ALPHA;
        }
        instance.z_gradient = pack_z_gradient(
            if config.is_some_and(|config| config.flat) {
                ZGradient::Flat
            } else {
                ZGradient::Vertical
            },
            false,
        ) | native_z::shp_frame_flag(entry.extended);
        pieces.push(piece(entry, instance, RenderZPolicy::ReadOnly));
    }
    pieces
}

/// A half-strength impression at the same point as the radar icon. Only
/// previously identified art and the radar estimate reach this draw.
fn mobile_picture(
    input: &FrozenDrawInputs<'_>,
    voxels: Option<&crate::render::unit_atlas::UnitAtlas>,
    [x, y, z]: [f32; 3],
    contact: crate::app::presentation::radar_coverage::RadarShape,
) -> Vec<ObjectPieceInstance> {
    use crate::render::unit_atlas::{UnitSpriteKey, VxlLayer, canonical_turret_facing};
    use crate::sim::animation;
    let name = input.interner.resolve(contact.kind);
    let anchor = crate::render::radar_coverage::world_point([x, y], z);
    let lift = crate::util::native_x87::adjust_for_z_standard(z.round() as i32);
    let depth = super::compute_sprite_depth_params_lifted(
        input.axis.origin_y,
        input.axis.world_height,
        anchor[1],
        lift,
    );
    let palette = PaletteLight::color_scheme(input.lighting.color_scheme_rgb(), 1000);
    let remap_row = super::units::house_color_to_remap_row(contact.color);
    let mut pieces = Vec::new();
    if contact.voxel {
        let Some(atlas) = voxels else { return pieces };
        let layers = if atlas.frame_count(name, VxlLayer::Body, 0).is_some() {
            &[VxlLayer::Body, VxlLayer::Turret, VxlLayer::Barrel][..]
        } else {
            &[VxlLayer::Composite][..]
        };
        for &layer in layers {
            let key = UnitSpriteKey {
                type_id: name.into(),
                facing: canonical_turret_facing(contact.heading),
                layer,
                turret_index: 0,
                frame: 0,
                slope_type: 0,
                barrel_pitch: 0,
            };
            let Some(entry) = atlas.get(&key) else {
                continue;
            };
            let instance = SpriteInstance {
                position: [anchor[0] + entry.offset_x, anchor[1] + entry.offset_y],
                size: entry.pixel_size,
                uv_origin: entry.uv_origin,
                uv_size: entry.uv_size,
                depth,
                palette_light: palette,
                draw_state: crate::render::draw_state::DrawState {
                    remap_row,
                    ..Default::default()
                },
                tint: [1.; 3],
                alpha: 0.5,
                z_adjust: super::lifted_z_adjust(lift, -2),
                z_gradient: pack_z_gradient(ZGradient::Vertical, false),
                ..Default::default()
            };
            pieces.push(ObjectPieceInstance {
                target: ObjectTexture::UnitAtlasPage(entry.page),
                render_z: RenderZPolicy::ReadOnly,
                instance,
            });
        }
    } else {
        let facing = (contact.heading >> 8) as u8;
        let frame = input
            .rules
            .animation_sequence_in_category(contact.category.into(), name)
            .and_then(|set| {
                let n = if contact.category.is_infantry() {
                    animation::resolve_shp_frame(set.infantry_action(0)?, facing, 0)
                } else {
                    animation::resolve_shp_frame(
                        set.get(&animation::SequenceKind::Stand)?,
                        facing,
                        0,
                    )
                };
                u16::try_from(n).ok()
            })
            .unwrap_or(0);
        let key = ShpSpriteKey {
            palette_context: ShpPaletteContext::Legacy,
            type_id: name.into(),
            facing: 0,
            frame,
            house_color: contact.color,
        };
        if let Some(entry) = input.atlas.get(&key) {
            let mut instance = sprite(entry, anchor, depth, palette);
            instance.draw_state.remap_row = remap_row;
            instance.alpha = 0.5;
            instance.z_adjust = super::lifted_z_adjust(lift, -2);
            instance.z_gradient = pack_z_gradient(ZGradient::Vertical, false)
                | native_z::shp_frame_flag(entry.extended);
            pieces.push(piece(entry, instance, RenderZPolicy::ReadOnly));
        }
    }
    pieces
}

fn sprite(
    entry: &ShpSpriteEntry,
    anchor: [f32; 2],
    depth: f32,
    palette_light: PaletteLight,
) -> SpriteInstance {
    SpriteInstance {
        position: [anchor[0] + entry.offset_x, anchor[1] + entry.offset_y],
        size: entry.pixel_size,
        uv_origin: entry.uv_origin,
        uv_size: entry.uv_size,
        source_palette: entry.source_palette,
        depth,
        palette_light,
        tint: [1.0; 3],
        alpha: 1.0,
        ..Default::default()
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::components::DriveCoord;
    use crate::sim::vision::FoggedDrawRecord;

    #[test]
    fn the_live_mask_excludes_wide_foundations() {
        assert_eq!(picture_mask_anchor(7, true), Some(native_z::ZSHAPE_ANCHOR));
        assert_eq!(picture_mask_anchor(8, true), None);
        assert_eq!(
            picture_mask_anchor(8, false),
            Some(native_z::FOGGED_ZSHAPE_ANCHOR)
        );
    }

    #[test]
    fn radar_silhouettes_draw_at_the_reported_position_without_a_live_unit() {
        use crate::app::presentation::radar_coverage::RadarShape;
        use crate::map::entities::EntityCategory;
        use crate::render::unit_atlas::{UnitAtlas, UnitSpriteKey, VxlLayer};
        let mut types = StringInterner::new();
        let kind = types.intern("JET");
        let key = UnitSpriteKey {
            type_id: "JET".into(),
            layer: VxlLayer::Composite,
            facing: 64,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
            turret_index: 0,
        };
        let voxels = UnitAtlas::from_test_pixel_sprites(vec![(key, vec![17; 16], 4, 4)]);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[AircraftTypes]\n0=JET\n[JET]\nStrength=200\n",
        ))
        .unwrap();
        let atlas = SpriteAtlas::from_test_entries(Default::default());
        let input = FrozenDrawInputs {
            interner: &types,
            rules: &rules,
            terrain: None,
            atlas: &atlas,
            lighting: &CellLightGrid::new(),
            house_colors: &HouseColorMap::default(),
            axis: DepthAxis {
                origin_y: 0.,
                world_height: 1000.,
            },
            building_zshape: None,
            view_left: 0,
            detail_level: 2,
            high_terrain: HighTerrainLift::Native,
            smooth_lighting: false,
        };
        let shape = RadarShape {
            kind,
            category: EntityCategory::Aircraft,
            voxel: true,
            color: HouseColorIndex(1),
            heading: 64 << 8,
        };
        let at = [20.25, 23.75, 520.];
        let pieces = mobile_picture(&input, Some(&voxels), at, shape);
        assert_eq!(pieces.len(), 1);
        let p = &pieces[0];
        assert_eq!(p.render_z, RenderZPolicy::ReadOnly);
        assert_eq!(p.instance.alpha, 0.5);
        let anchor = crate::render::radar_coverage::world_point([at[0], at[1]], at[2]);
        assert_eq!(p.instance.position, anchor.map(|v| v - 2.));
        assert!(mobile_picture(&input, None, at, shape).is_empty());
    }

    #[test]
    fn saved_draw_records_keep_body_shadow_bib_and_anim_without_a_live_building() {
        check_saved_building("");
        check_saved_building("Palette=brick");
    }

    fn check_saved_building(palette: &str) {
        let mut interner = StringInterner::new();
        let owner = interner.intern("A");
        let building = interner.intern("TEST");
        let silo = interner.intern("SILO");
        let anim = interner.intern("FLAME");
        let art = IniFile::from_str(&format!(
            "[TEST]\n{palette}\nFoundation=1x1\nBibShape=PAD\nNormalZAdjust=9\n[FLAME]\nStart=4\nXDrawOffset=-7\nYDrawOffset=42\nShadow=yes\nTranslucency=50\nAltPalette=yes\n",
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[BuildingTypes]\n0=TEST\n1=SILO\n[SILO]\nStrength=100\n[TEST]\nStrength=100\nNoShadow=yes\n[Animations]\n0=FLAME\n"),
            &art,
        )
        .unwrap();
        // Processing the rules establishes read order; production then binds
        // the immutable ART registry before presentation builds its sprites.
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        assert_eq!(
            rules.art().get("TEST").unwrap().bib_shape.as_deref(),
            Some("PAD")
        );
        let frozen = FrozenBuilding {
            owner,
            location: DriveCoord::cell(7, 8, 104),
            level: 1,
            visible: true,
            records: vec![
                FoggedDrawRecord {
                    kind: FoggedDrawKind::Building,
                    type_ref: building,
                    frame: 2,
                    no_zshape: false,
                    z_adjust: 0,
                },
                FoggedDrawRecord {
                    kind: FoggedDrawKind::Animation,
                    type_ref: anim,
                    frame: 7,
                    no_zshape: false,
                    z_adjust: 13,
                },
            ],
        };
        let scheme = if palette.is_empty() {
            ShpPaletteContext::SelectedScheme
        } else {
            ShpPaletteContext::BuildingScheme(rules.type_handle("TEST").unwrap())
        };
        let mut entries = std::collections::HashMap::new();
        for (type_id, frame, palette_context, page) in [
            ("TEST", 2, scheme, 0),
            ("TEST", 6, scheme, 1),
            ("PAD", 2, scheme, 2),
            ("FLAME", 7, ShpPaletteContext::AnimScheme, 3),
            // The snapshot never switches to a buildup image or re-adds Start.
            ("TEST_MAKE", 2, ShpPaletteContext::Legacy, 4),
            ("FLAME", 11, ShpPaletteContext::AnimScheme, 5),
            // The player first saw this house occupied. Its empty frame was
            // never frozen, only the map's original sprite and its shadow exist.
            ("TEST", 0, ShpPaletteContext::Legacy, 6),
            ("TEST", 4, ShpPaletteContext::Legacy, 7),
            ("PAD", 0, scheme, 8),
        ] {
            entries.insert(
                ShpSpriteKey {
                    palette_context,
                    type_id: type_id.into(),
                    facing: 0,
                    frame,
                    house_color: HouseColorIndex(1),
                },
                ShpSpriteEntry {
                    custom_palette: false,
                    uv_origin: [0.0; 2],
                    uv_size: [1.0; 2],
                    pixel_size: [8.0; 2],
                    // SpriteAtlas bakes art XDrawOffset/YDrawOffset into
                    // animation entries; frozen building animations cancel them.
                    offset_x: if type_id == "FLAME" { 3.0 - 7.0 } else { 3.0 },
                    offset_y: if type_id == "FLAME" {
                        -4.0 + 42.0
                    } else {
                        -4.0
                    },
                    canvas_rect: [0.0, 0.0, 8.0, 8.0],
                    extended: true,
                    page,
                    source_palette: 1,
                },
            );
        }
        let mut atlas = SpriteAtlas::from_test_entries(entries);
        atlas.set_object_shp_frame_count_for_test("TEST", 8);
        // A trigger retint (`0x0053AD00`), then an in-game detail change
        // (`0x00545000`) that rebuilds only the cell Converts as neutral: the
        // house schemes keep the retint.
        let mut lighting = CellLightGrid::new();
        lighting.retint_normal_rgb([1200, 800, 600]);
        lighting.reset_cell_converts(None);
        let colors = [("A".into(), HouseColorIndex(1))].into_iter().collect();
        let input = FrozenDrawInputs {
            interner: &interner,
            terrain: None,
            rules: &rules,
            atlas: &atlas,
            lighting: &lighting,
            house_colors: &colors,
            axis: DepthAxis {
                origin_y: 0.0,
                world_height: 1000.0,
            },
            building_zshape: Some((0, 0)),
            view_left: 0,
            detail_level: 2,
            high_terrain: HighTerrainLift::Native,
            smooth_lighting: false,
        };
        // A missile silo has no body sprite. Only its observed slot frame
        // survives, even when neither the building nor the anim still exists.
        let site = crate::app::presentation::fog_memory::Site {
            owner,
            kind: silo,
            cell: (7, 8),
            location: frozen.location,
            body: 0,
            construction: false,
            super_frame: Some(frozen.records[1]),
            observed: 1,
        };
        let silo_pieces = building_picture_pieces(
            &input,
            owner,
            site.location,
            frozen.level,
            BuildingPicture::LastSeen(&site),
            &mut Default::default(),
        );
        assert_eq!(silo_pieces.len(), 1);
        assert_eq!(silo_pieces[0].target, ObjectTexture::ShpPage(3));
        assert_eq!(silo_pieces[0].instance.alpha, LAST_SEEN_ALPHA);
        let record = FoggedObjectFootprintRecord {
            id: 1,
            viewer: owner,
            source_entity_id: 9999,
            occupied_cells: vec![(7, 8)],
            drawing: Some(frozen),
        };
        // The production selector has only immutable records: current sight
        // and the former live building cannot veto this remembered picture.
        let selected = fogged_draw_order(std::iter::once(&record), owner, |_| true);
        assert_eq!(selected.len(), 1);
        assert!(fogged_draw_order(std::iter::once(&record), building, |_| true).is_empty());
        let exterior = building_picture_pieces(
            &input,
            owner,
            selected[0].1.location,
            selected[0].1.level,
            BuildingPicture::Civilian(building),
            &mut Default::default(),
        );
        assert_eq!(
            exterior
                .iter()
                .map(|piece| piece.target)
                .collect::<Vec<_>>(),
            [
                ObjectTexture::ShpPage(6),
                ObjectTexture::SpriteAtlasEdit(
                    7,
                    crate::render::terrain_draw::TerrainPiece::Shadow
                ),
                ObjectTexture::ShpPage(8),
            ]
        );
        let pieces = frozen_building_pieces(&input, selected[0].1, &mut Default::default());
        assert_eq!(
            pieces.iter().map(|piece| piece.target).collect::<Vec<_>>(),
            vec![
                ObjectTexture::ShpPage(0),
                ObjectTexture::SpriteAtlasEdit(
                    1,
                    crate::render::terrain_draw::TerrainPiece::Shadow
                ),
                ObjectTexture::ShpPage(2),
                ObjectTexture::ShpPage(3),
            ]
        );
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(7 * 256, 8 * 256, 104);
        assert!(
            pieces
                .iter()
                .all(|piece| piece.instance.position == [x + 3.0, y - 4.0])
        );
        // The remembered body places BUILDNGZ from (0x90, 0xAC), not the
        // live (0xC6, 0x1BE) (0x004D1DBD, 0x004D1DCE).
        assert_eq!(pieces[0].instance.zshape_origin, [x - 144.0, y - 172.0]);
        assert_eq!(
            exterior[0].instance.zshape_origin,
            [x - 198.0, y - 446.0],
            "a tall civilian building must keep its full mask when sight ends"
        );
        assert!(pieces.iter().all(|piece| piece.instance.alpha == 1.0
            && piece.instance.draw_state.native_selector_bits() == 0
            && piece.instance.palette_light.colour_word() == 0));
        let scheme = PaletteLight::color_scheme([1200, 800, 600], 1000);
        assert_eq!(pieces[0].instance.palette_light, scheme, "body");
        assert_eq!(pieces[3].instance.palette_light, scheme, "anim");
        assert_eq!(pieces[3].render_z, RenderZPolicy::ReadOnly);
        assert_eq!(
            pieces[3].instance.z_adjust,
            11.0 - crate::util::native_x87::adjust_for_z_standard(104) as f32
        );

        let mut fixed_rules = rules.clone();
        fixed_rules.general.fix_original_bugs = true;
        let corrected = frozen_building_pieces(
            &FrozenDrawInputs {
                rules: &fixed_rules,
                ..input
            },
            selected[0].1,
            &mut Default::default(),
        );
        assert_eq!(corrected[0].instance.zshape_origin, [x - 198.0, y - 446.0]);
        assert_eq!(corrected.len(), pieces.len());
        for (fixed, original) in corrected.iter().zip(&pieces) {
            assert_eq!(fixed.target, original.target);
            assert_eq!(fixed.instance.position, original.instance.position);
            assert_eq!(fixed.instance.depth, original.instance.depth);
            if fixed.target != ObjectTexture::ShpPage(0) {
                assert_eq!(
                    fixed.instance.zshape_origin,
                    original.instance.zshape_origin
                );
            }
        }

        let mut raised = selected[0].1.clone();
        raised.level = 36;
        raised.location.z = 3744;
        let raised = frozen_building_pieces(&input, &raised, &mut Default::default());
        assert_eq!(raised.len(), pieces.len());
        // FoggedObject 0x004D1E5B lifts by AdjustForZ alone.
        let lift = (crate::util::native_x87::adjust_for_z_standard(3744)
            - crate::util::native_x87::adjust_for_z_standard(104)) as f32;
        for (low, high) in pieces.iter().zip(&raised) {
            assert_eq!(high.instance.position[1], low.instance.position[1] - lift);
            assert_eq!(high.instance.z_adjust, low.instance.z_adjust - lift);
            assert_eq!(high.instance.depth, low.instance.depth);
        }
    }

    #[test]
    fn frozen_building_anim_without_art_body_read_keeps_unbaked_offsets() {
        let mut interner = StringInterner::new();
        let owner = interner.intern("A");
        let building = interner.intern("TEST");
        let orphan = interner.intern("ORPHAN");
        let art =
            IniFile::from_str("[TEST]\nFoundation=1x1\n[ORPHAN]\nXDrawOffset=-7\nYDrawOffset=42\n");
        // ORPHAN is allocated after the [Animations] sweep (via DestroyAnim),
        // so its art body is unread (`art_body_read == false`) and SpriteAtlas
        // does not bake its art draw offsets; fogged.rs must not subtract them.
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[BuildingTypes]\n0=TEST\n[TEST]\nStrength=100\nDestroyAnim=ORPHAN\n",
            ),
            &art,
        )
        .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        let config = rules.art().anim_runtime_config("ORPHAN").unwrap();
        assert!(!config.art_body_read);
        assert_eq!(rules.art().draw_offsets("ORPHAN"), (-7, 42));
        let frozen = FrozenBuilding {
            owner,
            location: DriveCoord::cell(7, 8, 0),
            level: 0,
            visible: true,
            records: vec![
                FoggedDrawRecord {
                    kind: FoggedDrawKind::Building,
                    type_ref: building,
                    frame: 0,
                    no_zshape: false,
                    z_adjust: 0,
                },
                FoggedDrawRecord {
                    kind: FoggedDrawKind::Animation,
                    type_ref: orphan,
                    frame: 0,
                    no_zshape: false,
                    z_adjust: 0,
                },
            ],
        };
        let entry = ShpSpriteEntry {
            custom_palette: false,
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [8.0; 2],
            offset_x: 3.0,
            offset_y: -4.0,
            canvas_rect: [0.0, 0.0, 8.0, 8.0],
            extended: true,
            page: 0,
            source_palette: 1,
        };
        let atlas = SpriteAtlas::from_test_entries(
            [
                (
                    ShpSpriteKey {
                        palette_context: ShpPaletteContext::SelectedScheme,
                        type_id: "TEST".into(),
                        facing: 0,
                        frame: 0,
                        house_color: HouseColorIndex(1),
                    },
                    entry,
                ),
                (
                    ShpSpriteKey {
                        palette_context: ShpPaletteContext::AnimScheme,
                        type_id: "ORPHAN".into(),
                        facing: 0,
                        frame: 0,
                        house_color: HouseColorIndex(1),
                    },
                    entry,
                ),
            ]
            .into(),
        );
        let lighting = CellLightGrid::new();
        let colors = [("A".into(), HouseColorIndex(1))].into_iter().collect();
        let input = FrozenDrawInputs {
            interner: &interner,
            terrain: None,
            rules: &rules,
            atlas: &atlas,
            lighting: &lighting,
            house_colors: &colors,
            axis: DepthAxis {
                origin_y: 0.0,
                world_height: 1000.0,
            },
            building_zshape: None,
            view_left: 0,
            detail_level: 2,
            high_terrain: HighTerrainLift::Native,
            smooth_lighting: false,
        };
        let pieces = frozen_building_pieces(&input, &frozen, &mut Default::default());
        assert_eq!(pieces.len(), 2);
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(7 * 256, 8 * 256, 0);
        assert_eq!(pieces[1].instance.position, [x + 3.0, y - 4.0]);
    }
}

fn piece(
    entry: &ShpSpriteEntry,
    instance: SpriteInstance,
    render_z: RenderZPolicy,
) -> ObjectPieceInstance {
    ObjectPieceInstance {
        target: ObjectTexture::ShpPage(entry.page as usize),
        render_z,
        instance,
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod window_tests {
    use super::*;
    use crate::sim::components::DriveCoord;

    /// A saved picture is passed by only on a known cell far off the view:
    /// one in the view stays, and so does a location off the cell grid.
    #[test]
    fn a_frozen_building_far_off_the_view_is_passed_by() {
        let frozen = |rx, ry| FrozenBuilding {
            owner: Default::default(),
            location: DriveCoord::cell(rx, ry, 0),
            level: 0,
            visible: true,
            records: Vec::new(),
        };
        let window = frozen_building_window(None, [0.0, 0.0], [600.0, 400.0]);
        // Anchor (-30, 315): in the view.
        assert!(frozen_building_in_window(&frozen(10, 10), window));
        // Anchor x = -2,430: far left of the view and its slack.
        assert!(!frozen_building_in_window(&frozen(10, 90), window));
        let mut off_grid = frozen(10, 90);
        off_grid.location.x = -300;
        assert!(frozen_building_in_window(&off_grid, window));
    }
}
