//! VERA-only, experimental model art (`Model=`, `docs/en/picture-model-art.md`):
//! the piece a voxel unit or aircraft whose type declares a model draws in
//! place of its VXL body, turret and barrel.
//!
//! The model is drawn by the GPU into this frame's model page
//! ([`crate::render::model_draw`]) at the matrices the voxel parts would
//! take, composited into one image as `UnitClass` composites hull, turret
//! and barrel (`0x0073B140`), and placed in the rectangle a voxel draw of the
//! pose takes. The piece reads that page through the SHP blitters' RGBA
//! source mode with the unit's Z-read policy (`0x2E00`), so its Z comes from
//! the drawn rectangle, seeded at its bottom row (`ZGradient::Vertical`).
//! Over a bridge the rectangle is split as `0x0073B2FE` splits the unit
//! composite: two blits, the upper rows flat and 5 lower, the bottom 16 rows
//! vertical, each seeded on its own ([`crate::render::native_z::voxel_depth_region`]).
//!
//! The parts are posed by the model's clips at the HVA frames the voxel
//! parts would take ([`model_frames`]). The shadow is a mask the GPU draws
//! on the same page ([`crate::render::model_draw::ModelFrame::request_shadow`]),
//! drawn before the body through the SHP shadow edit
//! (`ObjectTexture::SpriteAtlasEdit(page, TerrainPiece::Shadow)`), so its
//! darkening counts follow the native rule and the body covers it as the
//! native body mask does. A `NoSpawnAlt=` unit with its spawns away draws
//! `NAMEWO.glb` ([`declared_model_of`]).
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use std::sync::Arc;

use super::helpers::compute_sprite_depth;
use super::units::{CompositeDrawBounds, UnitScene, animation_frames_with, body_sort_depth};
use crate::app::presentation::render::draw_plan_lowering::{ObjectPieceInstance, ObjectTexture};
use crate::app::renderer_state::RendererState;
use crate::assets::model_file::{AnimationPath, Model, ModelPart};
use crate::map::voxel_pose::VxlSlopeBlend;
use crate::render::batch::SpriteInstance;
use crate::render::draw_state::DrawState;
use crate::render::model_draw::{ModelLight, ModelNodes, ModelPose, ModelShadow};
use crate::render::native_z::{
    VoxelDepthRegion, ZGradient, pack_voxel_z_gradient, pack_z_gradient, voxel_depth_region,
};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::terrain_draw::TerrainPiece;
use crate::render::unit_atlas::PoseTilt;
use crate::render::vxl_raster::{BodyTilt, GroundPose, VxlRenderParams};
use crate::rules::house_colors::HouseColorIndex;
use crate::rules::voxel_asset_catalog::DeclaredModel;
use crate::rules::voxel_frame_catalog::NO_SPAWN_ALT_SUFFIX;

/// The declared model `type_id`, the drawn type of a unit's voxel draw
/// (`instances::units::drawn_model_id`), draws, if any. A `NoSpawnAlt=`
/// unit with its spawns away draws `<Image>WO`, as `%sWO` names its VXL: when
/// the type declares `Model=`, that is the model's `NAMEWO.glb`, else the
/// main model ([`DeclaredModel::no_spawn_alt`]). `object` is the drawn unit's
/// own record, whose `NoSpawnAlt=` picks the pair: after the pair is named
/// from `Image=` its stripped base is the donor, which need not be a
/// `NoSpawnAlt` type itself, so the model is the drawn type's own admission,
/// not the donor's.
pub(super) fn declared_model_of<'r>(
    rules: &'r crate::rules::ruleset::RuleSet,
    type_id: &str,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> Option<&'r Arc<DeclaredModel>> {
    if let Some(loaded) = rules.loaded_voxel_model(type_id) {
        return loaded.declared_model();
    }
    let suffix = type_id
        .len()
        .checked_sub(NO_SPAWN_ALT_SUFFIX.len())
        .and_then(|split| type_id.get(split..))?;
    if !suffix.eq_ignore_ascii_case(NO_SPAWN_ALT_SUFFIX) {
        return None;
    }
    let object = object.filter(|object| object.no_spawn_alt())?;
    let expected =
        crate::rules::voxel_frame_catalog::object_no_spawn_alt_variant_id(object, Some(rules));
    if !type_id.eq_ignore_ascii_case(&expected) {
        return None;
    }
    let declared = rules.loaded_voxel_model(&object.id)?.declared_model()?;
    Some(declared.no_spawn_alt.as_ref().unwrap_or(declared))
}

/// An articulated radar opts into angle-indexed poses with an animated
/// ELEVATION child on the selected turret. Other clips keep their normal clock.
fn radar_turret_frame(model: &Model, gun: u32, angle: u8) -> Option<u32> {
    let part = ModelPart::Turret(gun);
    let turret = model.part(part)?;
    let clip = model.animations.get(model.part_clip(part)?)?;
    let keyed = clip.channels.iter().any(|channel| {
        channel.path == AnimationPath::Rotation
            && model.parents.get(channel.node) == Some(&Some(turret))
            && model.nodes.get(channel.node).is_some_and(|node| {
                node.name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case("ELEVATION"))
            })
    });
    keyed.then(|| super::super::radar_coverage::elevation_frame(angle, clip.frame_count()))
}

/// The body's and turret's HVA frame numbers for a declared model, as the
/// voxel parts take them ([`animation_frames_with`], `Foot+0x538` modulo the
/// body's count, else `Techno+0x148` modulo the turret's): each count is the
/// frame count of the part's clip ([`Model::part_clip`]), 1 without one.
fn model_frames(
    entity: &crate::app::presentation::frame::ObjectRecord,
    model: &Model,
    gun: Option<u32>,
    radar_elevation: Option<u8>,
) -> [u32; 2] {
    let frames = |part| super::model_art::part_frame_count(model, part);
    let (body, turret) =
        animation_frames_with(entity, frames(ModelPart::Body).unwrap_or(1), || {
            frames(ModelPart::Turret(gun.unwrap_or(0)))
        });
    let turret = radar_elevation
        .and_then(|angle| radar_turret_frame(model, gun?, angle))
        .unwrap_or(turret);
    [body, turret]
}

/// The blits of a model body whose drawn rectangle is `[top, height]` in
/// world rows: one, or over a bridge (`split`) the two `0x0073B2FE` takes
/// when the rectangle is taller than 16 rows, each a region of
/// [`voxel_depth_region`] with its own rows, gradient and Z adjustment.
fn body_blits(top: i32, height: i32, z_adjust: i32, split: bool) -> [Option<VoxelDepthRegion>; 2] {
    let packed = pack_voxel_z_gradient(ZGradient::Vertical, split);
    let bottom = top.saturating_add(height);
    let region = |row| voxel_depth_region([top, height], packed, z_adjust, row, [top, bottom]);
    let first = region(top);
    let last = region(bottom.saturating_sub(1)).filter(|last| Some(*last) != first);
    [first, last]
}

/// Where the shadow of a declared model draws
/// (`instances::units::model_shadow_draw`).
pub(super) struct ModelShadowDraw {
    /// The shadow's anchor on screen, in world pixels.
    pub anchor: [f32; 2],
    /// The shadow key's facing (a step times 8) and slope.
    pub facing: u8,
    pub slope: u8,
    pub considered_aircraft: bool,
    pub depth: ShadowDepth,
    pub z_adjust: f32,
}

/// The sort depth a model shadow takes, as each voxel shadow path takes it.
pub(super) enum ShadowDepth {
    /// The body's (a ground Unit, `emit_unit_shadow_sprite`).
    Body,
    /// Its own bottom row's at the unit's height (a lifted Unit,
    /// `emit_lifted_unit_shadow`).
    Own { lift_correction: f32 },
    /// Its own bottom row's on the ground (an aircraft,
    /// `emit_aircraft_shadow_sprite`).
    Ground,
}

/// Start the frame's model drawing: hold the model page in the sprite atlas,
/// drawn at `camera_zoom`, the world camera's zoom (wheel zoom times the
/// Options scale), so a model is as sharp as the camera draws it
/// ([`crate::render::model_draw::ModelFrame::begin_frame`]). Nothing happens
/// while no type declares a model, so retail data allocates and walks
/// nothing here.
pub(crate) fn begin_model_frame(
    renderer: &mut RendererState,
    sprite_atlas: &mut Option<crate::render::sprite_atlas::SpriteAtlas>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    camera_zoom: f32,
) {
    if !rules.is_some_and(|rules| rules.declares_models()) {
        return;
    }
    let Some(atlas) = sprite_atlas.as_mut() else {
        return;
    };
    renderer.unit_frame.begin_models(
        renderer.gpu.device(),
        &renderer.batch_renderer,
        atlas,
        camera_zoom,
    );
}

/// The pose the unit's draw resolved for its voxel parts.
pub(super) struct ModelUnitPose {
    /// The locomotor arm of a posed body (crash, flight pitch and roll,
    /// rocket pitch, ground rocking), if it is posed.
    pub tilt: Option<PoseTilt>,
    /// The Drive/Ship/Hover per-part pose, if the locomotor draws one.
    pub ground: Option<GroundPose>,
    pub slope_type: u8,
    pub slope_blend: Option<VxlSlopeBlend>,
    pub body_facing: u8,
    pub turret_facing: u8,
    /// Full-resolution bearing and tilt in degrees for a directional array.
    pub radar: Option<(u16, u8)>,
    /// The barrel's pitch step, `d32 - 8` of its elevation (`0x0073BB85`).
    pub barrel_pitch: i8,
    /// `TurretOffset=` in leptons, three-axis when Phobos provides it.
    pub turret_offset: [i32; 3],
    /// The gun whose turret and barrel nodes draw; None for none.
    pub gun: Option<u32>,
}

/// Where and how the unit's body draws.
pub(super) struct ModelUnitDraw<'a> {
    pub entity: &'a crate::app::presentation::frame::ObjectRecord,
    pub type_id: &'a str,
    /// The body's draw point on screen, in world pixels.
    pub center: [f32; 2],
    pub depth: super::foot_depth::UnitDepth,
    pub lift_correction: f32,
    pub dock_depth_y_offset: f32,
    pub z: u8,
    pub tint: [f32; 3],
    pub light: crate::render::palette_light::PaletteLight,
    pub draw_state: DrawState,
    pub house: HouseColorIndex,
}

/// The body, turret and barrel matrices of `pose`, in the voxel camera's
/// space: a posed body's locomotor arm draws every part with the body's
/// matrix, as the posed composite does (`unit_atlas` PoseTilt arms); other
/// bodies take Unit `0x0073BA4C..0x0073BC11`'s per-part matrices, level when
/// the locomotor gives no ground pose.
fn pose_matrices_for_offset(
    declared: &DeclaredModel,
    pose: &ModelUnitPose,
    turret_offset: [i32; 3],
) -> [glam::Mat4; 3] {
    let half_sizes = declared.half_sizes;
    let ground = |ground: GroundPose| {
        let mounted = GroundPose {
            turret_offset,
            ..ground
        };
        if let Some((bearing, _)) = pose.radar {
            return crate::render::vxl_raster::ground_array_pose_matrices(
                pose.slope_type,
                mounted,
                half_sizes,
                super::super::radar_coverage::steering::bearing_axis(bearing),
                pose.barrel_pitch,
            );
        }
        crate::render::vxl_raster::ground_unit_pose_matrices(
            pose.slope_type,
            mounted,
            half_sizes,
            pose.turret_facing,
            pose.barrel_pitch,
        )
    };
    let body_tilt = match pose.tilt {
        Some(PoseTilt::Ground(ground_pose)) => return ground(ground_pose),
        Some(PoseTilt::Fly {
            angles,
            aircraft_pitch,
        }) => BodyTilt::Fly {
            angles,
            aircraft_pitch,
        },
        Some(PoseTilt::FlyNormal {
            pitch,
            roll,
            aircraft_pitch,
        }) => BodyTilt::FlyNormal {
            pitch,
            roll,
            aircraft_pitch,
        },
        Some(PoseTilt::Flight { facing, angles }) => {
            crate::render::vxl_raster::flight_body_tilt(facing, angles)
        }
        Some(PoseTilt::Jumpjet(angles)) => BodyTilt::Jumpjet { angles, half_sizes },
        Some(PoseTilt::JumpjetPhobos { angles, extra }) => {
            BodyTilt::JumpjetPhobos { angles, extra }
        }
        Some(PoseTilt::Rocket(pitch)) => BodyTilt::Rocket(pitch),
        None => {
            return ground(pose.ground.unwrap_or(GroundPose {
                angles: [0.0; 2],
                tunnel_tilt: None,
                body_facing: pose.body_facing,
                slope_blend: pose.slope_blend,
                turret_offset,
            }));
        }
    };
    let matrix = crate::render::vxl_raster::body_draw_matrix(&VxlRenderParams {
        facing: pose.body_facing,
        slope_type: pose.slope_type,
        slope_blend: pose.slope_blend,
        body_tilt: Some(body_tilt),
        ..VxlRenderParams::default()
    });
    [matrix; 3]
}

/// Build the ordered extra mesh copies of a Phobos multi-turret /
/// multi-barrel unit: every turret group gets its own recoil travel and
/// turret offset, and every barrel copy gets its lateral `BarrelOffset` and
/// its own recoil slot (`Ext/Unit/Body.cpp:423`, `Hooks.MatrixOp.cpp:65`).
fn phobos_unit_copies(
    declared: &DeclaredModel,
    pose: &ModelUnitPose,
    object: &crate::rules::object_type::ObjectType,
    entity: &crate::app::presentation::frame::ObjectRecord,
) -> Vec<crate::render::model_draw::ModelUnitCopy> {
    phobos_unit_copies_from(declared, pose, object, entity, |offset| {
        pose_matrices_for_offset(declared, pose, offset)
    })
}

/// [`phobos_unit_copies`] with the caller's base ground matrices: the body
/// draw uses the unit pose, the shadow draw uses the flattened shadow facing
/// and slope so each copy's local matrix is relative to the shadow matrix.
fn phobos_unit_copies_from(
    declared: &DeclaredModel,
    pose: &ModelUnitPose,
    object: &crate::rules::object_type::ObjectType,
    entity: &crate::app::presentation::frame::ObjectRecord,
    mut base_matrices: impl FnMut([i32; 3]) -> [glam::Mat4; 3],
) -> Vec<crate::render::model_draw::ModelUnitCopy> {
    use crate::render::model_draw::ModelUnitCopy;
    let Some(gun) = pose.gun else {
        return Vec::new();
    };
    let extra = entity.recoil_extra.as_deref();
    let extra_turret_count = object.extra_turret_count().max(0) as usize;
    let extra_barrel_count = object.extra_barrel_count().max(0) as usize;
    let extra_barrel_offsets: Vec<i32> = (0..extra_barrel_count)
        .map(|index| object.extra_barrel_offset(index))
        .collect();
    let barrel_offsets_per_turret = extra_barrel_count + 1;
    let turret_dir = ((pose.turret_facing >> 6) & 3) as u8;
    let barrel_over_turret = object
        .barrel_over_turret()
        .unwrap_or(turret_dir != 0 && turret_dir != 3);
    let face_right = turret_dir == 0 || turret_dir == 1;
    let anchor = |offset: [i32; 3]| {
        let (x, y) = crate::render::vxl_raster::turret_pivot_screen_offset_for_slope_state(
            offset,
            pose.body_facing,
            pose.slope_type,
            pose.slope_blend,
            1.0,
        );
        [x, y]
    };
    let primary_turret_travel = entity.pose.recoil.0[0];
    let primary_barrel_travel = entity.pose.recoil.0[1];
    let extra_travel = |list: Option<&[f32]>, index: usize| {
        list.and_then(|values| values.get(index).copied())
            .unwrap_or(0.0)
    };
    let mut turrets: Vec<(Option<usize>, [i32; 3], [f32; 2])> = Vec::new();
    turrets.push((None, pose.turret_offset, anchor(pose.turret_offset)));
    for index in 0..extra_turret_count {
        let offset = object
            .extra_turret_offset(index)
            .map(|flh| [flh.forward, flh.lateral, flh.height])
            .unwrap_or([0; 3]);
        turrets.push((Some(index), offset, anchor(offset)));
    }
    turrets.sort_by(|a, b| {
        a.1[2]
            .cmp(&b.1[2])
            .then(a.2[1].total_cmp(&b.2[1]))
            .then(a.2[0].total_cmp(&b.2[0]))
    });
    let mut copies = Vec::new();
    for (slot, offset, _) in turrets {
        let base = base_matrices(offset);
        let turret_travel = match slot {
            Some(index) => extra_travel(extra.map(|e| e.turrets.as_slice()), index),
            None => primary_turret_travel,
        };
        let mut barrels: Vec<(i32, usize, f32, i32)> = Vec::new();
        let primary_lateral = object.barrel_offset();
        barrels.push((
            primary_lateral,
            0,
            match slot {
                Some(index) => extra_travel(
                    extra.map(|e| e.barrels.as_slice()),
                    (index + 1) * barrel_offsets_per_turret - 1,
                ),
                None => primary_barrel_travel,
            },
            primary_lateral,
        ));
        for index in 0..extra_barrel_count {
            let lateral = extra_barrel_offsets[index];
            let travel = match slot {
                Some(turret) => extra_travel(
                    extra.map(|e| e.barrels.as_slice()),
                    (turret + 1) * barrel_offsets_per_turret + index,
                ),
                None => extra_travel(extra.map(|e| e.barrels.as_slice()), index),
            };
            barrels.push((lateral, index + 1, travel, lateral));
        }
        barrels.sort_by(|a, b| {
            let order = if face_right {
                b.0.cmp(&a.0)
            } else {
                a.0.cmp(&b.0)
            };
            order.then(a.1.cmp(&b.1))
        });
        let mut group = Vec::new();
        let make_turret = || {
            let mut matrices = base;
            crate::render::vxl_raster::apply_phobos_unit_part_recoil(
                &mut matrices,
                turret_travel,
                0.0,
                0,
            );
            ModelUnitCopy {
                part: ModelPart::Turret(gun),
                matrix: matrices[1],
                frame_slot: 1,
            }
        };
        let make_barrel = |travel: f32, lateral: i32| {
            let mut matrices = base;
            crate::render::vxl_raster::apply_phobos_unit_part_recoil(
                &mut matrices,
                turret_travel,
                travel,
                lateral,
            );
            ModelUnitCopy {
                part: ModelPart::Barrel(gun),
                matrix: matrices[2],
                frame_slot: 0,
            }
        };
        if barrel_over_turret {
            group.push(make_turret());
            for (_, _, travel, lateral) in barrels {
                group.push(make_barrel(travel, lateral));
            }
        } else {
            for (_, _, travel, lateral) in barrels {
                group.push(make_barrel(travel, lateral));
            }
            group.push(make_turret());
        }
        copies.extend(group);
    }
    copies
}

/// Extra turret/barrel shadow copies for a Phobos multi-gun `Model=`: the
/// same copies as the body draw, built from the shadow's ground matrix and
/// current recoil so the model shadow mask includes every turret and barrel.
fn phobos_shadow_copies(
    declared: &DeclaredModel,
    pose: &ModelUnitPose,
    object: &crate::rules::object_type::ObjectType,
    entity: &crate::app::presentation::frame::ObjectRecord,
    shadow: &ModelShadowDraw,
) -> Vec<crate::render::model_draw::ModelUnitCopy> {
    let half_sizes = declared.half_sizes;
    let facing = shadow.facing;
    let slope = shadow.slope;
    phobos_unit_copies_from(declared, pose, object, entity, |offset| {
        crate::render::vxl_raster::ground_unit_pose_matrices(
            slope,
            GroundPose {
                angles: [0.0, 0.0],
                tunnel_tilt: None,
                body_facing: facing,
                slope_blend: None,
                turret_offset: offset,
            },
            half_sizes,
            pose.turret_facing,
            0,
        )
    })
}

/// Draw the admitted model shadow, then its body on the same frame.
pub(super) fn emit_model_unit(
    scene: &UnitScene<'_>,
    models: &mut crate::render::model_draw::ModelFrame,
    declared: &Arc<DeclaredModel>,
    pose: ModelUnitPose,
    draw: ModelUnitDraw<'_>,
    shadow: Option<ModelShadowDraw>,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    let ramp = scene
        .rules
        .and_then(|rules| super::model_art::model_ramp(rules, draw.house));
    let object = scene
        .rules
        .filter(|rules| rules.phobos())
        .and_then(|rules| rules.object(draw.type_id));
    let customized = object.is_some_and(|object| {
        object.extra_turret_count() > 0
            || object.extra_barrel_count() > 0
            || object.barrel_offset() != 0
            || object.barrel_over_turret().is_some()
    });
    let primary_offset = pose.turret_offset;
    let mut matrices = pose_matrices_for_offset(declared, &pose, primary_offset);
    let [turret_travel, barrel_travel] = draw.entity.pose.recoil.0;
    let primary_barrel_lateral = object.map_or(0, |object| object.barrel_offset());
    crate::render::vxl_raster::apply_phobos_unit_part_recoil(
        &mut matrices,
        turret_travel,
        barrel_travel,
        primary_barrel_lateral,
    );
    let (gun, unit_copies) = if customized && pose.gun.is_some() {
        let object = object.expect("customized implies a Phobos object");
        (
            None,
            phobos_unit_copies(declared, &pose, object, draw.entity),
        )
    } else {
        (pose.gun, Vec::new())
    };
    let request = ModelPose {
        model: Arc::clone(declared),
        matrices,
        unit_copies,
        gun,
        ramp,
        frames: model_frames(
            draw.entity,
            &declared.model,
            pose.gun,
            pose.radar.map(|(_, tilt)| tilt),
        ),
        light: ModelLight::Unit,
    };
    let Some(image) = models.request(request) else {
        return;
    };
    let [x, y, width, height] = image.rect;
    let [center_x, center_y] = draw.center;
    let top = center_y + y as f32;
    let bottom = top + height as f32;
    let depth = body_sort_depth(
        scene.presentation,
        draw.entity,
        bottom + draw.dock_depth_y_offset,
        draw.z,
        draw.lift_correction,
        scene.frame.high_terrain_lift(),
    );
    if let Some(shadow) = shadow {
        let shadow_copies = if customized && pose.gun.is_some() {
            phobos_shadow_copies(
                declared,
                &pose,
                object.expect("customized implies a Phobos object"),
                draw.entity,
                &shadow,
            )
        } else {
            Vec::new()
        };
        emit_model_shadow(
            scene,
            models,
            declared,
            draw.entity,
            shadow,
            shadow_copies,
            depth,
            pieces,
        );
    }
    // The drawn rectangle is the composite's, so the sinking waterline is
    // captured from it as from the voxel composite's (`0x0073BEA4`).
    let native = [
        x.wrapping_add(center_x as i32),
        y.wrapping_add(center_y as i32),
        width,
        height,
    ];
    let bounds = CompositeDrawBounds {
        padded: [top, height as f32],
        native: Some(native),
    };
    // The bridge split is two SHP blits here, so the voxel shader's split
    // flag and clip height are not set.
    let draw_state = scene.body_state(draw.entity, draw.draw_state, bounds);
    for region in body_blits(native[1], height, draw.depth.z_adjust, draw.depth.split)
        .into_iter()
        .flatten()
    {
        let row = region.top.wrapping_sub(native[1]);
        let rows = region.height as f32 / height as f32;
        let instance = SpriteInstance {
            affine: [0.0; 4],
            position: [center_x + x as f32, top + row as f32],
            size: [width as f32, region.height as f32],
            uv_origin: [
                image.uv_origin[0],
                image.uv_origin[1] + image.uv_size[1] * row as f32 / height as f32,
            ],
            uv_size: [image.uv_size[0], image.uv_size[1] * rows],
            // The blitters' RGBA source mode (`sprite_source.wgsl`).
            source_palette: 0,
            depth,
            tint: draw.tint,
            palette_light: draw.light,
            alpha: 1.0,
            draw_state,
            z_adjust: region.z_adjust as f32,
            z_gradient: pack_z_gradient(region.gradient, false),
            zshape_origin: [0.0, 0.0],
        };
        pieces.push(ObjectPieceInstance {
            target: ObjectTexture::ShpPage(image.page),
            render_z: RenderZPolicy::ReadOnly,
            instance,
        });
    }
}

/// The shadow piece of `declared` at `shadow`: the mask the model page holds
/// for the shadow key's facing and slope, through the SHP shadow edit, Z
/// read as the voxel stencil's (`0x00707280`'s blit, gradient Vertical).
fn emit_model_shadow(
    scene: &UnitScene<'_>,
    models: &mut crate::render::model_draw::ModelFrame,
    declared: &Arc<DeclaredModel>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    shadow: ModelShadowDraw,
    unit_copies: Vec<crate::render::model_draw::ModelUnitCopy>,
    body_depth: f32,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    let request = ModelShadow {
        model: Arc::clone(declared),
        matrix: crate::render::vxl_raster::body_draw_matrix(&VxlRenderParams {
            facing: shadow.facing,
            slope_type: shadow.slope,
            ..VxlRenderParams::default()
        }),
        considered_aircraft: shadow.considered_aircraft,
        nodes: ModelNodes::Unit,
        unit_copies,
    };
    let Some(image) = models.request_shadow(request) else {
        return;
    };
    let [x, y, width, height] = image.rect;
    let [anchor_x, anchor_y] = shadow.anchor;
    let bottom = anchor_y + y as f32 + height as f32;
    let depth = match shadow.depth {
        ShadowDepth::Body => body_depth,
        ShadowDepth::Own { lift_correction } => body_sort_depth(
            scene.presentation,
            entity,
            bottom,
            entity.position.z(),
            lift_correction,
            scene.frame.high_terrain_lift(),
        ),
        ShadowDepth::Ground => compute_sprite_depth(scene.presentation, bottom, 0),
    };
    pieces.push(ObjectPieceInstance {
        target: ObjectTexture::SpriteAtlasEdit(image.page, TerrainPiece::Shadow),
        render_z: RenderZPolicy::ReadOnly,
        instance: SpriteInstance {
            position: [anchor_x + x as f32, anchor_y + y as f32],
            size: [width as f32, height as f32],
            uv_origin: image.uv_origin,
            uv_size: image.uv_size,
            source_palette: 0,
            depth,
            tint: crate::map::lighting::DEFAULT_TINT,
            alpha: 1.0,
            // As an SHP shadow, the body's translucency is not the shadow's.
            draw_state: DrawState::default(),
            z_adjust: shadow.z_adjust,
            z_gradient: pack_z_gradient(ZGradient::Vertical, false),
            ..Default::default()
        },
    });
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;

    fn scanner_model(child: &str, on_turret: bool, path: &str) -> Model {
        use crate::assets::model_file::test_glb::GlbBuilder;
        use serde_json::json;

        let mut builder = GlbBuilder::default();
        let times = builder.floats(&[0., 1., 2.], "SCALAR", 1);
        let values = if path == "rotation" {
            builder.floats(
                &[
                    0., 0., 0., 1., -0.258819, 0., 0., 0.965926, -0.5, 0., 0., 0.866025,
                ],
                "VEC4",
                4,
            )
        } else {
            builder.floats(&[0.; 9], "VEC3", 3)
        };
        let glb = builder.build(json!({
            "nodes": [
                { "name": "body", "children": if on_turret { vec![] } else { vec![2] } },
                { "name": "turret", "children": if on_turret { vec![2] } else { vec![] } },
                { "name": child },
                { "name": "turret1" }
            ],
            "animations": [{
                "name": "turret",
                "channels": [{ "sampler": 0, "target": { "node": 2, "path": path } }],
                "samplers": [{ "input": times, "output": values }]
            }]
        }));
        Model::from_glb(&glb).expect("valid articulated model")
    }

    #[test]
    fn radar_turns_between_voxel_steps_without_moving_the_mount() {
        use crate::app::presentation::radar_coverage::steering::bearing_axis;
        use crate::render::vxl_raster::{
            ground_array_pose_matrices, ground_unit_pose_matrices, voxel_camera_view,
        };

        let camera = voxel_camera_view().inverse();
        let sizes = [25., 17.5];
        for step in 0..32 {
            let pose = GroundPose {
                body_facing: step * 8,
                angles: [0.; 2],
                tunnel_tilt: None,
                slope_blend: None,
                turret_offset: [-26, 0, 0],
            };
            for (slope, angles) in [(0, [0.; 2]), (2, [0.08, -0.05])] {
                let pose = GroundPose { angles, ..pose };
                let [body, base, _] = ground_unit_pose_matrices(slope, pose, sizes, 0, 0);
                // Include half ticks and the 16-bit wrap at north.
                for i in 0..=16u16 {
                    let bearing = (u16::from(step) * 2048).wrapping_add(i * 128);
                    let axis = bearing_axis(bearing);
                    let [hull, panel, _] = ground_array_pose_matrices(slope, pose, sizes, axis, 0);
                    assert_eq!(hull, body);
                    assert_eq!(panel.w_axis, base.w_axis);
                    if slope == 0 {
                        let forward = (camera * panel).x_axis.truncate().normalize();
                        let expected = glam::Vec3::new(axis[0], -axis[1], 0.).normalize();
                        assert!(
                            forward.distance(expected) < 0.0001,
                            "{bearing}: {forward:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn radar_elevation_selects_a_pose_from_the_turret_clip() {
        let model = scanner_model("Elevation", true, "rotation");
        for (angle, frame) in [(0, 0), (15, 1), (30, 1), (60, 2), (90, 2)] {
            assert_eq!(radar_turret_frame(&model, 0, angle), Some(frame));
        }
        assert_eq!(radar_turret_frame(&model, 1, 30), None);
    }

    #[test]
    fn other_glb_channels_keep_their_animation_clock() {
        let cooler = scanner_model("Cooler", true, "rotation");
        let sliding = scanner_model("ELEVATION", true, "translation");
        let elsewhere = scanner_model("ELEVATION", false, "rotation");
        for model in [cooler, sliding, elsewhere] {
            assert_eq!(radar_turret_frame(&model, 0, 30), None);
        }
    }

    /// Over a bridge a body taller than 16 rows is two blits, as `0x0073B2FE`
    /// draws it: the upper rows flat and 5 lower, the bottom 16 vertical;
    /// a shorter body, or one off a bridge, is one vertical blit.
    #[test]
    fn a_bridge_splits_the_body_into_two_blits() {
        let [upper, lower] = body_blits(100, 40, 7, true);
        assert_eq!(
            upper,
            Some(VoxelDepthRegion {
                top: 100,
                height: 24,
                gradient: ZGradient::Flat,
                z_adjust: 2,
            })
        );
        assert_eq!(
            lower,
            Some(VoxelDepthRegion {
                top: 124,
                height: 16,
                gradient: ZGradient::Vertical,
                z_adjust: 7,
            })
        );
        let whole = Some(VoxelDepthRegion {
            top: 100,
            height: 40,
            gradient: ZGradient::Vertical,
            z_adjust: 7,
        });
        assert_eq!(body_blits(100, 40, 7, false), [whole, None]);
        assert_eq!(
            body_blits(100, 12, 7, true),
            [
                Some(VoxelDepthRegion {
                    top: 100,
                    height: 12,
                    gradient: ZGradient::Vertical,
                    z_adjust: 7,
                }),
                None
            ]
        );
    }
}
