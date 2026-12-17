//! Voxel unit instance builders — per-frame SpriteInstance generation for VXL entities.
//!
//! Handles turret/barrel separation, harvest overlays, and VXL animation frames.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use super::helpers::{
    EntityDrawBand, compute_sprite_depth, ground_sort_row, in_view, projection_admitted,
    tactical_entity_admission,
};
use crate::app::PlatformState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::frame::{Motion, ObjectRecord};
use crate::app::presentation::render::draw_plan_lowering::{
    NativeDisplayOrder, ObjectPieceInstance, ObjectTexture, PlannedObjects,
};
use crate::app::presentation::render_pose::RenderPose;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::unit_motion::{AirPose, UnitMotion, UnitSample};
use crate::app::presentation::world::PresentationMatch;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::map::entities::EntityCategory;
use crate::map::lighting;
use crate::map::terrain::{TILE_HEIGHT, TILE_WIDTH};
use crate::render::batch::SpriteInstance;
use crate::render::draw_state::{DrawState, FX_SHADOW};
use crate::render::native_z::{
    SHP_DRAW_Z_ADJUST_PX, ZGradient, pack_voxel_z_gradient, pack_z_gradient,
};
use crate::render::sprite_atlas::{
    HARVEST_OVERLAY_IMAGE, ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey,
};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::unit_atlas::PoseTilt;
use crate::render::unit_atlas::{
    UnitSpriteEntry, UnitSpriteKey, VxlLayer, canonical_turret_facing, canonical_unit_facing,
};
use crate::render::unit_pose_cache::VxlPoseFrameCache;
use crate::rules::house_colors::{self, HouseColorIndex};
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::voxel_frame_catalog::{
    object_draws_turret_parts, object_indexed_turret_count, object_voxel_turret_index,
};
#[cfg(test)]
use crate::sim::movement::slope_transition::SLOPE_TRANSITION_FRAMES;
use crate::ui::game_screen::GameScreen;
use std::borrow::Cow;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "hover_draw_tests.rs"]
mod hover_draw_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "naval_draw_tests.rs"]
mod naval_draw_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "unit_body_draw_tests.rs"]
mod unit_body_draw_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "aircraft_body_point_tests.rs"]
mod aircraft_body_point_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "vehicle_depth_tests.rs"]
mod vehicle_depth_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "voxel_image_draw_tests.rs"]
mod voxel_image_draw_tests;

const NATIVE_TURRET_FIRST_START: u8 = 32;
const NATIVE_TURRET_FIRST_END_EXCLUSIVE: u8 = 160;

/// `extra_light` is the class's
/// [`crate::app::presentation::lighting::body_extra_light`].
fn vxl_body_tint(
    grid: &lighting::CellLightGrid,
    cell: (u16, u16),
    category: EntityCategory,
    extra_light: i32,
) -> [f32; 3] {
    match category {
        EntityCategory::Unit | EntityCategory::Aircraft => grid.body_tint_at(cell, extra_light),
        _ => grid.techno_tint_at(cell),
    }
}

/// The active `NoSpawnAlt` art id for one Unit draw, if any.
///
/// `UnitClass` reads `NoSpawnAlt`, calls
/// `SpawnManagerClass::CountDockedSpawns` (`0x006B7D50`), and selects the
/// preloaded `%sWO` auxiliary voxel only when that count is zero. This is a
/// presentation-time query: live but non-docked children still select the
/// alternate model, and no spawn-manager AI cadence participates.
///
/// The name is the drawn type's voxel image plus `WO`, the same name
/// `voxel_model_plan::load_generic` loaded the pair under. Using the section
/// name here would draw a file the loaders never resolve whenever `Image=`
/// points at another type's art. `object` is that drawn type's own record, so
/// the name comes from it instead of a second by-name lookup.
fn no_spawn_alt_type_id<'a>(
    object: Option<&'a crate::rules::object_type::ObjectType>,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    docked_spawns: Option<usize>,
) -> Option<Cow<'a, str>> {
    if docked_spawns != Some(0) {
        return None;
    }
    let object = object.filter(|object| object.no_spawn_alt())?;
    Some(Cow::Owned(
        crate::rules::voxel_frame_catalog::object_no_spawn_alt_variant_id(object, rules),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnitRenderSlopeState {
    Stable(u8),
    Transition {
        from_slope: u8,
        to_slope: u8,
        phase_num: i32,
        phase_den: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnitTextureSource {
    Stable(usize),
    Pose(usize),
    /// A stable key rendered in the native image cache's raster style.
    Styled(usize),
}

impl UnitTextureSource {
    pub(super) fn target(self) -> ObjectTexture {
        match self {
            Self::Stable(page) => ObjectTexture::UnitAtlasPage(page),
            Self::Pose(page) | Self::Styled(page) => ObjectTexture::UnitPosePage(page),
        }
    }
}

/// The image cache flags of the object drawing a voxel, from its current
/// native type's art: `UseBuffer=`, `DisableVoxelCache=` (`+0xDBE`, `0x00706806`) and
/// `DisableShadowCache=` (`+0xDBF`, `0x00706C33`).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct VoxelDrawer {
    pub use_buffer: bool,
    pub disable_voxel_cache: bool,
    pub disable_shadow_cache: bool,
}

impl VoxelDrawer {
    pub(super) fn of(rules: Option<&crate::rules::ruleset::RuleSet>, type_id: &str) -> Self {
        let Some(rules) = rules.filter(|rules| rules.object(type_id).is_some()) else {
            return Self::default();
        };
        // The three flags share one section: read it once.
        let entry = rules.art().exact_entry(type_id);
        Self {
            use_buffer: entry.is_some_and(|entry| entry.use_buffer),
            disable_voxel_cache: entry.is_some_and(|entry| entry.disable_voxel_cache),
            disable_shadow_cache: entry.is_some_and(|entry| entry.disable_shadow_cache),
        }
    }
}

/// What a part draw needs to render outside the selected model's atlas style.
pub(crate) struct DepthTestedImages<'a> {
    /// The owner's cell (`UnitFrameCaches::poses`).
    pub pose_cache: &'a std::cell::RefCell<crate::render::unit_pose_cache::VxlPoseFrameCache>,
    pub assets: &'a crate::assets::asset_manager::AssetManager,
    pub rules: Option<&'a crate::rules::ruleset::RuleSet>,
}

impl<'a> DepthTestedImages<'a> {
    pub(super) fn of(
        vxl_pose_frame_cache: &'a std::cell::RefCell<VxlPoseFrameCache>,
        rules: Option<&'a crate::rules::ruleset::RuleSet>,
        process_assets: &'a ProcessAssets,
    ) -> Option<Self> {
        Some(Self {
            pose_cache: vxl_pose_frame_cache,
            assets: process_assets.manager()?,
            rules,
        })
    }

    /// A render that reads or leaves depth ([`PartRender::live`]) of the
    /// stable `key` (`tilt` None) or a posed body, on the shared `depth`
    /// map: its image on `page` when stale, with its pool bytes.
    ///
    /// [`PartRender::live`]: crate::render::voxel_image_cache::PartRender::live
    pub(super) fn render_live(
        &self,
        render: crate::render::voxel_image_cache::PartRender,
        depth: &mut crate::render::vxl_raster::DepthMap,
        key: &UnitSpriteKey,
        tilt: Option<crate::render::unit_atlas::PoseTilt>,
        page: crate::render::unit_pose_cache::LivePage,
    ) -> Option<(UnitSpriteEntry, u32)> {
        if !render.live {
            return None;
        }
        let page = if render.stale {
            page
        } else {
            crate::render::unit_pose_cache::LivePage::None
        };
        self.pose_cache
            .borrow_mut()
            .render_live(self.assets, self.rules, key, tilt, depth, page)
    }
}

/// One part retrieved from the voxel atlas or pose cache, along with whether
/// retail blits it through the view-clipped rectangular blitter (cache miss or
/// uncached draw) rather than the unclipped cached RLE walker (cache hit).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct VoxelPartDraw {
    pub entry: UnitSpriteEntry,
    pub source: UnitTextureSource,
    pub bit_blit: bool,
}

/// One stable part drawn under its cache record `image` (None: uncached). A hit
/// blits the stored image; a miss or an uncached draw renders in the current
/// style ([`VoxelImageCache`]) and a miss stores it with `key`'s barrel pitch.
/// An image whose style differs from the selected model's atlas lives on a
/// retained pose page. Stale-depth images use a retained page for a record,
/// else this frame's.
///
/// [`VoxelImageCache`]: crate::render::voxel_image_cache::VoxelImageCache
pub(super) fn cached_part_entry(
    images: &mut crate::render::voxel_image_cache::VoxelImageCache,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    depth_tested_images: Option<&DepthTestedImages<'_>>,
    drawer: VoxelDrawer,
    image: Option<crate::render::voxel_image_cache::VoxelImageKey>,
    key: &UnitSpriteKey,
) -> Option<VoxelPartDraw> {
    use crate::render::unit_pose_cache::LivePage;
    let (drawn, entry) = atlas_get_with_frame_fallback(atlas, key)?;
    // Entry-only component fixtures have no model and retain their drawer's
    // matching atlas style. Production admission always installs the model.
    let atlas_style = atlas.raster_style(&drawn).unwrap_or(drawer.use_buffer);
    let variant = |depth_tested: bool| {
        let images = depth_tested_images.filter(|_| depth_tested != atlas_style)?;
        images.pose_cache.borrow_mut().render_styled(
            images.assets,
            images.rules,
            &drawn,
            depth_tested,
        )
    };
    let live = |render, depth: &mut _, page| {
        depth_tested_images?.render_live(render, depth, &drawn, None, page)
    };
    let size = entry.native_size();
    let (depth_tested, stale, bit_blit) = match image.filter(|_| !drawer.disable_voxel_cache) {
        Some(image) => {
            let hit = images.hit(&image).is_some();
            let stored = images.draw(
                image,
                drawer.use_buffer,
                key.barrel_pitch,
                size,
                |render, depth| match live(render, depth, LivePage::Retained) {
                    Some((stale, bytes)) => (Some(stale), bytes),
                    None => (
                        None,
                        variant(render.depth_tested).map_or_else(
                            || atlas.pool_bytes(&drawn).unwrap_or(0),
                            |(_, bytes)| bytes,
                        ),
                    ),
                },
            );
            (stored.depth_tested, stored.stale, !hit)
        }
        None => {
            let render = images.render_part(drawer.use_buffer, size);
            let stale = depth_tested_images
                .filter(|_| render.live)
                .and_then(|live| {
                    live.pose_cache.borrow_mut().uncached_body(
                        live.assets,
                        live.rules,
                        &drawn,
                        images.depth_map(),
                        render.stale,
                    )
                });
            (render.depth_tested, stale, true)
        }
    };
    if let Some(stale) = stale {
        return Some(VoxelPartDraw {
            entry: stale,
            source: UnitTextureSource::Styled(stale.page),
            bit_blit,
        });
    }
    if depth_tested == atlas_style {
        return Some(VoxelPartDraw {
            entry,
            source: UnitTextureSource::Stable(entry.page),
            bit_blit,
        });
    }
    let (entry, _) = variant(depth_tested)?;
    Some(VoxelPartDraw {
        entry,
        source: UnitTextureSource::Styled(entry.page),
        bit_blit,
    })
}

// Original755852..755875 initializes17..20 to identity, so the stable
// atlas can share the flat slot for those entries.
fn clamp_slope_for_render(slope: u8) -> u8 {
    if slope <= 16 { slope } else { 0 }
}

fn terrain_slope_for_render(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
) -> u8 {
    terrain
        .and_then(|t| t.cell(rx, ry))
        .map(|c| clamp_slope_for_render(c.slope_type))
        .unwrap_or(0)
}

/// The slope a ground Unit's shadow lies on. Base
/// `LocomotionClass::Shadow_Matrix @ 0x0055A7D0`, where Drive's (`0x004B0410`)
/// and Ship's (`0x0069FB20`) end, reads the cell under Location
/// (`0x0055A801..0x0055A80C`), whatever slope its body is drawing. A smoothed
/// body's is the point it is drawn at ([`VehicleGeometry::xyz`]).
fn unit_shadow_slope(
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    on_bridge: bool,
    [x, y, _]: [i32; 3],
) -> u8 {
    // A shadow on the high deck follows its level surface.
    if on_bridge {
        return 0;
    }
    clamp_slope_for_render(cells.map_or(0, |cells| cells.ground_fields(cells.lookup_world(x, y)).1))
}

/// The slope a Unit body's locomotor Draw_Matrix draws it at. `terrain`
/// supplies the fallback's cell slope. `angles` are the rocking angles
/// [`ground_pose_with_angles`] tilts this body by in this picture.
fn unit_render_slope_state(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    angles: [f32; 2],
) -> UnitRenderSlopeState {
    use crate::rules::locomotor_type::LocomotorKind;
    // Drive/Ship Draw_Matrix reads the locomotor-owned cache even when the
    // cached slope is zero. Terrain is only a compatibility fallback for
    // locomotor classes excluded from the native override pair.
    if let Some(slope_state) = locomotor_render_slope_state(entity) {
        return slope_state;
    }
    if entity.on_bridge() || entity.category() == EntityCategory::Aircraft {
        return UnitRenderSlopeState::Stable(0);
    }
    let kind = entity.locomotor;
    // `JumpjetLocomotionClass` Draw_Matrix (`0x0054DCC0`) is the facing matrix
    // of `LocomotionClass::Draw_Matrix @ 0x0055A730`, tilted only by its
    // `TiltCrashJumpjet=` arm: a Jumpjet body never takes a cell slope, landed
    // or airborne.
    // A body that has left the floor has no cell slope to sit on, so it never
    // enters the drive-track tilt transition. Upper-layer bodies therefore
    // keep their stable atlas shape. Teleport and Walk keep the base
    // `LocomotionClass::Draw_Matrix @ 0x0055A730` too (vtable slots
    // `0x007F5024`, `0x007F6A1C`), the level facing matrix on any ramp: a
    // Chrono Miner before the Drive its next move installs, or a vehicle
    // inside a Chronosphere warp's Teleport piggyback.
    // `TunnelLocomotionClass::Draw_Matrix` (`0x00729B40`) has no slope
    // transition. Its dig arm (`0x00729C52..`) composes the facing matrix with
    // the dig tilt and reads no cell slope. RESIDUAL: its Idle arm
    // (`0x00729B5D..0x00729BD9`) multiplies the cell's slope matrix
    // (`0x007559B0`) into the facing at once; VERA draws an Idle Tunnel level.
    if matches!(
        kind,
        Some(
            LocomotorKind::Jumpjet
                | LocomotorKind::Teleport
                | LocomotorKind::Walk
                | LocomotorKind::Tunnel
        )
    ) || band != EntityDrawBand::Ground
    {
        return UnitRenderSlopeState::Stable(0);
    }
    // `HoverLocomotionClass::Draw_Matrix @ 0x00513F40`: the level facing
    // matrix while rocking or powered, its cell's slope otherwise
    // ([`hover_draw_slope`](crate::sim::movement::hover::hover_draw_slope));
    // a rocking body's tilt is [`ground_pose_with_angles`]'s.
    if kind == Some(LocomotorKind::Hover) {
        // The sampled hull can still be rocking after its current native
        // angles have reached zero. The rocking matrix has no cell slope.
        let slope = if crate::map::voxel_pose::voxel_tilt_applies(angles) {
            0
        } else {
            entity.place.hover_draw_slope
        };
        return UnitRenderSlopeState::Stable(clamp_slope_for_render(slope));
    }
    // Only a Unit no locomotor state answers for, or with an unused
    // locomotor (Tunnel), reaches this cell-slope fallback.
    UnitRenderSlopeState::Stable(terrain_slope_for_render(
        terrain,
        entity.position.rx(),
        entity.position.ry(),
    ))
}

/// The pose's slope phase, read at the committed frame ([`RenderPose::slope`]).
fn locomotor_render_slope_state(
    entity: &crate::app::presentation::frame::ObjectRecord,
) -> Option<UnitRenderSlopeState> {
    entity.pose.slope.map(render_slope_phase)
}

fn render_slope_phase(
    phase: crate::sim::movement::slope_transition::SlopeRenderPhase,
) -> UnitRenderSlopeState {
    match phase {
        crate::sim::movement::slope_transition::SlopeRenderPhase::Stable(slope) => {
            UnitRenderSlopeState::Stable(clamp_slope_for_render(slope))
        }
        crate::sim::movement::slope_transition::SlopeRenderPhase::Transition {
            from_slope,
            to_slope,
            phase_num,
            phase_den,
        } => {
            let from_slope = clamp_slope_for_render(from_slope);
            let to_slope = clamp_slope_for_render(to_slope);
            if from_slope == to_slope {
                UnitRenderSlopeState::Stable(to_slope)
            } else {
                UnitRenderSlopeState::Transition {
                    from_slope,
                    to_slope,
                    phase_num,
                    phase_den,
                }
            }
        }
    }
}

/// Aircraft4145FD and Foot4DAF5E each add the locomotor's Draw_Point.
/// Keep this body point separate from the physical entity anchor.
fn aircraft_body_offset_y(
    frame: u32,
    entity: &ObjectRecord,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> f32 {
    if entity.category() != EntityCategory::Aircraft {
        return 0.0;
    }
    let Some(Motion::Fly {
        taking_off,
        landing,
        ..
    }) = entity.details().motion
    else {
        return 0.0;
    };
    let Some(object) = object else {
        return 0.0;
    };
    let height = entity.place.flight_height;
    let base = entity.place.landing_base;
    // MainTick renders before Logic55DC9E, then increments at55DE7E/81.
    // The next Draw_Point4CF8D8 reads that committed global frame directly.
    // Original4CF8B1 tests TechnoType+0xC95; VERA resolves FlyNoWobbles there
    // when Phobos plays, otherwise that method returns the retail value.
    let no_wobbles = rules.map_or_else(
        || object.is_dropship(),
        |rules| rules.fly_no_wobbles_for(object),
    );
    let delta = crate::render::locomotor_visual::fly_draw_point_y(
        frame, no_wobbles, taking_off, landing, height, base,
    ) as f32;
    delta + delta
}

/// The physical anchor carries altitude. Fly's Draw_Point moves only the
/// body; its ground shadow queries terrain at the displayed world XY.
struct VehicleGeometry {
    pose: RenderPose,
    sample: Option<UnitSample>,
    tilt: Option<PoseTilt>,
    transient_tilt: bool,
    body_offset_y: f32,
    committed_body_offset_y: f32,
    /// The world point the draw's terrain queries read: on a smoothed frame
    /// the displayed point.
    xyz: [i32; 3],
    /// The world point Foot depth (0x004DAFC0) reads: on a smoothed frame
    /// the displayed point, for every locomotor.
    depth_xyz: [i32; 3],
    shadow_offset: [f32; 2],
    lift_correction: f32,
}

impl VehicleGeometry {
    fn read(
        entity: &ObjectRecord,
        band: EntityDrawBand,
        frame: u32,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        object: Option<&crate::rules::object_type::ObjectType>,
        motion: Option<&UnitMotion>,
        revealed: impl FnOnce() -> bool,
    ) -> Self {
        let motion = motion.filter(|motion| motion.sampling());
        let kind = entity.locomotor;
        let native = entity.pose;
        let native_tilt = body_pose_with_angles(
            entity,
            band,
            object.is_some_and(|o| o.tilt_crash_jumpjet),
            native.angles,
            native.rocket_pitch,
            object,
            native.fly_bank_direction,
        );
        let location = entity.hud.location;
        let xyz = [location.x, location.y, location.z];
        let air = matches!(
            (entity.category(), kind),
            (EntityCategory::Aircraft, Some(LocomotorKind::Fly))
                | (EntityCategory::Unit, Some(LocomotorKind::Jumpjet))
        );
        let surface_vehicle = entity.category() == EntityCategory::Unit
            && matches!(kind, Some(LocomotorKind::Ship | LocomotorKind::Hover));
        let native_air = AirPose {
            body_offset_y: aircraft_body_offset_y(frame, entity, rules, object),
            ground_y: if (air || surface_vehicle) && motion.is_some() {
                crate::util::lepton::absolute_leptons_to_screen(xyz[0], xyz[1], 0).1
            } else {
                0.0
            },
            tilt: match native_tilt {
                Some(PoseTilt::FlyNormal { pitch, roll, .. }) => [pitch, roll],
                Some(PoseTilt::Jumpjet(angles)) => angles,
                _ if surface_vehicle => native.angles,
                _ => [0.0; 2],
            },
        };
        let mut result = Self {
            pose: native,
            sample: None,
            tilt: native_tilt,
            transient_tilt: false,
            body_offset_y: native_air.body_offset_y,
            committed_body_offset_y: native_air.body_offset_y,
            xyz,
            depth_xyz: [xyz[0], xyz[1], entity.place.world_z_leptons_off_map],
            shadow_offset: [0.0; 2],
            lift_correction: 0.0,
        };
        let Some((motion, sample)) = motion
            .and_then(|motion| motion.sample(entity, band, native_air).map(|s| (motion, s)))
            .filter(|_| revealed())
        else {
            return result;
        };
        result.sample = Some(sample);
        result.pose = motion.pose(sample, native);
        // Render 0x005F4B10 draws a unit at vt+0xAC, its Location, and the
        // terrain its draw asks about is that Location's too: the cliff score
        // 0x00704240 (vt+0x1B8) for Foot depth, base Shadow_Matrix 0x0055A7D0
        // for the slope its shadow lies on (0x0055A801..0x0055A80C). A
        // smoothed body asks both at the point it is drawn at.
        let displayed = motion.world_coord(sample, xyz);
        result.xyz = displayed;
        result.depth_xyz = [
            displayed[0],
            displayed[1],
            motion.depth_height(sample, result.depth_xyz[2]),
        ];
        if air || surface_vehicle {
            let drawn = motion.air_pose(sample);
            result.body_offset_y = drawn.body_offset_y;
            let (projected_x, projected_y) =
                crate::util::lepton::absolute_leptons_to_screen(result.xyz[0], result.xyz[1], 0);
            // The terrain queries use integer leptons. Carry the display's
            // subpixel planar motion through their projection. A Hover's
            // bob and an aircraft's climb leave the ground shadow still.
            result.shadow_offset = [
                result.pose.screen[0] - projected_x,
                drawn.ground_y - projected_y,
            ];
            result.lift_correction =
                (drawn.ground_y - native_air.ground_y) - (result.pose.screen[1] - native.screen[1]);
            if surface_vehicle {
                // Ship and Hover use the existing uncached ground rocking
                // matrix for hull, gun and barrel (Ship 0x0069F670, Hover
                // 0x00513F40). Water wakes have their own world Location.
                result.pose.angles = drawn.tilt;
            } else if drawn.tilt != native_air.tilt {
                let [pitch, roll] = drawn.tilt;
                let aircraft_pitch = match native_tilt {
                    Some(PoseTilt::FlyNormal { aircraft_pitch, .. })
                    | Some(PoseTilt::Fly { aircraft_pitch, .. }) => aircraft_pitch,
                    _ => 0.0,
                };
                result.tilt = if pitch == 0.0 && roll == 0.0 && aircraft_pitch == 0.0 {
                    None
                } else if kind == Some(LocomotorKind::Fly) {
                    if matches!(native_tilt, Some(PoseTilt::Fly { .. })) {
                        Some(PoseTilt::Fly {
                            angles: drawn.tilt,
                            aircraft_pitch,
                        })
                    } else {
                        Some(PoseTilt::FlyNormal {
                            pitch,
                            roll,
                            aircraft_pitch,
                        })
                    }
                } else {
                    Some(PoseTilt::Jumpjet(drawn.tilt))
                };
                // A fractional bank is a frame-local pose. It cannot fill
                // the native voxel image keyed by the endpoint's roll sign.
                result.transient_tilt = true;
            }
        }
        result
    }

    fn body_point(&self, physical: [f32; 2]) -> [f32; 2] {
        [physical[0], physical[1] + self.body_offset_y]
    }

    fn align_shadow(&self, ground: &mut [f32; 2]) {
        ground[0] += self.shadow_offset[0];
        ground[1] += self.shadow_offset[1];
    }

    /// Where a smoothed body is drawn ([`Self::xyz`]), which its light
    /// reads ([`voxel_body_light`]); `None` for an unsmoothed body.
    fn drawn_point(&self) -> Option<crate::sim::components::DriveCoord> {
        self.sample.map(|_| {
            let [x, y, z] = self.xyz;
            crate::sim::components::DriveCoord { x, y, z }
        })
    }
}

/// The tint and palette light a voxel body is drawn with. A Unit or Aircraft
/// draw reads its light at its Location: the intensity of that Location's
/// cell (Unit DrawIt takes the cell through vt+0x1B8 at `0x0073CF26` and
/// reads it at `0x0073D06C` or `0x0073D0B4`) plus the arms of
/// [`crate::app::presentation::lighting::body_extra_light_at`]. A smoothed
/// body reads both at `drawn`, where it is drawn
/// ([`VehicleGeometry::drawn_point`]), and a carried one where its Carryall
/// is drawn; an unsmoothed one at `own_cell`, the cell it stands in.
fn voxel_body_light(
    grid: &lighting::CellLightGrid,
    entity: &ObjectRecord,
    own_cell: (u16, u16),
    drawn: Option<crate::sim::components::DriveCoord>,
    rules: &crate::rules::ruleset::RuleSet,
    sim: &crate::sim::world::Simulation,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    let cell = crate::app::presentation::lighting::body_light_cell(own_cell, drawn);
    let extra_light =
        crate::app::presentation::lighting::body_extra_light_at(entity, drawn, rules, sim, cells);
    (
        vxl_body_tint(grid, cell, entity.category(), extra_light),
        crate::app::presentation::lighting::body_palette_light(grid, cell, extra_light),
    )
}

/// Depth key for one voxel body, from the screen row it was drawn at.
///
/// The entity's height comes off the sort key. Bridge depth treatment belongs
/// to the unit's composite blit, never to a separate object painter queue.
pub(super) fn body_sort_depth(
    presentation: &MatchPresentationState,
    entity: &crate::app::presentation::frame::ObjectRecord,
    drawn_row_y: f32,
    z: u8,
    lift_correction: f32,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) -> f32 {
    compute_sprite_depth(
        presentation,
        ground_sort_row(entity, drawn_row_y, high_terrain) + lift_correction,
        z,
    )
}

/// Iterate visible voxel units from EntityStore and build SpriteInstances.
///
/// Non-turret units emit a single Composite sprite. Turret units emit up to 3
/// sprites: Body at body facing, Turret + Barrel at turret facing with screen
/// offset computed from art.ini TurretOffset.
///
/// All pieces retain the body's Display parent, including Air and Top objects.
/// Atlas pages select textures only; they never replace native member order.
pub fn build_unit_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    settings: &RetailOptionsProfile,
    objects: &mut PlannedObjects,
    display_order: &NativeDisplayOrder,
) {
    let Some(frame) = match_state
        .match_presentation
        .frame(&match_state.sim_runtime)
    else {
        return;
    };
    let Some(mut visit) = unit_visitor(
        platform,
        renderer,
        screen,
        match_state,
        rules,
        process_assets,
        settings,
        display_order,
    ) else {
        return;
    };
    for (entity, band) in super::helpers::drawn_display_entities(&frame) {
        visit(objects, entity, band, None);
    }
}

/// [`build_unit_instances`] for one Display member with its band: the Unit
/// or voxel object, if it draws. The caller visits the members in Display
/// order, so each voxel render meets the buffers the render before it left
/// ([`crate::render::voxel_image_cache`]).
pub(crate) fn unit_visitor<'a>(
    platform: &'a PlatformState,
    renderer: &'a RendererState,
    screen: &'a GameScreen,
    match_state: PresentationMatch<'a>,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    process_assets: &'a ProcessAssets,
    settings: &'a RetailOptionsProfile,
    display_order: &'a NativeDisplayOrder,
) -> Option<
    impl FnMut(
        &mut PlannedObjects,
        &crate::app::presentation::frame::ObjectRecord,
        EntityDrawBand,
        Option<&mut super::shp::ShpVisit<'_>>,
    ) + 'a,
> {
    let runtime = match_state.sim_runtime.presentation()?;
    let sim = &runtime.simulation;
    let atlas = match_state.match_presentation.atlases().unit_atlas()?;
    let frame = match_state
        .match_presentation
        .frame(&match_state.sim_runtime)?;
    // Where the frame placed its buildings on high terrain: every sort row
    // and arm point below places them the same way.
    let high_terrain = frame.high_terrain_lift();
    let z = match_state.input.zoom_level();
    let (cam_x, cam_y, sw, sh) = (
        match_state.input.camera_x(),
        match_state.input.camera_y(),
        renderer.render_width(screen) as f32 / z,
        renderer.render_height(screen) as f32 / z,
    );
    let admission = super::helpers::TacticalAdmission::of_state(
        platform,
        renderer,
        screen,
        match_state,
        settings,
    );
    let local_owner =
        crate::app::input::commands::preferred_local_owner_name(&match_state.sim_runtime);
    let local_owner_id = local_owner.as_deref().and_then(|o| sim.interner().get(o));
    let ignore_visibility = match_state.sandbox_full_visibility();
    let art_reg: Option<&crate::rules::art_data::ArtRegistry> = rules.map(|rules| rules.art());
    // VERA-only, experimental (docs/en/picture-model-art.md): the rules when a
    // type declares a model, else None and no draw looks for one.
    let model_art = rules.filter(|rules| rules.declares_models());
    // VERA-only: HD art's pictures of voxel units, when the pack has any.
    let hd_voxels = match_state
        .match_presentation
        .atlases()
        .sprite_atlas()
        .and_then(|sprites| sprites.hd_voxels());
    let terrain = sim.resolved_terrain();
    // The draw's own query of the live map: lighting and Hover's Is_Powered
    // height read through it, and a miss stamps its dummy, not the simulation's.
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    match_state
        .match_presentation
        .sinking_waterlines_mut()
        .retain(|id| frame.contains(id));

    let surface_view = crate::app::presentation::render::tactical_surface_line_viewport(
        platform,
        renderer,
        screen,
        match_state,
        settings,
    );
    // What every unit's draw asks by owner or by name, asked once per draw:
    // a house's colour, a type's voxel image flags, and a model's frame
    // count and turret offset.
    let mut owner_colours: crate::util::lookup_hash::LookupMap<
        crate::sim::intern::InternedId,
        HouseColorIndex,
    > = Default::default();
    let mut drawers: crate::util::lookup_hash::LookupMap<
        crate::sim::intern::InternedId,
        VoxelDrawer,
    > = Default::default();
    let mut models: crate::util::lookup_hash::LookupMap<(smol_str::SmolStr, i32), ModelFacts> =
        Default::default();
    // One object's pieces and its cargo's, built here before the object is
    // planned: the pieces' builders read the object's own pieces so far, and
    // the cargo draws first though it is built after the body. That copy into
    // the plan stays; reused for every unit of the draw, it allocates nothing
    // once these have grown.
    let mut pieces = Vec::new();
    let mut cargo_pieces = Vec::new();
    Some(
        move |objects: &mut PlannedObjects,
              entity: &crate::app::presentation::frame::ObjectRecord,
              member_band: EntityDrawBand,
              shp_cargo: Option<&mut super::shp::ShpVisit<'_>>| {
            // One object's pieces: the visited member, or the cargo a Carryall
            // draws inside its own Draw_It (`carried`).
            let mut draw = |entity: &crate::app::presentation::frame::ObjectRecord,
                            carried: Option<CarriedDraw>,
                            pieces: &mut Vec<ObjectPieceInstance>|
             -> Option<DrawnBody> {
                if entity.category() != EntityCategory::Unit && !entity.is_voxel() {
                    return None;
                }
                let band = carried.map_or(member_band, |carried| carried.band);
                // The screen cull reads only the position, and nothing between here
                // and the waterline capture writes, so an object off the screen
                // skips the admission work below.
                let motion = match_state.match_presentation.effects().unit_motion();
                // Most records in a big battle miss the viewport. A Unit's
                // current and formerly visible points bound its step. The
                // aircraft span also contains its ground shadow; the slack
                // covers a complete compatible step even on a descending turn.
                if carried.is_none() {
                    let distant = if entity.category() == EntityCategory::Unit {
                        !projection_admitted(entity.pose.screen, admission)
                            && !motion
                                .painted_anchor(entity.stable_id())
                                .is_some_and(|p| projection_admitted(p, admission))
                    } else {
                        frame
                            .slot_and_span(entity.stable_id())
                            .is_some_and(|(_, span)| {
                                !in_view(
                                    span.x,
                                    span.top,
                                    TILE_WIDTH,
                                    span.bottom - span.top + TILE_HEIGHT,
                                    cam_x,
                                    cam_y,
                                    sw,
                                    sh,
                                    480.0,
                                )
                            })
                    };
                    if distant {
                        return None;
                    }
                }
                let object_type =
                    rules.and_then(|rules| sim.interner().object_type(entity.type_ref(), rules));
                let geometry = VehicleGeometry::read(
                    entity,
                    band,
                    sim.session().binary_frame(),
                    rules,
                    object_type,
                    (carried.is_none() && entity.is_voxel()).then_some(motion),
                    || {
                        ignore_visibility
                            || local_owner_id.is_none_or(|viewer| {
                                super::helpers::cell_revealed(
                                    sim.fog(),
                                    viewer,
                                    (entity.position.rx(), entity.position.ry()),
                                    cells.as_ref(),
                                )
                            })
                    },
                );
                let aircraft_shadow = aircraft_draw_shadow(entity, object_type, terrain, &geometry);
                let render_pose = geometry.pose;
                // A carried cargo is drawn at its Carryall's point, not culled by
                // its own.
                let anchor = unit_draw_anchor(
                    entity,
                    render_pose.screen,
                    admission,
                    [cam_x, cam_y, sw, sh],
                    aircraft_shadow.as_ref().map(|pose| pose.anchor),
                );
                let sx = match (carried, anchor) {
                    (Some(_), _) => 0.0,
                    (None, Some([sx, _sy])) => sx,
                    (None, None) => return None,
                };
                let sy = render_pose.screen[1] - render_pose.visual_lift;
                // Common visibility, passenger, limbo, and DrawState admission is shared below.
                let pos = &entity.position;
                let mut observer = entity.seen.observer;
                let Some((type_name, mut body)) = unit_body_draw(
                    entity,
                    sim.interner(),
                    rules,
                    band,
                    sim.session().binary_frame(),
                    observer,
                    cells.as_ref(),
                ) else {
                    return None;
                };
                // The actual object still owns locomotor pose and shadow admission.
                if let Some(tilt) = geometry.tilt {
                    body = BodyDraw::Pose(tilt);
                } else if matches!(body, BodyDraw::Pose(_)) {
                    body = BodyDraw::Composite;
                }
                // RESIDUAL: a carried cargo draws no shadow. Natively its
                // DrawVoxelBody draws one 14 pixels above its body point
                // (`0x0073C36C`), lower again over a bridge cell it is not on
                // (`0x0073C3B9..0x0073C41B`). Trigger: any tote. Effect: no dark
                // shape behind the carried vehicle, which mostly covers it.
                let no_shadow = carried.is_some()
                    || rules
                        .and_then(|rules| sim.interner().object_type(entity.type_ref(), rules))
                        .is_some_and(|object| object.no_shadow);
                let type_str = type_name.as_ref();
                // The type whose `NoSpawnAlt=` picked this draw, for the
                // `%sWO` picture and declared-model lookups below.
                let drawn_object = drawn_base_object(entity, sim.interner(), rules);
                // VERA-only, experimental: the drawn type's declared model,
                // which replaces its VXL parts (`model_units`).
                let declared_model = model_art.and_then(|rules| {
                    super::model_units::declared_model_of(rules, type_str, drawn_object)
                });
                // The drawn model's record, once for its turret index and
                // gun parts below.
                let model_object = drawn_model_object(entity, type_str, sim.interner(), rules);
                observer.drawn_voxel = Some(true);
                let remap_owner = entity
                    .details()
                    .disguise
                    .as_ref()
                    .filter(|_| {
                        DrawState::draws_disguise(entity, sim.session().binary_frame(), observer)
                    })
                    .and_then(|state| state.house())
                    .unwrap_or(entity.owner());
                let hc: HouseColorIndex = *owner_colours.entry(remap_owner).or_insert_with(|| {
                    match_state
                        .match_presentation
                        .effective_house_color_map()
                        .get(sim.interner().resolve(remap_owner))
                        .copied()
                        .unwrap_or_default()
                });
                // The cargo is in limbo inside its Carryall, whose admission the
                // Display member already passed; only its own DrawState applies.
                let draw_decision = match carried {
                    Some(_) => carried_admission(
                        entity,
                        sim.session().binary_frame(),
                        house_color_to_remap_row(hc),
                        observer,
                    ),
                    None => tactical_entity_admission(
                        super::helpers::TacticalEntityPurpose::Drawing,
                        entity,
                        local_owner_id,
                        sim.fog(),
                        ignore_visibility || sim.viewer_is_defeated(local_owner_id),
                        sim.session().binary_frame(),
                        house_color_to_remap_row(hc),
                        observer,
                    ),
                }?;
                // Render slope comes from the locomotor's cached previous/current
                // slope during gamemd's 3-frame transition, moved on with a
                // smoothed body (`UnitMotion::pose`), then falls back to the
                // stable terrain slope path.
                let slope_state = render_pose
                    .slope
                    .map(render_slope_phase)
                    .unwrap_or_else(|| {
                        unit_render_slope_state(
                            match_state.terrain_template(),
                            entity,
                            band,
                            render_pose.angles,
                        )
                    });
                // A lifted body's shadow (Jumpjet, Hover) goes through
                // [`emit_lifted_unit_shadow`].
                let shadow_slope =
                    unit_shadow_slope(cells.as_ref(), entity.on_bridge(), geometry.xyz);
                let interp_z = pos.z();
                let draw_state = draw_decision.state;
                // A carried cargo has its Carryall's Location (AircraftClass::
                // AI, SetLocation vt+0x1B4 at `0x004151AA`), so it is lit
                // where its Carryall is drawn.
                let light_at =
                    carried.map_or_else(|| geometry.drawn_point(), |carried| carried.light_at);
                let (tint, palette_light) = voxel_body_light(
                    match_state.match_presentation.effects().lighting().grid(),
                    entity,
                    (pos.rx(), pos.ry()),
                    light_at,
                    &runtime.resources.rules,
                    sim,
                    cells.as_ref(),
                );
                // UnitClass::DrawVoxelBody's curtain arm (`0x0073BF9C..0x0073BFB8`):
                // the intensity of the hull, turret and barrel composite, whose blit
                // (vt+0x55C, `0x0073C1A5`) picks its LightConvert row from it. The
                // parts are drawn into the composite's 8-bit surface (`0x0073B547`; a
                // 256x256 surface of one byte per pixel, `0x007473FA..0x0074741C`),
                // where TechnoClass::Draw's own arm lights nothing. The harvest
                // overlay keeps the unscaled light: UnitClass::Draw blits it with its
                // own intensity (`0x0073D283`). Every other voxel body, such as an
                // aircraft's, takes TechnoClass::Draw's arm (`0x0070678D..
                // 0x007067E2`), the same scale.
                // Unit's remaining colour/deactivation phase is shared by all
                // stable and posed hull/turret/barrel consumers below. The harvest
                // overlay continues to receive the original light.
                let (body_tint, body_light) =
                    crate::app::presentation::lighting::techno_effect_light(
                        entity,
                        tint,
                        palette_light,
                        sim,
                        rules,
                        crate::app::presentation::lighting::TechnoDraw::Voxel,
                    );
                let (body_tint, body_light) =
                    crate::app::presentation::lighting::unit_voxel_effect_light(
                        entity,
                        body_tint,
                        body_light,
                        rules,
                        sim,
                        sim.session().binary_frame(),
                    );
                let [center_x, center_y] = match carried {
                    Some(carried) => carried_body_point(carried.point, entity),
                    None => [sx, sy],
                };

                let body_point = geometry.body_point([center_x, center_y]);

                // Docked miners render in front of the refinery building they're on.
                // The pad cell is inside the building footprint (north of the south edge),
                // so without adjustment the miner's depth_y is above the building's
                // foundation bottom and it draws behind. We offset depth_y in screen-space
                // (not depth-space) so the correction scales naturally with map size.
                // One full tile height pushes the sort point past the foundation bottom.
                // The condition is the miner standing in a building's cell — the pad,
                // from rolling in through the turn and the unload until it leaves —
                // not a dock phase: the War Miner docks through its Enter and Unload
                // missions. VERA-internal draw-order heuristic, not a port of the
                // native display sort. It tests the cell the body is drawn in,
                // where Foot depth's refinery term (0x00704350) looks too.
                let [drawn_x, drawn_y, _] = geometry.depth_xyz;
                let dock_depth_y_offset: f32 = if entity.miner.is_some()
                    && let (Ok(rx), Ok(ry)) =
                        (u16::try_from(drawn_x / 256), u16::try_from(drawn_y / 256))
                    && sim
                        .occupancy()
                        .first_building_on_layer(
                            rx,
                            ry,
                            crate::sim::movement::locomotor::MovementLayer::Ground,
                        )
                        .is_some()
                {
                    TILE_HEIGHT
                } else {
                    0.0
                };

                let turret_index =
                    object_voxel_turret_index(model_object, entity.current_turret_index());
                let model = *models
                    .entry((smol_str::SmolStr::new(type_str), turret_index))
                    .or_insert_with(|| {
                        let turret_offset =
                            art_reg
                                .and_then(|art| art.get(type_str))
                                .map_or([0; 3], |entry| {
                                    entry.effective_turret_offset(
                                        rules.is_some_and(|rules| rules.phobos()),
                                    )
                                });
                        let body_frames = body_frame_count(type_str, &atlas.frame_counts);
                        let voxel = hd_voxels.and_then(|_| rules?.loaded_voxel_model(type_str));
                        ModelFacts {
                            body_frames,
                            turret_offset,
                            body_pictures: hd_voxels.zip(rules).and_then(|(hd, rules)| {
                                super::hd_units::body_pictures_for(
                                    hd,
                                    rules,
                                    type_str,
                                    drawn_object,
                                )
                            }),
                            gun_pictures: match hd_voxels.zip(voxel) {
                                Some((hd, voxel))
                                    if object_draws_turret_parts(model_object, turret_index) =>
                                {
                                    let indexed = object_indexed_turret_count(model_object) > 0;
                                    let index = indexed.then_some(turret_index);
                                    super::hd_units::gun_pictures(hd, voxel, index)
                                }
                                Some(_) => super::hd_units::GunPictures::NoneNeeded,
                                None => super::hd_units::GunPictures::Missing,
                            },
                        }
                    });
                let (anim_frame, turret_frame) = animation_frames_of(
                    entity,
                    type_str,
                    model.body_frames,
                    turret_index,
                    &atlas.frame_counts,
                );

                // Chrono teleport doesn't tint the unit — the visual effect is the
                // WarpOut animation overlay; the unit itself stays fully opaque.
                let alpha: f32 = 1.0;
                // 0x73B140's split is inside the same native parent draw call.
                // Ground units, including those below bridges, keep LayerClass order.
                let drawer_type = super::helpers::unit_draw_type_ref(entity, sim.interner(), rules);
                let drawer = *drawers
                    .entry(drawer_type)
                    .or_insert_with(|| VoxelDrawer::of(rules, sim.interner().resolve(drawer_type)));
                // Aircraft4148A0 draws the unmasked ground shadow before its body
                // at4149D7. Unlike Unit's masked suffix, the body's later pixels
                // cover its own stencil when parked or low above the ground.
                if let Some(pose) = aircraft_shadow.filter(|_| declared_model.is_none()) {
                    emit_aircraft_shadow_sprite(
                        match_state,
                        atlas,
                        drawer,
                        entity,
                        type_str,
                        anim_frame,
                        pose,
                        geometry.xyz,
                        draw_state,
                        rules,
                        pieces,
                    );
                }

                // Sampled at the turret's frame, so the two sprites cannot disagree.
                let body_facing = (render_pose.body >> 8) as u8;
                let mut ground_pose = ground_pose_with_angles(
                    entity,
                    slope_state,
                    sim.session().binary_frame(),
                    render_pose.angles,
                );
                if let Some(ground_pose) = ground_pose.as_mut() {
                    ground_pose.body_facing =
                        crate::render::vxl_raster::voxel_facing_step_u16(render_pose.body) * 8;
                }
                // VERA-only: HD art's pictures of a level unit (`hd_units`).
                let level =
                    ground_pose.is_none() && matches!(slope_state, UnitRenderSlopeState::Stable(0));
                let picture = |pictures: Option<usize>, step, frame| {
                    let (hd, pictures) = hd_voxels.zip(pictures).filter(|_| level)?;
                    hd.entry(pictures, step, frame, hc)
                };
                let body_picture = picture(
                    model.body_pictures,
                    crate::render::vxl_raster::voxel_facing_step(body_facing),
                    anim_frame,
                );
                // OREGATH is drawn before the harvester's body and shadow,
                // with hardcoded opaque Z-read-only flags so the harvester
                // hull paints over overlapping gathering pixels.
                if carried.is_none()
                    && let Some(overlay) = harvest_overlay(rules, sim, entity)
                    && let Some((page, instance)) = emit_harvest_overlay(
                        match_state,
                        entity,
                        &overlay,
                        {
                            let arm = harvest_arm_screen_position(entity, high_terrain);
                            (
                                arm.0 + render_pose.screen[0] - entity.pose.screen[0],
                                arm.1 + render_pose.screen[1] - entity.pose.screen[1],
                            )
                        },
                        pos.z(),
                        tint,
                        palette_light.brightness(),
                        geometry.depth_xyz,
                    )
                {
                    pieces.push(ObjectPieceInstance {
                        target: ObjectTexture::ShpPage(page),
                        render_z: RenderZPolicy::ReadOnly,
                        instance,
                    });
                }
                let body_pieces_start = pieces.len();

                let mut picture_shadow_parts = LiftedShadowParts::default();
                if let Some(declared) = declared_model {
                    let (turret_facing, barrel_elevation) = match body {
                        BodyDraw::Turret { .. } => (render_pose.turret, render_pose.barrel),
                        _ => (render_pose.body, render_pose.barrel),
                    };
                    let shadow = model_shadow_draw(
                        match_state,
                        rules,
                        entity,
                        [type_str, sim.interner().resolve(entity.type_ref())],
                        no_shadow,
                        band,
                        aircraft_shadow.as_ref(),
                        &geometry,
                        body_facing,
                        shadow_slope,
                        [center_x, center_y],
                    );
                    super::model_units::emit_model_unit(
                        super::model_units::ModelUnitContext {
                            platform,
                            renderer,
                            screen,
                            match_state,
                            rules,
                            settings,
                        },
                        declared,
                        super::model_units::ModelUnitPose {
                            tilt: match body {
                                BodyDraw::Pose(tilt) => Some(tilt),
                                _ => None,
                            },
                            ground: ground_pose,
                            slope_type: stable_slope_for_key(slope_state),
                            slope_blend: slope_blend_for_render_state(slope_state),
                            body_facing,
                            turret_facing: (turret_facing >> 8) as u8,
                            barrel_pitch: crate::render::vxl_raster::voxel_facing_step_u16(
                                barrel_elevation,
                            ) as i8
                                - 8,
                            turret_offset: model.turret_offset,
                            gun: u32::try_from(turret_index).ok(),
                        },
                        super::model_units::ModelUnitDraw {
                            entity,
                            center: body_point,
                            depth_xyz: geometry.depth_xyz,
                            lift_correction: geometry.lift_correction,
                            dock_depth_y_offset,
                            z: interp_z,
                            tint: body_tint,
                            light: body_light,
                            draw_state,
                            house: hc,
                        },
                        shadow,
                        pieces,
                        high_terrain,
                    );
                } else if let BodyDraw::Pose(tilt) = body {
                    let key = UnitSpriteKey {
                        type_id: type_str.into(),
                        turret_index,
                        facing: canonical_unit_facing(body_facing),
                        layer: VxlLayer::Composite,
                        frame: anim_frame,
                        slope_type: stable_slope_for_key(slope_state),
                        barrel_pitch: 0,
                    };
                    // The Fly normal arm's key adds its pitch (4) and roll direction
                    // (1, 2) bits to the facing (`0x004CF610`); the Rocket arm its
                    // PitchInitial (0x20) or PitchFinal (0x40) bit (`0x00663470`).
                    let extra = match tilt {
                        PoseTilt::FlyNormal { aircraft_pitch, .. }
                            if geometry.transient_tilt || aircraft_pitch != 0.0 =>
                        {
                            None
                        }
                        crate::render::unit_atlas::PoseTilt::FlyNormal { pitch, .. } => {
                            use crate::sim::movement::facing_class::RotationDirection;
                            let roll = match render_pose.fly_bank_direction {
                                Some(RotationDirection::Positive) => 1,
                                Some(RotationDirection::Negative) => 2,
                                None => 0,
                            };
                            Some(u32::from(pitch != 0.0) << 2 | roll)
                        }
                        crate::render::unit_atlas::PoseTilt::Rocket(_) => {
                            rocket_draw_key_bits(entity)
                        }
                        _ => None,
                    };
                    let image =
                        extra.map(|extra| crate::render::voxel_image_cache::VoxelImageKey {
                            cache: crate::render::voxel_image_cache::VoxelCache::Body,
                            sprite: key.clone(),
                            extra,
                        });
                    emit_pose_sprite(
                        platform,
                        renderer,
                        screen,
                        match_state,
                        &frame,
                        rules,
                        process_assets,
                        settings,
                        &geometry,
                        pieces,
                        entity,
                        drawer,
                        image,
                        &key,
                        tilt,
                        body_point,
                        interp_z,
                        body_tint,
                        body_light,
                        draw_state,
                        high_terrain,
                    );
                } else if ground_pose.is_some() || matches!(body, BodyDraw::Turret { .. }) {
                    let (turret_facing, barrel_elevation) = match body {
                        BodyDraw::Turret {
                            turret: _,
                            barrel_elevation: _,
                        } => (render_pose.turret, render_pose.barrel),
                        _ => (render_pose.body, render_pose.barrel),
                    };
                    // Turret unit: emit body, turret, and barrel as separate sprites.
                    let gun_step = crate::render::vxl_raster::voxel_facing_step_u16(turret_facing);
                    let pictures =
                        super::hd_units::turret_pictures(body_picture, model.gun_pictures, |gun| {
                            picture(Some(gun), gun_step, turret_frame)
                        });
                    emit_turret_unit_sprites(
                        pictures,
                        no_shadow,
                        &geometry,
                        &frame,
                        atlas,
                        drawer,
                        model.turret_offset,
                        entity,
                        type_str,
                        body_facing,
                        turret_facing,
                        turret_index,
                        barrel_elevation,
                        hc,
                        center_x,
                        center_y,
                        platform,
                        renderer,
                        screen,
                        match_state,
                        rules,
                        process_assets,
                        settings,
                        interp_z,
                        body_tint,
                        body_light,
                        alpha,
                        draw_state,
                        anim_frame,
                        turret_frame,
                        dock_depth_y_offset,
                        slope_state,
                        shadow_slope,
                        band,
                        ground_pose,
                        pieces,
                        high_terrain,
                        &mut picture_shadow_parts,
                    );
                } else {
                    // A type with indexed gun models shares its bare hull key when
                    // current=-1 suppresses the gun arm; ordinary types use Composite.
                    let key: UnitSpriteKey = UnitSpriteKey {
                        type_id: type_str.into(),
                        turret_index: 0,
                        facing: canonical_unit_facing(body_facing),
                        layer: if object_draws_turret_parts(model_object, 0) {
                            VxlLayer::Body
                        } else {
                            VxlLayer::Composite
                        },
                        frame: anim_frame,
                        slope_type: stable_slope_for_key(slope_state),
                        barrel_pitch: 0,
                    };
                    let image = crate::render::voxel_image_cache::VoxelImageKey::new(
                        crate::render::voxel_image_cache::VoxelCache::Body,
                        key.clone(),
                    );
                    if let Some(VoxelPartDraw {
                        entry,
                        source: texture_source,
                        bit_blit,
                    }) = voxel_part_entry(
                        renderer.unit_frame.poses(),
                        match_state,
                        rules,
                        process_assets,
                        atlas,
                        drawer,
                        Some(image),
                        &key,
                        None,
                    ) {
                        let depth_y: f32 =
                            center_y + entry.offset_y + entry.pixel_size[1] + dock_depth_y_offset;
                        let depth: f32 = body_sort_depth(
                            &match_state.match_presentation,
                            entity,
                            depth_y,
                            interp_z,
                            geometry.lift_correction,
                            high_terrain,
                        );
                        let voxel_adjust = super::foot_depth::unit_z_adjust(
                            &match_state.sim_runtime,
                            Some(&frame),
                            entity,
                            true,
                            Some(geometry.depth_xyz),
                        ) as f32;
                        let ground_shadow = prepare_ground_unit_shadow(
                            renderer.unit_frame.poses(),
                            match_state.match_presentation.voxel_images().flushes(),
                            atlas,
                            entity,
                            type_str,
                            body_facing,
                            shadow_slope,
                            no_shadow,
                            slope_state,
                            band,
                            [(
                                entry,
                                texture_source,
                                [body_point[0] - center_x, body_point[1] - center_y],
                            )],
                        );
                        if matches!(ground_shadow, Some(GroundUnitShadow::UnmaskedFallback)) {
                            emit_unit_shadow_sprite(
                                &match_state.match_presentation,
                                drawer,
                                false,
                                locomotor_shadow_uncached(entity, slope_state, render_pose.angles),
                                GroundUnitShadow::UnmaskedFallback,
                                no_shadow,
                                voxel_adjust,
                                atlas,
                                entity,
                                type_str,
                                body_facing,
                                center_x,
                                center_y,
                                depth,
                                draw_state,
                                shadow_slope,
                                band,
                                pieces,
                            );
                        }
                        let body_center = body_point;
                        let body_depth = body_sort_depth(
                            &match_state.match_presentation,
                            entity,
                            body_center[1]
                                + entry.offset_y
                                + entry.pixel_size[1]
                                + dock_depth_y_offset,
                            interp_z,
                            geometry.lift_correction,
                            high_terrain,
                        );
                        let bounds = composite_draw_bounds([(entry, body_center)]);
                        let (composite_rect, split) =
                            bounds.depth_rect(super::foot_depth::unit_bridge_split(
                                &match_state.sim_runtime,
                                Some(&frame),
                                entity,
                                true,
                                geometry.depth_xyz,
                            ));
                        let z_gradient = voxel_body_z_gradient(entity.category(), bit_blit, split);
                        let body_draw_state = if crate::render::native_z::unit_composite(z_gradient)
                        {
                            unit_body_draw_state(
                                platform,
                                renderer,
                                screen,
                                match_state,
                                settings,
                                entity,
                                draw_state,
                                bounds,
                            )
                        } else {
                            draw_state
                        };
                        let sprite = SpriteInstance {
                            position: [
                                body_center[0] + entry.offset_x,
                                body_center[1] + entry.offset_y,
                            ],
                            size: entry.pixel_size,
                            uv_origin: entry.uv_origin,
                            uv_size: entry.uv_size,
                            depth: body_depth,
                            tint: body_tint,
                            palette_light: body_light,
                            alpha,
                            draw_state: body_draw_state,
                            z_adjust: voxel_adjust,
                            z_gradient,
                            zshape_origin: composite_rect,
                            ..Default::default()
                        };
                        // VERA-only: HD art's picture of a level body draws in
                        // the voxel image's place.
                        match body_picture {
                            Some(picture) => {
                                super::hd_units::push_picture(picture, sprite, body_center, pieces);
                                picture_shadow_parts.push(
                                    texture_source,
                                    entry,
                                    sprite.position,
                                    [center_x, center_y],
                                );
                            }
                            None => push_unit_sprite(texture_source, sprite, pieces),
                        }
                        if let Some(
                            shadow @ (GroundUnitShadow::Retained | GroundUnitShadow::PoseMasked(_)),
                        ) = ground_shadow
                        {
                            emit_unit_shadow_sprite(
                                &match_state.match_presentation,
                                drawer,
                                false,
                                locomotor_shadow_uncached(entity, slope_state, render_pose.angles),
                                shadow,
                                no_shadow,
                                voxel_adjust,
                                atlas,
                                entity,
                                type_str,
                                body_facing,
                                center_x,
                                center_y,
                                depth,
                                draw_state,
                                shadow_slope,
                                band,
                                pieces,
                            );
                        }
                    }
                }

                // A declared model draws its own shadow (`model_units`).
                if declared_model.is_none() && pieces.len() > body_pieces_start {
                    emit_lifted_unit_shadow(
                        renderer.unit_frame.poses(),
                        match_state,
                        rules,
                        atlas,
                        drawer,
                        entity,
                        type_str,
                        [center_x, center_y],
                        &geometry,
                        slope_state,
                        no_shadow,
                        draw_state,
                        band,
                        pieces,
                        high_terrain,
                        picture_shadow_parts,
                    );
                }

                Some(DrawnBody {
                    render_pose,
                    sample: geometry.sample,
                    body_point,
                    committed_body_point: [
                        entity.pose.screen[0],
                        entity.pose.screen[1] - entity.pose.visual_lift
                            + geometry.committed_body_offset_y,
                    ],
                    band,
                    light_at,
                })
            };
            pieces.clear();
            cargo_pieces.clear();
            let Some(drawn) = draw(entity, None, &mut pieces) else {
                return;
            };
            let render_pose = drawn.render_pose;
            // `AircraftClass::Draw_It @ 0x004144B0` draws a Carryall's first
            // passenger (vt+0x114) at its body point before its own shadow
            // and body (`0x0041461D..0x00414653`).
            if let Some(cargo) = entity
                .details()
                .drawn_cargo
                .and_then(|cargo| frame.object(cargo))
            {
                let carried = CarriedDraw {
                    point: drawn.body_point,
                    band: drawn.band,
                    light_at: drawn.light_at,
                };
                if draw(cargo, Some(carried), &mut cargo_pieces).is_none() {
                    cargo_pieces.clear();
                    // An SHP cargo: DrawIt's SHP arm (vt+0x558, `0x0073D38F`)
                    // at the same point.
                    if let Some(shp) = shp_cargo {
                        shp(
                            super::shp::ShpDraw::Carried {
                                carrier: drawn.body_point,
                                light_at: drawn.light_at,
                                pieces: &mut cargo_pieces,
                            },
                            cargo,
                        );
                    }
                }
            }

            if !(pieces.is_empty() && cargo_pieces.is_empty()) {
                let parent = display_order.object_draw(
                    entity.stable_id(),
                    crate::render::tactical_draw_plan::SpriteEncoding::Voxel,
                );
                if let Some(parent) = parent {
                    if let Some(sample) = drawn.sample
                        && pieces.iter().any(|p| {
                            let instance = &p.instance;
                            in_view(
                                instance.position[0],
                                instance.position[1],
                                instance.size[0],
                                instance.size[1],
                                admission.corner[0],
                                admission.corner[1],
                                admission.size[0],
                                admission.size[1],
                                0.0,
                            )
                        })
                    {
                        match_state
                            .match_presentation
                            .effects()
                            .unit_motion()
                            .drawn(entity.stable_id(), sample);
                    }
                    // Opt-in app measurement of an actually admitted draw-plan object.
                    match_state.match_diagnostics.record_actor_draw(
                        entity.stable_id(),
                        frame.traced.as_ref(),
                        sim.session().binary_frame(),
                        drawn.body_point,
                        drawn.committed_body_point,
                        render_pose.body,
                        None,
                    );
                    let planned =
                        objects.object(parent, cargo_pieces.drain(..).chain(pieces.drain(..)));
                    if let Some(rules) = rules {
                        planned.tail_draws =
                            crate::app::presentation::target_lines::target_laser_draws(
                                Some(match_state.match_presentation.effects().unit_motion()),
                                entity,
                                sim,
                                rules,
                                || match_state.match_presentation.surface_palette(),
                                surface_view,
                            );
                    }
                }
            }
        },
    )
}

/// The pixels a carried Unit's body is drawn below the point its Carryall
/// gives it (`UnitClass::DrawIt`, `0x0073CF16`), and its SHP shadow above
/// its body point, back at the given point (`0x0073C753`, `0x00706481`,
/// `0x00706559`; Ares `UnitClass_DrawSHP_DrawShadowEarlier`, Ares.dll
/// `10047F6D`).
pub(crate) const CARRIED_DROP_PIXELS: f32 = 14.0;

/// Where `UnitClass::DrawIt @ 0x0073CEC0` draws a Unit its Carryall draws at
/// `carrier`, the Carryall's body point (`AircraftClass::Draw_It`,
/// `0x0041463A..0x00414653`): less the Unit's own lift (`+0x6B4`), and
/// [`CARRIED_DROP_PIXELS`] lower while IsOnCarryall (`+0x424`) is set
/// (`0x0073CEF3..0x0073CF19`). Its voxel (vt+0x554) and SHP (vt+0x558)
/// draws both take this point.
pub(crate) fn carried_body_point(
    carrier: [f32; 2],
    cargo: &crate::app::presentation::frame::ObjectRecord,
) -> [f32; 2] {
    let drop = if cargo.on_carryall {
        CARRIED_DROP_PIXELS
    } else {
        0.0
    };
    [
        carrier[0],
        carrier[1] - f32::from(cargo.ion_blast_lift_pixels()) + drop,
    ]
}

/// A carried cargo's admission: it is in limbo inside its Carryall, whose
/// Display member the tactical admission already passed, so only its own
/// DrawState applies.
pub(crate) fn carried_admission(
    cargo: &crate::app::presentation::frame::ObjectRecord,
    binary_frame: u32,
    remap_row: u32,
    observer: crate::render::draw_state::ObserverDrawContext,
) -> Option<crate::render::draw_state::DrawDecision> {
    Some(DrawState::for_entity(
        cargo,
        binary_frame,
        remap_row,
        observer,
    ))
    .filter(|decision| decision.visible)
}

/// Where a Carryall draws its cargo ([`unit_visitor`]): its own body point
/// and Display band, and the point it is lit at.
#[derive(Debug, Clone, Copy)]
struct CarriedDraw {
    point: [f32; 2],
    band: EntityDrawBand,
    light_at: Option<crate::sim::components::DriveCoord>,
}

/// What one object's draw leaves for its Display member's tail and for the
/// cargo it carries.
struct DrawnBody {
    render_pose: crate::app::presentation::render_pose::RenderPose,
    sample: Option<UnitSample>,
    /// The body point after the Fly Draw_Point ([`aircraft_body_offset_y`]).
    body_point: [f32; 2],
    committed_body_point: [f32; 2],
    band: EntityDrawBand,
    /// The point its light was read at ([`voxel_body_light`]); `None` at
    /// its own points.
    light_at: Option<crate::sim::components::DriveCoord>,
}

/// What a voxel model's draw reads by the model's name, asked once per draw
/// ([`unit_visitor`]): its [`body_frame_count`] and its art's
/// `TurretOffset=`.
#[derive(Clone, Copy)]
struct ModelFacts {
    body_frames: u32,
    turret_offset: [i32; 3],
    /// HD art's pictures of its body, and of its turret and barrel
    /// (`hd_units`).
    body_pictures: Option<usize>,
    gun_pictures: super::hd_units::GunPictures,
}

/// How an object's body is drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
enum BodyDraw {
    /// A body at its locomotor arm's pose, on the per-frame pose page.
    Pose(crate::render::unit_atlas::PoseTilt),
    /// Body, turret and barrel sprites: the turret facing (`+0x3A0`) and the
    /// barrel elevation (`+0x370`), sampled at one frame.
    Turret { turret: u16, barrel_elevation: u16 },
    /// One composite atlas sprite.
    Composite,
}

/// Unit DrawVoxelBody73B4DA..73B50E and `AircraftClass::Draw_It`
/// (`0x004145B0..0x004145DB`) divide the persistent Foot+538 counter by the
/// selected model's main HVA frame count. The object's original model may
/// have a different count (SCHP has two frames, deployed SCHD has one). When
/// that signed remainder is zero, a Unit's turret takes Techno+148 modulo its
/// own HVA count; an aircraft draws its main voxel alone. Negative remainders
/// retain their bits in the atlas key; invalid frame indices have no sprite.
/// Native vectors: tools/spatial_oracle/unit_simple_deploy.json draw_frames
/// and aircraft_draw_frames. Aircraft also includes this remainder in its
/// shadow cache key (414728); its shadow uses HVA frame0 and ShadowIndex
/// separately.
#[cfg(test)]
fn unit_animation_frames(
    entity: &crate::app::presentation::frame::ObjectRecord,
    model: &str,
    turret_index: i32,
    frame_counts: &VoxelFrameCounts,
) -> (u32, u32) {
    animation_frames_of(
        entity,
        model,
        body_frame_count(model, frame_counts),
        turret_index,
        frame_counts,
    )
}

/// The voxel frame counts of the models the unit atlas holds.
type VoxelFrameCounts = std::collections::BTreeMap<(smol_str::SmolStr, VxlLayer, i32), u32>;

/// `model`'s main HVA frame count, which [`animation_frames_of`] divides by.
fn body_frame_count(model: &str, frame_counts: &VoxelFrameCounts) -> u32 {
    let model = smol_str::SmolStr::new(model);
    frame_counts
        .get(&(model.clone(), VxlLayer::Body, 0))
        .or_else(|| frame_counts.get(&(model, VxlLayer::Composite, 0)))
        .copied()
        .unwrap_or(1)
        .max(1)
}

/// Calculate the body and turret frames with `model`'s [`body_frame_count`] in hand.
fn animation_frames_of(
    entity: &crate::app::presentation::frame::ObjectRecord,
    model: &str,
    frames: u32,
    turret_index: i32,
    frame_counts: &VoxelFrameCounts,
) -> (u32, u32) {
    animation_frames_with(entity, frames, || {
        frame_counts
            .get(&(
                smol_str::SmolStr::new(model),
                VxlLayer::Turret,
                turret_index,
            ))
            .copied()
    })
}

/// Calculate animation frames from a body frame count and the turret's,
/// asked only when the turret takes its own frame: the voxel atlas's HVA
/// counts, or a declared model's clip frames (`model_units::model_frames`).
pub(super) fn animation_frames_with(
    entity: &crate::app::presentation::frame::ObjectRecord,
    frames: u32,
    turret_frames: impl FnOnce() -> Option<u32>,
) -> (u32, u32) {
    let body = ((entity.body_frame_counter.get() as i32) % frames as i32) as u32;
    let turret = if body != 0 || entity.turret_anim_frame.frame() == 0 {
        body
    } else {
        turret_frames()
            .filter(|&frames| frames > 1)
            .map_or(0, |frames| {
                (entity.turret_anim_frame.frame() % frames as i32) as u32
            })
    };
    (body, turret)
}

/// The record of the type whose `NoSpawnAlt=` picks a `%sWO` draw: the
/// module-image override when it has one, else the unit's own type. The pair
/// is named from that type's voxel image, so its flag — not the donor's the
/// stripped name ends at — decides the HD picture and the declared-model
/// lookups (`hd_units::body_image_for`, `model_units::declared_model_of`).
fn drawn_base_object<'r>(
    entity: &crate::app::presentation::frame::ObjectRecord,
    interner: &crate::sim::intern::StringInterner,
    rules: Option<&'r crate::rules::ruleset::RuleSet>,
) -> Option<&'r crate::rules::object_type::ObjectType> {
    let rules = rules?;
    interner.object_type(entity.module_image().unwrap_or(entity.type_ref()), rules)
}

/// The ordinary Unit/Aircraft model, before Ares' WaterImage draw hook.
/// DrawIt uses this choice for its SHP/VXL dispatch.
///
/// `UnitClass::DrawVoxelBody` selects a deployed unit's `UnloadingClass=`
/// after its disguise arm (`0x0073B4BC..0x0073B4D8`): Unit+0x6E0 therefore
/// overrides disguise. The selected model owns the turret split below.
/// See `tools/spatial_oracle/unit_simple_deploy.md`.
///
/// Otherwise disguise precedes `NoSpawnAlt`, selected from the current
/// docked slot count at draw time. The serialized override remains solely
/// the miner dock sub-FSM's UnloadingClass (HORV/CMON) hint.
pub fn drawn_model_id<'a>(
    entity: &'a crate::app::presentation::frame::ObjectRecord,
    interner: &'a crate::sim::intern::StringInterner,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    binary_frame: u32,
    observer: crate::render::draw_state::ObserverDrawContext,
) -> Cow<'a, str> {
    // VERA: a module's `ImageOverride` draws the object as another type of
    // its category, which then stands for its own in every arm below.
    let drawn = entity.module_image().unwrap_or(entity.type_ref());
    let base_type = interner.resolve(drawn);
    let object = drawn_base_object(entity, interner, rules);
    if entity.category() == EntityCategory::Unit
        && entity.is_fully_deployed()
        && let Some(unloading_type) = object.and_then(|object| object.unloading_class.as_deref())
    {
        return Cow::Borrowed(unloading_type);
    }
    let no_spawn_alt = object.is_some_and(crate::rules::object_type::ObjectType::no_spawn_alt);
    if let Some(disguise_type) = entity
        .details()
        .disguise
        .as_ref()
        .filter(|_| DrawState::draws_disguise(entity, binary_frame, observer))
        .and_then(|disguise| disguise.type_id())
    {
        Cow::Borrowed(interner.resolve(disguise_type))
    } else if let Some(no_spawn_alt_type) = no_spawn_alt_type_id(
        object,
        rules,
        entity
            .details()
            .spawn_manager
            .map(|manager| manager.count_docked_spawns()),
    ) {
        no_spawn_alt_type
    } else if let Some(display_override) = (!no_spawn_alt)
        .then_some(entity.details().display_type_override)
        .flatten()
    {
        Cow::Borrowed(interner.resolve(display_override))
    } else {
        Cow::Borrowed(base_type)
    }
}

/// One Unit or Aircraft body's voxel model and how it is drawn this frame.
/// `UnitClass::DrawIt @ 0x0073CEC0` suppresses the body during either
/// deployment transition (`0x0073CF46` / `0x0073CF54` read Unit+0x6E1 /
/// +0x6E2); the owned deploy animation draws separately. See
/// `tools/spatial_oracle/unit_simple_deploy.md`.
fn unit_body_draw<'a>(
    entity: &'a crate::app::presentation::frame::ObjectRecord,
    interner: &'a crate::sim::intern::StringInterner,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    band: EntityDrawBand,
    binary_frame: u32,
    observer: crate::render::draw_state::ObserverDrawContext,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Option<(Cow<'a, str>, BodyDraw)> {
    if entity.category() == EntityCategory::Unit && entity.unit_deploying() {
        return None;
    }
    let model = drawn_model_id(entity, interner, rules, binary_frame, observer);
    if !super::helpers::drawn_type_uses_voxel(entity, &model, interner, rules) {
        return None;
    }
    // DrawIt73D317 dispatches before Ares' WaterType hook73B4A0.
    let model = water_image_type(entity, interner, rules, cells).map_or(model, Cow::Borrowed);
    let model_object = drawn_model_object(entity, &model, interner, rules);
    let tilt_crash_jumpjet = model_object.is_some_and(|object| object.tilt_crash_jumpjet);
    // A RESIDUAL remains when actual and drawn types have different
    // TurretCount or IsGattling modes. The helper selects the drawn type's
    // mode. Native70DC60/717880 keeps actual-type
    // admission, then reads the selected model's base/indexed slots. Such
    // custom combinations can draw the wrong gun or omit it. The ordinary
    // base pair serves the zero-count ROBO/MTNK water path.
    let turret_parts = object_draws_turret_parts(model_object, entity.current_turret_index());
    let body = body_draw(entity, band, tilt_crash_jumpjet, turret_parts);
    Some((model, body))
}

/// Ares UnitClass_DrawVXL_WaterType100481E0 in Ext/Techno/Hooks.Art.cpp
/// calls GetUnitType10045340. Its hook73B4A0 replaces the original type
/// selection and resumes73B4DA.
/// WaterImage wins over deployed UnloadingClass and observer disguise. The
/// miner's temporary Type swap73D29C..73D2C4 precedes this lookup. The live
/// object's OnBridge and GetCell5F6960 decide admission, independently of Z
/// or locomotor. The ordinary model already decided SHP/VXL dispatch. The
/// SHP draw's hooks call the same function (`shp::ShpUnitLayout`).
pub(super) fn water_image_type<'a>(
    entity: &crate::app::presentation::frame::ObjectRecord,
    interner: &crate::sim::intern::StringInterner,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Option<&'a str> {
    let rules = rules.filter(|rules| rules.ares())?;
    if entity.category() != EntityCategory::Unit || entity.on_bridge() {
        return None;
    }
    let type_ref = entity
        .details()
        .display_type_override
        .unwrap_or(entity.type_ref());
    let object = interner.object_type_in_category(
        type_ref,
        crate::rules::object_type::ObjectCategory::Vehicle,
        rules,
    )?;
    let image = object.water_image()?;
    let cells = cells?;
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
    (cells.land_type(cells.lookup_world(x, y))
        == crate::rules::terrain_rules::LandType::Water.as_index() as i32)
        .then_some(image)
}

/// Resolve a selected model through the object's bound handle when it is
/// its own type, and through its name otherwise. Both answer as
/// `rules.object(model)` would.
pub(super) fn drawn_model_object<'r>(
    entity: &crate::app::presentation::frame::ObjectRecord,
    model: &str,
    interner: &crate::sim::intern::StringInterner,
    rules: Option<&'r crate::rules::ruleset::RuleSet>,
) -> Option<&'r crate::rules::object_type::ObjectType> {
    let rules = rules?;
    if model == interner.resolve(entity.type_ref()) {
        interner.object_type(entity.type_ref(), rules)
    } else {
        rules.object(model)
    }
}

/// The locomotor pose is decided before the turret split. `tilt_crash_jumpjet` is
/// the drawn model's `TiltCrashJumpjet=` and `turret_parts` its
/// [`draws_turret_parts`]: the split follows the model being drawn, as
/// `UnitClass::DrawVoxelBody` tests its draw type (`0x0073B7A3`), not the
/// object's own `+0x3A0`. A War Miner unloading as HORV has a turret facing
/// and draws none, and every Fly keeps its Secondary facing in
/// `barrel_facing` and draws no turret.
///
/// RESIDUAL: the turret arm reads `+0x3A0` on every unit; VERA keeps it only
/// for a unit whose own type has a turret, so one without draws its model's
/// turret at the hull's facing. Trigger: a `Turret=no` unit drawn as a
/// `Turret=yes` model, by `UnloadingClass=` or disguise. The stock miner
/// conversions in the Hills/Battle regression do not trigger it; other
/// disguise and layered-rule combinations remain unverified.
fn body_draw(
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    tilt_crash_jumpjet: bool,
    turret_parts: bool,
) -> BodyDraw {
    if let Some(tilt) = body_pose(entity, band, tilt_crash_jumpjet) {
        return BodyDraw::Pose(tilt);
    }
    if !turret_parts {
        return BodyDraw::Composite;
    }
    BodyDraw::Turret {
        // The pose's turret and barrel, read at the committed frame.
        turret: entity.pose.turret,
        barrel_elevation: entity.pose.barrel,
    }
}

/// The locomotor Draw_Matrix arm that poses this body, if any. Fly
/// Draw_Matrix tilts a crashing body by its roll and pitch
/// (`TechnoClass+0x328`/`+0x32C`) while it is airborne (`0x004CF6A3`): every
/// airborne Fly body is in the Top band (`In_Which_Layer @ 0x004CFCF0`).
/// Jumpjet Draw_Matrix tilts a `TiltCrashJumpjet=` type whenever either angle
/// passes its gate (`0x0054DCDA..0x0054DD13`), crashing or not. Rocket
/// Draw_Matrix (`0x00663470`) pitches the body whenever CurrentPitch is not
/// zero; at zero it is the plain facing matrix. The Kratos aircraft-attitude
/// pitch also keeps the crashing Fly pose when no `RockingState` exists.
fn body_pose(
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    tilt_crash_jumpjet: bool,
) -> Option<crate::render::unit_atlas::PoseTilt> {
    // The pose's rocking angles and rocket pitch.
    let angles = entity.pose.angles;
    let pitch = entity.pose.rocket_pitch;
    body_pose_with_angles(entity, band, tilt_crash_jumpjet, angles, pitch, None, None)
}

/// Normal `FlyLocomotionClass::Draw_Matrix @ 0x004CF610`: its non-crash arm
/// exits unless native `current speed > PitchSpeed`, then applies the existing
/// SecondaryFacing yaw, optional type PitchAngle, and RollAngle selected by
/// the FacingClass timer/direction helpers. Compare the two retained binary64
/// values directly, including the strict boundary at PitchSpeed.
fn normal_fly_pose(
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    object: &crate::rules::object_type::ObjectType,
    bank_direction: Option<crate::sim::movement::facing_class::RotationDirection>,
) -> Option<crate::render::unit_atlas::PoseTilt> {
    use crate::render::unit_atlas::PoseTilt;
    if band == EntityDrawBand::Ground || entity.crashing {
        return None;
    }
    let Motion::Fly { speed, .. } = entity.details().motion? else {
        return None;
    };
    let speed = f64::from_bits(speed.bits());
    let pitching = speed > object.fly_pitch_speed();
    let pitch = if pitching {
        object.fly_pitch_angle_radians()
    } else {
        0.0
    };
    let roll = if pitching {
        match bank_direction {
            Some(crate::sim::movement::facing_class::RotationDirection::Positive) => {
                object.fly_roll_angle_f32()
            }
            Some(crate::sim::movement::facing_class::RotationDirection::Negative) => {
                -object.fly_roll_angle_f32()
            }
            None => 0.0,
        }
    } else {
        0.0
    };
    let aircraft_pitch = entity.pose.aircraft_pitch;
    (pitch != 0.0 || roll != 0.0 || aircraft_pitch != 0.0).then_some(PoseTilt::FlyNormal {
        pitch,
        roll,
        aircraft_pitch,
    })
}

fn body_pose_with_angles(
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    tilt_crash_jumpjet: bool,
    angles: [f32; 2],
    pitch: f32,
    object_type: Option<&crate::rules::object_type::ObjectType>,
    bank_direction: Option<crate::sim::movement::facing_class::RotationDirection>,
) -> Option<crate::render::unit_atlas::PoseTilt> {
    use crate::render::unit_atlas::PoseTilt;
    use crate::rules::locomotor_type::LocomotorKind;
    // Normal Fly Draw_Matrix has its own airborne/speed gate and does not
    // depend on RockingState (native `Draw_Matrix @ 0x004CF610`).
    if let Some(object_type) = object_type
        && let Some(tilt) = normal_fly_pose(entity, band, object_type, bank_direction)
    {
        return Some(tilt);
    }
    let locomotor = entity.locomotor?;
    if matches!(entity.details().motion, Some(Motion::Rocket { .. })) {
        return (pitch != 0.0).then_some(PoseTilt::Rocket(pitch));
    }
    let rocking = entity.rocking.is_some();
    match locomotor {
        LocomotorKind::Fly
            if entity.crashing
                && band != EntityDrawBand::Ground
                && (rocking || entity.pose.aircraft_pitch != 0.0) =>
        {
            Some(PoseTilt::Fly {
                angles,
                aircraft_pitch: entity.pose.aircraft_pitch,
            })
        }
        LocomotorKind::Jumpjet
            if tilt_crash_jumpjet && crate::map::voxel_pose::voxel_tilt_applies(angles) =>
        {
            Some(PoseTilt::Jumpjet(angles))
        }
        _ => None,
    }
}

/// Drive4AFFB0..4AFFE8 / Ship69F6C0..69F6F8 key dynamic draws for an unsettled slope or either
/// qualifying angle. Hover's rocking arm (`0x00513F53..0x00513F7F`, keyed -1
/// at `0x005140A2`) is that dynamic matrix without a slope: it multiplies the
/// lift by `LocomotionClass::Draw_Matrix @ 0x0055A730`'s facing matrix and
/// then by the shifted, rolled and pitched frame (`0x00514262`,
/// `0x00514270`). The shared owner's extra identity-slope product is exact,
/// so a rocking Hover draws through it at the slope 0
/// [`unit_render_slope_state`] gives it, gun parts included.
/// Model loading stays with UnitModel; no ART boolean is
/// used as evidence that a VXL loaded. Read-only: no RNG/timer/detach writes.
fn ground_pose_with_angles(
    entity: &crate::app::presentation::frame::ObjectRecord,
    slope: UnitRenderSlopeState,
    binary_frame: u32,
    angles: [f32; 2],
) -> Option<crate::render::vxl_raster::GroundPose> {
    use crate::rules::locomotor_type::LocomotorKind;
    let kind = entity.locomotor?;
    if !matches!(
        kind,
        LocomotorKind::Drive | LocomotorKind::Ship | LocomotorKind::Hover | LocomotorKind::Tunnel
    ) {
        return None;
    }
    // `TunnelLocomotionClass::Draw_Matrix` (`0x00729B40`) tilts the body about
    // Y by the dig timer's progress: DiggingIn forward to +pi/2, DugIn held
    // there, PreDigOut at -pi/2 and DiggingOut/DugOut back toward level (see
    // `TunnelRuntime::draw_tilt`). That arm rotates the facing matrix by Y
    // alone (`0x00729E02..0x00729E16`): it reads no cell slope, has no roll
    // and, unlike Drive/Ship, adds no support offsets, so the body pivots at
    // its own origin and sinks instead of staying on top of the ground. Idle
    // answers `None`, which draws the settled atlas shape (see the slope
    // residual in `unit_render_slope_state`).
    let (angles, tunnel_tilt) = if kind == LocomotorKind::Tunnel {
        ([0.0, 0.0], Some(entity.tunnel()?.draw_tilt(binary_frame)?))
    } else {
        (angles, None)
    };
    (tunnel_tilt.is_some()
        || matches!(slope, UnitRenderSlopeState::Transition { .. })
        || crate::map::voxel_pose::voxel_tilt_applies(angles))
    .then_some(crate::render::vxl_raster::GroundPose {
        angles,
        tunnel_tilt,
        body_facing: crate::render::vxl_raster::voxel_facing_step_u16(entity.primary_facing) * 8,
        slope_blend: slope_blend_for_render_state(slope),
        turret_offset: [0; 3],
    })
}

/// The Rocket Draw_Matrix key bits of this rocket's pitch (`0x00663470`),
/// from its owner type's block.
fn rocket_draw_key_bits(entity: &crate::app::presentation::frame::ObjectRecord) -> Option<u32> {
    match entity.details().motion? {
        Motion::Rocket { key_bits } => key_bits,
        _ => None,
    }
}

/// One posed body drawn on this frame's pose page. It joins its display
/// layer in emission order like an atlas body. The concrete Unit and Aircraft
/// callers emit their shadow separately in native order.
///
/// The Fly normal arm (`0x004CF610`) and the Rocket arm at a stored pitch
/// (`0x00663470`) key their image; every other pose keys -1 and renders each
/// draw. VERA renders the keyed one each frame too, in the style its record
/// holds.
fn emit_pose_sprite(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    frame: &crate::app::presentation::frame::PresentationFrame,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    settings: &RetailOptionsProfile,
    geometry: &VehicleGeometry,
    pieces: &mut Vec<ObjectPieceInstance>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    drawer: VoxelDrawer,
    image: Option<crate::render::voxel_image_cache::VoxelImageKey>,
    key: &UnitSpriteKey,
    tilt: crate::render::unit_atlas::PoseTilt,
    [center_x, center_y]: [f32; 2],
    z: u8,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    draw_state: DrawState,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) {
    use crate::render::unit_pose_cache::LivePage;
    let Some(live) = DepthTestedImages::of(renderer.unit_frame.poses(), rules, process_assets)
    else {
        return;
    };
    let mut images = match_state.match_presentation.voxel_images_mut();
    let image = image.filter(|_| !drawer.disable_voxel_cache);
    let stored = image.as_ref().and_then(|image| images.hit(image));
    let depth_tested = stored.map_or_else(
        || images.part_style(drawer.use_buffer),
        |stored| stored.depth_tested,
    );
    let Some(clean) = renderer.unit_frame.poses().borrow_mut().render(
        live.assets,
        rules,
        key,
        tilt,
        depth_tested,
    ) else {
        return;
    };
    let size = clean.native_size();
    let stale = match (image, stored) {
        (_, Some(stored)) => stored.stale,
        // The atlas's composite stands for the keyed image's size.
        (Some(image), None) => {
            let bytes = atlas_pool_bytes(&match_state.match_presentation, key);
            images
                .draw(
                    image,
                    drawer.use_buffer,
                    0,
                    size,
                    |render, depth| match live.render_live(
                        render,
                        depth,
                        key,
                        Some(tilt),
                        LivePage::Retained,
                    ) {
                        Some((stale, bytes)) => (Some(stale), bytes),
                        None => (None, bytes),
                    },
                )
                .stale
        }
        (None, None) => {
            let render = images.render_part(drawer.use_buffer, size);
            live.render_live(render, images.depth_map(), key, Some(tilt), LivePage::Frame)
                .map(|(stale, _)| stale)
        }
    };
    drop(images);
    let entry = stale.unwrap_or(clean);
    let depth_y = center_y + entry.offset_y + entry.pixel_size[1];
    let depth = body_sort_depth(
        &match_state.match_presentation,
        entity,
        depth_y,
        z,
        geometry.lift_correction,
        high_terrain,
    );
    let voxel_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        Some(frame),
        entity,
        true,
        Some(geometry.depth_xyz),
    ) as f32;
    let bounds = composite_draw_bounds([(entry, [center_x, center_y])]);
    let (composite_rect, split) = bounds.depth_rect(super::foot_depth::unit_bridge_split(
        match_state.sim_runtime,
        Some(frame),
        entity,
        true,
        geometry.depth_xyz,
    ));
    let z_gradient = voxel_body_z_gradient(entity.category(), stored.is_none(), split);
    let body_draw_state = if crate::render::native_z::unit_composite(z_gradient) {
        unit_body_draw_state(
            platform,
            renderer,
            screen,
            match_state,
            settings,
            entity,
            draw_state,
            bounds,
        )
    } else {
        draw_state
    };
    pieces.push(ObjectPieceInstance {
        target: ObjectTexture::UnitPosePage(entry.page),
        render_z: RenderZPolicy::ReadOnly,
        instance: SpriteInstance {
            position: [center_x + entry.offset_x, center_y + entry.offset_y],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            source_palette: 0,
            depth,
            tint,
            palette_light,
            alpha: 1.0,
            draw_state: body_draw_state,
            z_adjust: voxel_adjust,
            z_gradient,
            zshape_origin: composite_rect,
        },
    });
}

fn atlas_pool_bytes(presentation: &MatchPresentationState, key: &UnitSpriteKey) -> u32 {
    presentation
        .atlases()
        .unit_atlas()
        .and_then(|atlas| atlas.pool_bytes(key))
        .unwrap_or(0)
}

/// Compute the screen-space offset for a turret pivot point from art.ini TurretOffset.
///
/// Delegates to the voxel renderer, which walks the offset through the same
/// camera/slope/body-facing chain the hull was drawn with. That matters on ramps:
/// the pivot is a point on the tilted hull, so it has to rise and fall with it
/// rather than being nudged by a fixed screen-space vector.
fn turret_screen_offset(
    turret_offset: [i32; 3],
    body_facing: u8,
    slope_state: UnitRenderSlopeState,
) -> (f32, f32) {
    crate::render::vxl_raster::turret_pivot_screen_offset_for_slope_state(
        turret_offset,
        body_facing,
        stable_slope_for_key(slope_state),
        slope_blend_for_render_state(slope_state),
        crate::render::vxl_raster::VxlRenderParams::default().scale,
    )
}

/// Whether Drive/Ship `Draw_Matrix` gives `UnitClass::DrawVoxelBody` a turret
/// image key. Its keyed arm needs a finished slope transition and both body
/// tilt angles (`TechnoClass+0x328`, `+0x32C`) under 0.005
/// (`0x004AFFB0..0x004AFFE8`, `[0x007E44E8]`): the binary32 gate
/// [`voxel_tilt_applies`](crate::map::voxel_pose::voxel_tilt_applies) owns,
/// which [`ground_pose_with_angles`] reads too. Otherwise it keys -1
/// (`0x004B0187`), and the turret and barrel draw uncached (`0x0073B74C`,
/// `0x007067EF`). Hover's keys by the angles alone (`0x00513F53..0x00513F7F`,
/// -1 at `0x005140A2`).
fn turret_images_cached(
    entity: &crate::app::presentation::frame::ObjectRecord,
    slope_state: UnitRenderSlopeState,
) -> bool {
    matches!(slope_state, UnitRenderSlopeState::Stable(_))
        && !(entity.rocking.is_some()
            && crate::map::voxel_pose::voxel_tilt_applies(entity.pose.angles))
}

/// Return the native local draw order for a Unit's independently rendered
/// turret and barrel pieces.
///
/// gamemd-derived: active YR `UnitClass__DrawVoxelBody @ 0x0073B470`, selector
/// instructions `0x0073BC5B..0x0073BDAB`. Building draw43DA80 uses the same
/// rounded-quadrant order (tools/voxel_oracle/building_barrel.json).
pub(super) fn native_turret_barrel_order<T>(turret_facing: u16, turret: T, barrel: T) -> [T; 2] {
    let facing_high = (turret_facing >> 8) as u8;
    if (NATIVE_TURRET_FIRST_START..NATIVE_TURRET_FIRST_END_EXCLUSIVE).contains(&facing_high) {
        [turret, barrel]
    } else {
        [barrel, turret]
    }
}

/// Look up a unit sprite from the atlas with cascading fallbacks, returning
/// the key found; each lookup draws its picture on first use:
/// 1. Try the exact key (slope + frame).
/// 2. Fall back to frame 0 if the requested frame doesn't exist (mismatched HVA counts).
/// 3. Fall back to slope_type=0 if the model draws no tilted sprite, such as
///    a type admitted as an aircraft, which draws on flat ground only.
/// 4. Fall back to a level barrel if the model draws no pitched one.
fn atlas_get_with_frame_fallback<'k>(
    atlas: &crate::render::unit_atlas::UnitAtlas,
    key: &'k UnitSpriteKey,
) -> Option<(Cow<'k, UnitSpriteKey>, UnitSpriteEntry)> {
    if let Some(entry) = atlas.get(key) {
        return Some((Cow::Borrowed(key), entry));
    }
    let found = |key: UnitSpriteKey| atlas.get(&key).map(|entry| (Cow::Owned(key), entry));
    let mut candidates = Vec::new();
    if key.frame > 0 {
        candidates.push(UnitSpriteKey {
            frame: 0,
            ..key.clone()
        });
    }
    if key.slope_type != 0 {
        candidates.push(UnitSpriteKey {
            slope_type: 0,
            ..key.clone()
        });
        if key.frame > 0 {
            candidates.push(UnitSpriteKey {
                slope_type: 0,
                frame: 0,
                ..key.clone()
            });
        }
    }
    if let Some(entry) = candidates.into_iter().find_map(found) {
        return Some(entry);
    }
    // The level barrel, through the same chain.
    if key.barrel_pitch != 0 {
        let level = UnitSpriteKey {
            barrel_pitch: 0,
            ..key.clone()
        };
        return atlas_get_with_frame_fallback(atlas, &level)
            .map(|(key, entry)| (Cow::Owned(key.into_owned()), entry));
    }
    None
}

fn stable_slope_for_key(slope_state: UnitRenderSlopeState) -> u8 {
    match slope_state {
        UnitRenderSlopeState::Stable(slope) => slope,
        UnitRenderSlopeState::Transition { to_slope, .. } => to_slope,
    }
}

fn slope_blend_for_render_state(
    slope_state: UnitRenderSlopeState,
) -> Option<crate::map::voxel_pose::VxlSlopeBlend> {
    match slope_state {
        UnitRenderSlopeState::Stable(_) => None,
        UnitRenderSlopeState::Transition {
            from_slope,
            to_slope,
            phase_num,
            phase_den,
        } => Some(crate::map::voxel_pose::VxlSlopeBlend {
            from_slope,
            to_slope,
            phase_num,
            phase_den,
        }),
    }
}

/// One Unit part: rendered at its ground pose (`Draw_Matrix` key -1, so
/// uncached), else the stable image through its cache record `image`.
fn voxel_part_entry(
    vxl_pose_frame_cache: &std::cell::RefCell<VxlPoseFrameCache>,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    image: Option<crate::render::voxel_image_cache::VoxelImageKey>,
    key: &UnitSpriteKey,
    ground_pose: Option<crate::render::vxl_raster::GroundPose>,
) -> Option<VoxelPartDraw> {
    let mut images = match_state.match_presentation.voxel_images_mut();
    if let Some(pose) = ground_pose {
        let live = DepthTestedImages::of(vxl_pose_frame_cache, rules, process_assets)?;
        let tilt = crate::render::unit_atlas::PoseTilt::Ground(pose);
        let clean = vxl_pose_frame_cache.borrow_mut().render(
            live.assets,
            rules,
            key,
            tilt,
            images.part_style(drawer.use_buffer),
        )?;
        let render = images.render_part(drawer.use_buffer, clean.native_size());
        let entry = live
            .render_live(
                render,
                images.depth_map(),
                key,
                Some(tilt),
                crate::render::unit_pose_cache::LivePage::Frame,
            )
            .map_or(clean, |(stale, _)| stale);
        return Some(VoxelPartDraw {
            entry,
            source: UnitTextureSource::Pose(entry.page),
            bit_blit: true,
        });
    }
    cached_part_entry(
        &mut images,
        atlas,
        DepthTestedImages::of(vxl_pose_frame_cache, rules, process_assets).as_ref(),
        drawer,
        image,
        key,
    )
}

/// Resolved ground-unit shadow mask strategy: flat Drive units reuse the
/// retained atlas mask, while sloped, rocking, naval, and tunnel units mask
/// against their live body/turret/barrel silhouette in the pose cache so the
/// shadow draws after the body without darkening translucent hulls.
#[derive(Clone, Copy)]
enum GroundUnitShadow {
    Retained,
    PoseMasked(UnitSpriteEntry),
    UnmaskedFallback,
}

/// Prepare the body-masked ground-unit shadow for `entity` from its emitted
/// `parts`, returning `None` when no ground shadow should draw.
fn prepare_ground_unit_shadow(
    vxl_pose_frame_cache: &std::cell::RefCell<VxlPoseFrameCache>,
    flushes: u32,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    body_facing: u8,
    shadow_slope: u8,
    no_shadow: bool,
    slope: UnitRenderSlopeState,
    band: EntityDrawBand,
    parts: impl IntoIterator<Item = (UnitSpriteEntry, UnitTextureSource, [f32; 2])>,
) -> Option<GroundUnitShadow> {
    if !unit_shadow_admitted(entity, no_shadow, band) || has_lifted_unit_shadow(entity) {
        return None;
    }
    let collected: Vec<_> = parts.into_iter().collect();
    let shadow_parts: Vec<_> = collected
        .iter()
        .map(
            |&(entry, source, offset)| crate::render::unit_atlas::UnitShadowPart {
                entry,
                point: [
                    128 + entry.offset_x as i32 + offset[0] as i32,
                    128 + entry.offset_y as i32 + offset[1] as i32,
                ],
                posed: !matches!(source, UnitTextureSource::Stable(_)),
            },
        )
        .collect();
    let any_pose = collected
        .iter()
        .any(|(_, source, _)| matches!(source, UnitTextureSource::Pose(_)));
    if !any_pose
        && shadow_slope == 0
        && native_shadow_caller_eligible(entity, no_shadow, slope, band)
    {
        let key = shadow_lookup_key(
            UnitSpriteKey {
                type_id: type_id.into(),
                turret_index: 0,
                facing: canonical_unit_facing(body_facing),
                layer: VxlLayer::Shadow,
                frame: 0,
                slope_type: 0,
                barrel_pitch: 0,
            },
            true,
        );
        let pose_cache = vxl_pose_frame_cache.borrow();
        if atlas.prepare_native_shadow_with(&key, flushes, |body| {
            pose_cache.stamp_shadow_parts(atlas, &shadow_parts, body)
        }) {
            return Some(GroundUnitShadow::Retained);
        }
    }
    let pose_key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index: 0,
        facing: canonical_unit_facing(body_facing),
        layer: VxlLayer::Shadow,
        frame: 0,
        slope_type: shadow_slope,
        barrel_pitch: 0,
    };
    if let Some(masked) = vxl_pose_frame_cache.borrow_mut().render_unit_shadow(
        atlas,
        &pose_key,
        [0, 0],
        &shadow_parts,
    ) {
        return Some(GroundUnitShadow::PoseMasked(masked));
    }
    Some(GroundUnitShadow::UnmaskedFallback)
}

fn native_shadow_caller_eligible(
    entity: &crate::app::presentation::frame::ObjectRecord,
    no_shadow: bool,
    slope: UnitRenderSlopeState,
    band: EntityDrawBand,
) -> bool {
    if !unit_shadow_admitted(entity, no_shadow, band)
        || entity.locomotor != Some(LocomotorKind::Drive)
        || !matches!(slope, UnitRenderSlopeState::Stable(0))
    {
        return false;
    }
    true
}

/// Unit73C5C4 -> Foot4DB0D0 -> Techno706BD0: raw +220 must be
/// zero (706BDD), and TechnoType+D98 NoShadow must be false (706BF3).
/// A real StartCloaking703799/+224=0 is still character0; presentation FX
/// therefore cannot supply this decision. This owner serves cache and emit.
/// Native caller references: tools/procedural_drawing_oracle/translucent_blitter_a.md.
fn unit_shadow_admitted(
    entity: &crate::app::presentation::frame::ObjectRecord,
    no_shadow: bool,
    band: EntityDrawBand,
) -> bool {
    entity.category() == EntityCategory::Unit
        && !entity.sinking
        && (band == EntityDrawBand::Ground || has_lifted_unit_shadow(entity))
        // Foot4DB0D0 asks the locomotor's Is_To_Have_Shadow (0x004DB0FB):
        // Tunnel's (0x0072A060) refuses while it sinks, travels and rises.
        && entity.tunnel().is_none_or(|tunnel| tunnel.has_shadow())
        && techno_shadow_admitted(entity, no_shadow)
}

/// Whether a Unit draws its shadow through [`emit_lifted_unit_shadow`], the
/// port of `UnitClass::DrawVoxelBody`'s shadow suffix (`0x0073C1D2..
/// 0x0073C5C4`). Native runs that suffix for every Unit: it adds the
/// locomotor's Shadow_Point (`0x004DB13E..0x004DB153`), which Jumpjet and
/// Hover inherit from `LocomotionClass::Shadow_Point @ 0x0055A8C0`,
/// `(0, AdjustForZ(height))`, so a lifted body's shadow lies on the ground
/// below it, and Hover's Shadow_Matrix (`0x005142A0`) ends in the base
/// `0x0055A7D0`, the cell's slope and the facing, as the port draws it.
/// Drive, Ship and Tunnel keep the same Shadow_Point (`+0x30` of their
/// ILocomotion tables, Drive's at `0x007E7EAC`), so a Unit on them that is
/// falling (ObjectClass `+0x8D`, a paradropped vehicle) draws its shadow on
/// the ground too, and Drive's and Ship's Shadow_Matrix end in the same base
/// once their slope is stable. Every other Unit stays on the ground (height 0,
/// offset 0) and keeps the flat-ground path.
fn has_lifted_unit_shadow(entity: &crate::app::presentation::frame::ObjectRecord) -> bool {
    use crate::rules::locomotor_type::LocomotorKind;
    entity.category() == EntityCategory::Unit
        && (entity.is_falling_down()
            || matches!(
                entity.locomotor,
                Some(LocomotorKind::Jumpjet | LocomotorKind::Hover)
            ))
}

fn techno_shadow_admitted(
    entity: &crate::app::presentation::frame::ObjectRecord,
    no_shadow: bool,
) -> bool {
    !no_shadow
        && entity
            .details()
            .cloak
            .as_ref()
            .is_none_or(|cloak| cloak.state() == 0)
}

/// A native ground stencil is the grounded entry a Track/Wheel type keys
/// at Unit73C468, apart from the flight template a lifted vehicle draws.
fn shadow_lookup_key(mut key: UnitSpriteKey, native_shadow: bool) -> UnitSpriteKey {
    key.frame = if native_shadow {
        crate::render::unit_atlas::GROUNDED_SHADOW_FRAME_FLAG
    } else {
        crate::render::unit_atlas::LEGACY_SHADOW_FRAME
    };
    key
}

/// The hull's ground shadow as one more piece of the unit's draw.
///
/// Original UnitClass::DrawVoxelBody ends with shadow call 73C5C4 after the
/// composed body. Supported flat native stencils follow that order and use
/// its first-fill body mask. Unsupported geometry retains the legacy order.
/// Cloak states suppress this shadow; aircraft and building VXL paths remain
/// separate. The voxel pipeline reads depth and uses FX_SHADOW alpha darkening;
/// packed RGB565 half and full native cache lifecycle remain outside this fix.
/// Whether a unit's locomotor leaves its shadow uncached while tilting or
/// transitioning between slopes: Drive and Ship clear the shadow cache key on
/// rocking tilt or unsettled slope transitions, and Hover clears it on rocking
/// tilt; Tunnel inherits the default shadow matrix and keeps its cached key.
fn locomotor_shadow_uncached(
    entity: &crate::app::presentation::frame::ObjectRecord,
    slope: UnitRenderSlopeState,
    angles: [f32; 2],
) -> bool {
    use crate::rules::locomotor_type::LocomotorKind;
    let Some(kind) = entity.locomotor else {
        return false;
    };
    let tilted = crate::map::voxel_pose::voxel_tilt_applies(angles);
    match kind {
        LocomotorKind::Drive | LocomotorKind::Ship => {
            tilted || matches!(slope, UnitRenderSlopeState::Transition { .. })
        }
        LocomotorKind::Hover => tilted,
        _ => false,
    }
}

/// Phobos `DrawTurretShadow=`/`TurretShadow=`: the turret and barrel stencils
/// a ground unit draws beside its body shadow, at the turret's own facing and
/// offset by the turret's screen shift from the hull. The barrel stencil stays
/// at the level pitch: VERA's stencil matrix has no barrel rotation, where
/// Phobos pitches the barrel about its pivot before the native flatten.
struct TurretShadowKeys {
    turret: UnitSpriteKey,
    barrel: UnitSpriteKey,
    offset: [f32; 2],
}

impl TurretShadowKeys {
    /// `None` unless Phobos is on and the type (or the global) enables it.
    fn for_type(
        rules: Option<&crate::rules::ruleset::RuleSet>,
        type_id: &str,
        turret_key: &UnitSpriteKey,
        barrel_key: &UnitSpriteKey,
        offset: impl FnOnce() -> [f32; 2],
    ) -> Option<Self> {
        let rules = rules?;
        rules.phobos_turret_shadow(type_id).then(|| Self {
            turret: UnitSpriteKey {
                layer: VxlLayer::TurretShadow,
                ..turret_key.clone()
            },
            barrel: UnitSpriteKey {
                layer: VxlLayer::BarrelShadow,
                // The stencil matrix has no barrel rotation, so the barrel
                // shadow is the level-pitch sprite at every gun elevation.
                barrel_pitch: 0,
                ..barrel_key.clone()
            },
            offset: offset(),
        })
    }
}

fn emit_unit_shadow_sprite(
    presentation: &MatchPresentationState,
    drawer: VoxelDrawer,
    posed: bool,
    shadow_uncached: bool,
    shadow: GroundUnitShadow,
    no_shadow: bool,
    voxel_adjust: f32,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    body_facing: u8,
    center_x: f32,
    center_y: f32,
    depth: f32,
    draw_state: DrawState,
    shadow_slope: u8,
    band: EntityDrawBand,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    // Original Unit73C1D2 also skips its shadow suffix while sinking +3CD.
    if !unit_shadow_admitted(entity, no_shadow, band) || has_lifted_unit_shadow(entity) {
        return;
    }
    let key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index: 0,
        facing: canonical_unit_facing(body_facing),
        layer: VxlLayer::Shadow,
        frame: 0,
        slope_type: shadow_slope,
        barrel_pitch: 0,
    };
    let lookup_key = shadow_lookup_key(key.clone(), matches!(shadow, GroundUnitShadow::Retained));
    let (drawn, entry, source) = match shadow {
        GroundUnitShadow::PoseMasked(entry) => (&key, entry, UnitTextureSource::Pose(entry.page)),
        GroundUnitShadow::Retained | GroundUnitShadow::UnmaskedFallback => {
            let Some((drawn, entry)) = [&lookup_key, &key]
                .into_iter()
                .find_map(|drawn| atlas.get(drawn).map(|entry| (drawn, entry)))
            else {
                return;
            };
            (drawn, entry, UnitTextureSource::Stable(entry.page))
        }
    };
    let image = if shadow_uncached {
        None
    } else if posed {
        Some(crate::render::voxel_image_cache::VoxelImageKey {
            cache: crate::render::voxel_image_cache::VoxelCache::Shadow,
            sprite: UnitSpriteKey {
                facing: 0,
                slope_type: 0,
                ..key.clone()
            },
            extra: 1,
        })
    } else {
        let cache_sprite = if matches!(shadow, GroundUnitShadow::PoseMasked(_)) {
            shadow_lookup_key(drawn.clone(), true)
        } else {
            drawn.clone()
        };
        Some(crate::render::voxel_image_cache::VoxelImageKey::new(
            crate::render::voxel_image_cache::VoxelCache::Shadow,
            cache_sprite,
        ))
    };
    let uncached_bit_blit = draw_voxel_shadow(presentation, atlas, drawer, image, drawn);
    emit_shadow_stencil(
        entry,
        source,
        [center_x, center_y],
        depth,
        voxel_adjust,
        draw_state,
        uncached_bit_blit,
        1.0,
        pieces,
    );
}

/// Phobos `TurretShadow=`: unmasked turret and barrel stencil shadows must be
/// emitted before the unit's own body, turret, and barrel sprites because
/// ground units composite with `RenderZPolicy::ReadOnly` (emission order at
/// equal depth).
#[allow(clippy::too_many_arguments)]
fn emit_turret_shadow_sprites(
    presentation: &MatchPresentationState,
    drawer: VoxelDrawer,
    shadow_uncached: bool,
    no_shadow: bool,
    voxel_adjust: f32,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    entity: &crate::app::presentation::frame::ObjectRecord,
    center_x: f32,
    center_y: f32,
    depth: f32,
    draw_state: DrawState,
    band: EntityDrawBand,
    turret_shadow: Option<&TurretShadowKeys>,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    let Some(guns) = turret_shadow else {
        return;
    };
    if !unit_shadow_admitted(entity, no_shadow, band) || has_lifted_unit_shadow(entity) {
        return;
    }
    for key in [&guns.turret, &guns.barrel] {
        let Some((selected, entry)) = atlas_get_with_frame_fallback(atlas, key) else {
            continue;
        };
        let key = selected.as_ref();
        let image = (!shadow_uncached).then(|| {
            crate::render::voxel_image_cache::VoxelImageKey::new(
                crate::render::voxel_image_cache::VoxelCache::Shadow,
                key.clone(),
            )
        });
        let uncached = draw_voxel_shadow(presentation, atlas, drawer, image, key);
        emit_shadow_stencil(
            entry,
            UnitTextureSource::Stable(entry.page),
            [center_x + guns.offset[0], center_y + guns.offset[1]],
            depth,
            voxel_adjust,
            draw_state,
            uncached,
            1.0,
            pieces,
        );
    }
}

/// One shadow draw under its cache record `image` (None: uncached).
/// Both cache hits and cached misses blit through the unclipped RLE walker
/// (a cached miss stores and then blits the stored entry); only uncached draws
/// (`key == -1` or `DisableShadowCache=yes`) blit directly through the
/// view-clipped rectangular blitter and return `true`.
fn draw_voxel_shadow(
    presentation: &MatchPresentationState,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    image: Option<crate::render::voxel_image_cache::VoxelImageKey>,
    drawn: &UnitSpriteKey,
) -> bool {
    let mut images = presentation.voxel_images_mut();
    draw_voxel_shadow_in(&mut images, atlas, drawer, image, drawn)
}

fn draw_voxel_shadow_in(
    images: &mut crate::render::voxel_image_cache::VoxelImageCache,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    image: Option<crate::render::voxel_image_cache::VoxelImageKey>,
    drawn: &UnitSpriteKey,
) -> bool {
    let image = image.filter(|_| !drawer.disable_shadow_cache);
    let uncached = image.is_none();
    if image.as_ref().is_some_and(|image| images.shadow_hit(image)) {
        return false;
    }
    let bytes = image
        .as_ref()
        .and_then(|_| atlas.shadow_pool_bytes(drawn))
        .unwrap_or(0);
    let size = atlas.get(drawn).map_or([0; 2], |entry| entry.native_size());
    images.render_shadow(image, drawer.use_buffer, bytes, size);
    uncached
}

/// Shared voxel shadow stencil emission. Cached shadows walk the bottom-seeded
/// vertical gradient without view clipping, while uncached shadows clip against
/// the tactical viewport bottom before seeding.
fn emit_shadow_stencil(
    entry: UnitSpriteEntry,
    source: UnitTextureSource,
    anchor: [f32; 2],
    depth: f32,
    voxel_adjust: f32,
    draw_state: DrawState,
    uncached_bit_blit: bool,
    scale: f32,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    // Phobos `HeightShadowScaling=`: the drawn stencil's quads scale about the
    // ground anchor. The shape is the baked stencil resampled by the nearest
    // sampler, not a re-rasterized matrix (see the feature docs' residual).
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let mut shadow_state: DrawState = draw_state;
    shadow_state.fx_flags |= FX_SHADOW;
    let zshape_origin = entry.native_draw_bounds.map_or([0.0, 0.0], |[_, y, _, h]| {
        [
            ((anchor[1] + 0.5).floor() as i32) as f32 + y as f32 * scale,
            h as f32 * scale,
        ]
    });
    let sprite = SpriteInstance {
        position: [
            anchor[0] + entry.offset_x * scale,
            anchor[1] + entry.offset_y * scale,
        ],
        size: [entry.pixel_size[0] * scale, entry.pixel_size[1] * scale],
        uv_origin: entry.uv_origin,
        uv_size: entry.uv_size,
        depth,
        tint: lighting::DEFAULT_TINT,
        alpha: 1.0,
        draw_state: shadow_state,
        z_adjust: voxel_adjust,
        z_gradient: voxel_shadow_z_gradient(uncached_bit_blit),
        zshape_origin,
        ..Default::default()
    };
    push_unit_sprite(source, sprite, pieces);
}

/// Where [`emit_lifted_unit_shadow`] draws `entity`'s shadow: its live
/// Location, cell mark and PrimaryFacing through the suffix port, over the
/// live map cell (base Shadow_Matrix `0x0055A801..0x0055A80C` reads the
/// current Map cell, including replacements made by cliff collapse).
fn lifted_unit_shadow_pose(
    entity: &ObjectRecord,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    geometry: &VehicleGeometry,
) -> Option<crate::render::unit_shadow::UnitShadowPose> {
    let primary_facing = geometry
        .sample
        .map_or(entity.primary_facing, |_| geometry.pose.body);
    let mut shadow = crate::render::unit_shadow::pose(
        crate::render::unit_shadow::UnitShadowContext {
            xyz: geometry.xyz,
            on_bridge: entity.on_bridge(),
            marked: entity.lifecycle.cell_marked(),
            primary_facing,
        },
        |coord| super::foot_depth::depth_cell(terrain, None, None, coord),
    )?;
    geometry.align_shadow(&mut shadow.anchor);
    shadow.anchor[1] -= f32::from(entity.ion_blast_lift_pixels());
    Some(shadow)
}

/// Voxel parts whose draw was replaced by HD art pictures (`hd_units`),
/// kept on the stack so [`emit_lifted_unit_shadow`] still stamps the
/// unit's native voxel silhouette into its lifted shadow mask.
#[derive(Default)]
struct LiftedShadowParts {
    parts: [Option<crate::render::unit_atlas::UnitShadowPart>; 3],
    len: usize,
}

impl LiftedShadowParts {
    fn push(
        &mut self,
        source: UnitTextureSource,
        entry: UnitSpriteEntry,
        position: [f32; 2],
        body_anchor: [f32; 2],
    ) {
        let (page, posed) = match source {
            UnitTextureSource::Stable(page) => (page, false),
            UnitTextureSource::Pose(page) | UnitTextureSource::Styled(page) => (page, true),
        };
        if self.len < self.parts.len() {
            self.parts[self.len] = Some(crate::render::unit_atlas::UnitShadowPart {
                entry: UnitSpriteEntry {
                    offset_x: 0.,
                    offset_y: 0.,
                    native_draw_bounds: None,
                    page,
                    ..entry
                },
                point: [
                    128 + (position[0] - body_anchor[0]) as i32,
                    128 + (position[1] - body_anchor[1]) as i32,
                ],
                posed,
            });
            self.len += 1;
        }
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn into_vec(self) -> Vec<crate::render::unit_atlas::UnitShadowPart> {
        self.parts.into_iter().flatten().collect()
    }
}

fn lifted_shadow_mask_parts(
    pieces: &[ObjectPieceInstance],
    picture_shadow_parts: LiftedShadowParts,
    body_anchor: [f32; 2],
) -> Vec<crate::render::unit_atlas::UnitShadowPart> {
    if !picture_shadow_parts.is_empty() {
        return picture_shadow_parts.into_vec();
    }
    pieces
        .iter()
        .filter_map(|piece| {
            let (page, posed) = match piece.target {
                ObjectTexture::UnitAtlasPage(page) => (page, false),
                ObjectTexture::UnitPosePage(page) => (page, true),
                _ => return None,
            };
            let sprite = &piece.instance;
            Some(crate::render::unit_atlas::UnitShadowPart {
                entry: UnitSpriteEntry {
                    uv_origin: sprite.uv_origin,
                    uv_size: sprite.uv_size,
                    pixel_size: sprite.size,
                    offset_x: 0.,
                    offset_y: 0.,
                    native_draw_bounds: None,
                    page,
                },
                point: [
                    128 + (sprite.position[0] - body_anchor[0]) as i32,
                    128 + (sprite.position[1] - body_anchor[1]) as i32,
                ],
                posed,
            })
        })
        .collect()
}

/// The original Unit suffix follows stable, split-gun and posed bodies alike.
/// Its composed mask reads those exact pieces; a high-flight stencil is
/// unmasked, and positive low flight uses the existing frame-local pages.
#[allow(clippy::too_many_arguments)]
fn emit_lifted_unit_shadow(
    vxl_pose_frame_cache: &std::cell::RefCell<VxlPoseFrameCache>,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    body_anchor: [f32; 2],
    geometry: &VehicleGeometry,
    slope_state: UnitRenderSlopeState,
    no_shadow: bool,
    draw_state: DrawState,
    band: EntityDrawBand,
    pieces: &mut Vec<ObjectPieceInstance>,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
    picture_shadow_parts: LiftedShadowParts,
) {
    use crate::render::unit_shadow::UnitShadowMask;
    if !has_lifted_unit_shadow(entity)
        || !unit_shadow_admitted(entity, no_shadow, band)
        || pieces.is_empty()
    {
        return;
    }
    let Some(runtime) = match_state.sim_runtime.presentation() else {
        return;
    };
    let view = runtime.view();
    let Some(terrain) = view.resolved_terrain() else {
        return;
    };
    let Some(pose) = lifted_unit_shadow_pose(entity, terrain, geometry) else {
        return;
    };
    let key = pose.key(type_id);
    // `0x0073C21E..0x0073C287`, `0x0073C43F..0x0073C472`: a BalloonHover or
    // Track/Wheel type keys its grounded mask apart and its low flight -1;
    // any other type (stock SCHP, SHAD, HIND, the Hover types) keeps its
    // plain key.
    let keyed_by_mask = rules
        .and_then(|rules| view.interner().object_type(entity.type_ref(), rules))
        .is_some_and(|object| {
            object.balloon_hover
                || matches!(
                    object.speed_type,
                    crate::rules::locomotor_type::SpeedType::Track
                        | crate::rules::locomotor_type::SpeedType::Wheel
                )
        });
    let image = if locomotor_shadow_uncached(entity, slope_state, geometry.pose.angles) {
        None
    } else {
        match (keyed_by_mask, pose.mask) {
            (true, UnitShadowMask::Fresh) => None,
            (true, _) => Some(key.clone()),
            (false, _) => Some(UnitSpriteKey {
                frame: 0,
                ..key.clone()
            }),
        }
    };
    let uncached_bit_blit = draw_voxel_shadow(
        &match_state.match_presentation,
        atlas,
        drawer,
        image.map(|sprite| {
            crate::render::voxel_image_cache::VoxelImageKey::new(
                crate::render::voxel_image_cache::VoxelCache::Shadow,
                sprite,
            )
        }),
        &key,
    );
    let Some(entry) = atlas.get(&key).filter(|e| e.native_draw_bounds.is_some()) else {
        return;
    };
    let (entry, source) = if pose.mask == UnitShadowMask::None {
        (entry, UnitTextureSource::Stable(entry.page))
    } else {
        let parts = lifted_shadow_mask_parts(pieces, picture_shadow_parts, body_anchor);
        let flushes = match_state.match_presentation.voxel_images().flushes();
        let mut cache = vxl_pose_frame_cache.borrow_mut();
        if pose.mask == UnitShadowMask::Retained {
            if !atlas.prepare_native_shadow_with(&key, flushes, |body| {
                cache.stamp_shadow_parts(atlas, &parts, body)
            }) {
                return;
            }
            (entry, UnitTextureSource::Stable(entry.page))
        } else {
            let Some(entry) = cache.render_unit_shadow(atlas, &key, pose.mask_offset, &parts)
            else {
                return;
            };
            (entry, UnitTextureSource::Pose(entry.page))
        }
    };
    let depth = body_sort_depth(
        &match_state.match_presentation,
        entity,
        pose.anchor[1] + entry.offset_y + entry.pixel_size[1],
        entity.position.z(),
        geometry.lift_correction,
        high_terrain,
    );
    let z_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        match_state
            .match_presentation
            .frame(&match_state.sim_runtime)
            .as_deref(),
        entity,
        true,
        Some(geometry.depth_xyz),
    );
    let arm = if entity.locomotor == Some(LocomotorKind::Jumpjet) {
        ShadowHeightArm::Jumpjet
    } else {
        ShadowHeightArm::Lifted
    };
    emit_shadow_stencil(
        entry,
        source,
        pose.anchor,
        depth,
        z_adjust as f32,
        draw_state,
        uncached_bit_blit,
        shadow_height_scale(rules, type_id, pose.height, arm),
        pieces,
    );
}

/// VERA-only, experimental (docs/en/picture-model-art.md): where a declared
/// model's shadow draws, under the admission its voxel shadow takes: none
/// for a type the unit atlas draws no voxel shadow for (`ShadowModel`, of
/// the drawn type, else the object's own `types[1]`); an aircraft's at its
/// ground point (`aircraft_draw_shadow`, Aircraft `0x004148A0`); a lifted
/// Unit's at its suffix pose ([`lifted_unit_shadow_pose`], `0x0073C1D2..
/// 0x0073C5C4`); else a ground Unit's at its body point (`0x0073C5C4`), each
/// with that path's facing, slope and Z adjustment. `NoShadow=`, cloaking,
/// sinking and Tunnel travel refuse it as they refuse the voxel shadow.
#[allow(clippy::too_many_arguments)]
fn model_shadow_draw(
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    types: [&str; 2],
    no_shadow: bool,
    band: EntityDrawBand,
    aircraft_shadow: Option<&crate::render::aircraft_shadow::AircraftShadowPose>,
    geometry: &VehicleGeometry,
    body_facing: u8,
    shadow_slope: u8,
    body_anchor: [f32; 2],
) -> Option<super::model_units::ModelShadowDraw> {
    use super::model_units::{ModelShadowDraw, ShadowDepth};
    let rules = rules?;
    let considered_aircraft = types
        .into_iter()
        .find_map(|type_id| crate::render::unit_atlas::voxel_shadow_viewer(rules, type_id))?;
    if entity.category() == EntityCategory::Aircraft {
        let pose = aircraft_shadow?;
        return Some(ModelShadowDraw {
            anchor: pose.anchor,
            facing: pose.facing,
            slope: pose.slope,
            considered_aircraft,
            depth: ShadowDepth::Ground,
            z_adjust: super::foot_depth::unit_z_adjust(
                &match_state.sim_runtime,
                match_state
                    .match_presentation
                    .frame(&match_state.sim_runtime)
                    .as_deref(),
                entity,
                false,
                Some([geometry.xyz[0], geometry.xyz[1], pose.world_z]),
            ) as f32,
        });
    }
    if !unit_shadow_admitted(entity, no_shadow, band) {
        return None;
    }
    let z_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        match_state
            .match_presentation
            .frame(&match_state.sim_runtime)
            .as_deref(),
        entity,
        true,
        Some(geometry.depth_xyz),
    ) as f32;
    if has_lifted_unit_shadow(entity) {
        let runtime = match_state.sim_runtime.presentation()?;
        let view = runtime.view();
        let pose = lifted_unit_shadow_pose(entity, view.resolved_terrain()?, geometry)?;
        return Some(ModelShadowDraw {
            anchor: pose.anchor,
            facing: pose.facing,
            slope: pose.slope,
            considered_aircraft,
            depth: ShadowDepth::Own {
                lift_correction: geometry.lift_correction,
            },
            z_adjust,
        });
    }
    Some(ModelShadowDraw {
        anchor: body_anchor,
        facing: canonical_unit_facing(body_facing),
        slope: shadow_slope,
        considered_aircraft,
        depth: ShadowDepth::Body,
        z_adjust,
    })
}

/// AircraftClass projects the ground independently of its body. A Fly uses
/// SecondaryFacing for the shadow, including during its turn; the same
/// sampled world point drives the floor, bridge-deck and depth queries.
fn aircraft_draw_shadow(
    entity: &ObjectRecord,
    object: Option<&crate::rules::object_type::ObjectType>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    geometry: &VehicleGeometry,
) -> Option<crate::render::aircraft_shadow::AircraftShadowPose> {
    if entity.category() != EntityCategory::Aircraft || entity.sinking {
        return None;
    }
    let object = object?;
    if !techno_shadow_admitted(entity, object.no_shadow) {
        return None;
    }
    let terrain = terrain?;
    let mut shadow = crate::render::aircraft_shadow::pose(
        crate::render::aircraft_shadow::AircraftShadowContext {
            xyz: geometry.xyz,
            on_bridge: entity.on_bridge(),
            locomotor: entity.locomotor?,
            is_dropship: object.is_dropship(),
            primary_facing: geometry.pose.body,
            secondary_facing: geometry.pose.turret,
        },
        |coord| super::foot_depth::depth_cell(terrain, None, None, coord),
    )?;
    geometry.align_shadow(&mut shadow.anchor);
    Some(shadow)
}

/// Which Phobos `HeightShadowScaling=` arm a shadow takes
/// (`Hooks.MatrixOp.cpp` 958-961, 677-699).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ShadowHeightArm {
    /// An aircraft on `Fly`: `FlightLevel=` unless the ART key replaces it.
    Fly,
    /// A Unit on `Jumpjet`: `JumpjetHeight=`.
    Jumpjet,
    /// A Unit on any other locomotion: the global `CruiseHeight=` above a
    /// 208-lepton offset.
    Lifted,
    /// A Rocket's shadow never scales; Phobos only rotates it.
    Unscaled,
}

/// Phobos `HeightShadowScaling=`: the height-derived scale of `type_id`'s
/// airborne shadow, 1.0 while the feature is off, the type's base scale is too
/// close to 1, or the height is unknown. `ShadowSizeCharacteristicHeight=`
/// replaces the arm's own height.
fn shadow_height_scale(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    type_id: &str,
    height: i32,
    arm: ShadowHeightArm,
) -> f32 {
    let Some(rules) = rules.filter(|rules| rules.phobos()) else {
        return 1.0;
    };
    let visuals = rules.phobos_visuals;
    if !visuals.height_scaling_active() || arm == ShadowHeightArm::Unscaled {
        return 1.0;
    }
    let object = rules.object(type_id);
    let art_id = object
        .map(|object| object.image.as_str())
        .filter(|image| !image.is_empty())
        .unwrap_or(type_id);
    let art_height = rules
        .art()
        .get(art_id)
        .and_then(|entry| entry.phobos_shadow_size_characteristic_height);
    match arm {
        ShadowHeightArm::Fly => {
            let characteristic = art_height
                .or_else(|| object.map(|object| object.flight_level))
                .unwrap_or(0);
            visuals.height_shadow_scale(height, characteristic)
        }
        ShadowHeightArm::Jumpjet => {
            let characteristic = art_height
                .or_else(|| object.map(|object| object.jumpjet_params.height))
                .unwrap_or(0);
            visuals.height_shadow_scale(height, characteristic)
        }
        ShadowHeightArm::Lifted => {
            let characteristic = art_height.unwrap_or(rules.general.display_cruise_height);
            visuals.lifted_height_shadow_scale(height, characteristic)
        }
        ShadowHeightArm::Unscaled => 1.0,
    }
}

fn emit_aircraft_shadow_sprite(
    match_state: PresentationMatch<'_>,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    frame: u32,
    pose: crate::render::aircraft_shadow::AircraftShadowPose,
    xyz: [i32; 3],
    draw_state: DrawState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    let key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index: 0,
        facing: pose.facing,
        layer: VxlLayer::Shadow,
        frame,
        slope_type: pose.slope,
        barrel_pitch: 0,
    };
    // `0x00414728` keys the shadow by facing, slope and body frame.
    let uncached_bit_blit = draw_voxel_shadow(
        &match_state.match_presentation,
        atlas,
        drawer,
        Some(crate::render::voxel_image_cache::VoxelImageKey::new(
            crate::render::voxel_image_cache::VoxelCache::Shadow,
            key.clone(),
        )),
        &key,
    );
    let Some(entry) = atlas
        .get(&key)
        .filter(|entry| entry.native_draw_bounds.is_some())
    else {
        return;
    };
    let depth = compute_sprite_depth(
        &match_state.match_presentation,
        pose.anchor[1] + entry.offset_y + entry.pixel_size[1],
        0,
    );
    let z_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        match_state
            .match_presentation
            .frame(&match_state.sim_runtime)
            .as_deref(),
        entity,
        false,
        Some([xyz[0], xyz[1], pose.world_z]),
    );
    let arm = if entity.locomotor == Some(LocomotorKind::Fly) {
        ShadowHeightArm::Fly
    } else {
        // A Rocket shadow (`Hooks.MatrixOp.cpp` 986) only rotates; any other
        // locomotion never reaches the aircraft shadow in Phobos either.
        ShadowHeightArm::Unscaled
    };
    emit_shadow_stencil(
        entry,
        UnitTextureSource::Stable(entry.page),
        pose.anchor,
        depth,
        z_adjust as f32,
        draw_state,
        uncached_bit_blit,
        shadow_height_scale(rules, type_id, pose.height, arm),
        pieces,
    );
}

fn push_unit_sprite(
    texture_source: UnitTextureSource,
    sprite: SpriteInstance,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    pieces.push(ObjectPieceInstance {
        target: texture_source.target(),
        render_z: RenderZPolicy::ReadOnly,
        instance: sprite,
    });
}

/// Where `entity` draws, if its admission passes: a Unit's is Tactical's
/// ([`projection_admitted`] in `admission`); an aircraft's is a cull to the
/// render view `[x, y, width, height]` in world pixels, or its shadow's.
fn unit_draw_anchor(
    entity: &crate::app::presentation::frame::ObjectRecord,
    [x, y]: [f32; 2],
    admission: super::helpers::TacticalAdmission,
    render_view: [f32; 4],
    shadow_anchor: Option<[f32; 2]>,
) -> Option<[f32; 2]> {
    // Unit draw admission precedes stateful +3CA capture. A smaller visual
    // cull delays that first capture and changes later visible clipping.
    let admitted = if entity.category() == EntityCategory::Unit {
        projection_admitted([x, y], admission)
    } else {
        let [cam_x, cam_y, width, height] = render_view;
        let culled_in = |[x, y]: [f32; 2]| {
            in_view(
                x,
                y,
                TILE_WIDTH,
                TILE_HEIGHT,
                cam_x,
                cam_y,
                width,
                height,
                120.0,
            )
        };
        culled_in([x, y]) || shadow_anchor.is_some_and(culled_in)
    };
    admitted.then_some([x, y - f32::from(entity.ion_blast_lift_pixels())])
}

/// One parent raster has separate atlas storage and native drawing bounds.
/// Unit73BEA4's waterline, 73B140's split and every body's depth seed consume
/// the native union (Bit_Blit of 0xB1CFC0 from 0x0073B140 and, through
/// 0x004AF2A0, TechnoClass::Render 0x00706ED0); atlas padding must not move
/// any of them. Only parts without native bounds fall back to the storage
/// rectangle.
#[derive(Clone, Copy)]
pub(super) struct CompositeDrawBounds {
    pub(super) padded: [f32; 2],
    pub(super) native: Option<[i32; 4]>,
}

impl CompositeDrawBounds {
    fn unit_waterline(
        self,
        cache: &mut crate::render::sinking::SinkingWaterlines,
        id: u64,
        sinking: bool,
    ) -> Option<i16> {
        if let Some([_, y, _, height]) = self.native {
            cache.unit_draw(id, sinking, y.wrapping_add(height))
        } else {
            // Unsupported fallback geometry cannot establish a new native
            // rectangle; an already retained +3CA still clips its body.
            cache.retained_clip(id)
        }
    }

    fn depth_rect(self, wants_split: bool) -> ([f32; 2], bool) {
        match self.native {
            Some([_, y, _, height]) => ([y as f32, height as f32], wants_split),
            None => (self.padded, false),
        }
    }
}

fn composite_draw_bounds(
    parts: impl IntoIterator<Item = (UnitSpriteEntry, [f32; 2])>,
) -> CompositeDrawBounds {
    let mut top = f32::INFINITY;
    let mut bottom = f32::NEG_INFINITY;
    let mut native = None;
    let mut all_native = true;
    for (entry, anchor) in parts {
        top = top.min(anchor[1] + entry.offset_y);
        bottom = bottom.max(anchor[1] + entry.offset_y + entry.pixel_size[1]);
        if let Some(mut bounds) = entry.native_draw_bounds {
            // Draw anchors are integer pixels in the native cached blit.
            bounds[0] += anchor[0] as i32;
            bounds[1] += anchor[1] as i32;
            crate::util::rect::union_native_draw_bounds(&mut native, bounds);
        } else {
            all_native = false;
        }
    }
    CompositeDrawBounds {
        padded: if bottom > top {
            [top, bottom - top]
        } else {
            [0.0, 0.0]
        },
        native: all_native.then_some(native).flatten(),
    }
}

pub(super) fn unit_body_draw_state(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
    entity: &crate::app::presentation::frame::ObjectRecord,
    draw_state: DrawState,
    bounds: CompositeDrawBounds,
) -> DrawState {
    let mut draw_state = composite_draw_state(
        platform,
        renderer,
        screen,
        match_state,
        settings,
        draw_state,
    );
    // The final parent rectangle is known only after all selected voxel parts
    // have been admitted. Never capture from an intermediate/offscreen part.
    if entity.category() == EntityCategory::Unit {
        let mut cache = match_state.match_presentation.sinking_waterlines_mut();
        let clip = bounds.unit_waterline(&mut cache, entity.stable_id(), entity.sinking);
        crate::render::sinking::apply_waterline_clip(&mut draw_state, clip);
    }
    draw_state
}

fn composite_draw_state(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
    mut draw_state: DrawState,
) -> DrawState {
    // Only voxel body draws use this otherwise unused parameter. Shadows keep
    // their own state and depth. The shader needs the actual tactical scissor
    // to seed each native Bit_Blit from its clipped rectangle, split or not.
    draw_state.fx_params[3] = crate::app::input::camera::tactical_view_height(
        platform,
        renderer,
        screen,
        &match_state.input,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    draw_state
}

/// Emit body + turret + barrel sprites for a turret-equipped voxel unit.
///
/// Body is drawn at body facing. Turret + barrel are drawn at turret facing,
/// shifted by the art.ini TurretOffset (rotated by body facing) so the turret
/// sits on its correct pivot point on the hull.
///
/// VERA-only: `pictures`, HD art's of the body and of the turret and barrel
/// (`hd_units`), draw in place of the voxel images.
fn emit_turret_unit_sprites(
    pictures: Option<(ShpSpriteEntry, Option<ShpSpriteEntry>)>,
    no_shadow: bool,
    geometry: &VehicleGeometry,
    frame: &crate::app::presentation::frame::PresentationFrame,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    art_offset: [i32; 3],
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    body_facing: u8,
    turret_facing: u16,
    turret_index: i32,
    barrel_elevation: u16,
    _hc: HouseColorIndex,
    center_x: f32,
    center_y: f32,
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    settings: &RetailOptionsProfile,
    z: u8,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    alpha: f32,
    draw_state: DrawState,
    anim_frame: u32,
    turret_frame: u32,
    dock_depth_y_offset: f32,
    slope_state: UnitRenderSlopeState,
    shadow_slope: u8,
    band: EntityDrawBand,
    mut ground_pose: Option<crate::render::vxl_raster::GroundPose>,
    pieces: &mut Vec<ObjectPieceInstance>,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
    picture_shadow_parts: &mut LiftedShadowParts,
) {
    let slope_type = stable_slope_for_key(slope_state);
    let voxel_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        Some(frame),
        entity,
        true,
        Some(geometry.depth_xyz),
    ) as f32;
    let body_key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index: 0,
        facing: canonical_unit_facing(body_facing),
        layer: VxlLayer::Body,
        frame: anim_frame,
        slope_type,
        barrel_pitch: 0,
    };
    let turret_key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index,
        facing: canonical_turret_facing(turret_facing),
        layer: VxlLayer::Turret,
        frame: turret_frame,
        slope_type,
        barrel_pitch: 0,
    };
    let mut barrel_key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index,
        facing: canonical_turret_facing(turret_facing),
        layer: VxlLayer::Barrel,
        frame: anim_frame,
        slope_type,
        barrel_pitch: 0,
    };

    // `art_offset` is the model's art.ini TurretOffset, shifted on screen.
    // Use the same stable or quaternion-SLERP slope matrix as every hull,
    // turret, and barrel raster layer in this presentation phase.
    if let Some(pose) = ground_pose.as_mut() {
        pose.turret_offset = art_offset;
    }
    let (tur_ox, tur_oy) = if ground_pose.is_some() {
        (0., 0.)
    } else {
        turret_screen_offset(art_offset, body_facing, slope_state)
    };

    // The gun images' key (`0x0073B748..0x0073B79F`): the turret's facing
    // step (the hull's for a type with a `TurretOffset=`), the locomotor's
    // key and the turret frame; -1 while the hull is posed.
    use crate::render::voxel_image_cache::{VoxelCache, VoxelImageKey};
    let gun_images_cached = ground_pose.is_none() && turret_images_cached(entity, slope_state);
    let gun_image = |cache| {
        gun_images_cached.then(|| VoxelImageKey {
            cache,
            sprite: turret_key.clone(),
            extra: if art_offset != [0; 3] {
                u32::from(canonical_unit_facing(body_facing))
            } else {
                0
            },
        })
    };
    let turret_image = gun_image(VoxelCache::Turret);
    let barrel_image = gun_image(VoxelCache::Barrel);
    // The barrel pitches by its elevation's step (`d32 - 8`, `0x0073BB85..
    // 0x0073BB96`); a stored barrel image keeps the pitch it was drawn at.
    let drawn_pitch = crate::render::vxl_raster::voxel_facing_step_u16(barrel_elevation) as i8 - 8;
    barrel_key.barrel_pitch = barrel_image
        .as_ref()
        .filter(|_| !drawer.disable_voxel_cache)
        .and_then(|image| match_state.match_presentation.voxel_images().hit(image))
        .map_or(drawn_pitch, |stored| stored.barrel_pitch);
    let (barrel_ox, barrel_oy) = if ground_pose.is_some() {
        (0., 0.)
    } else {
        let (x, y) = crate::render::vxl_raster::barrel_pivot_screen_offset(
            art_offset,
            body_facing,
            barrel_key.facing,
            slope_type,
            slope_blend_for_render_state(slope_state),
            barrel_key.barrel_pitch,
        );
        (tur_ox + x, tur_oy + y)
    };

    // All layers of a turreted unit share one depth so insertion order
    // (body, then turret/barrel) controls visual stacking via stable sort.
    // Per-layer depth derived from each sprite's bounding box caused tie-break
    // collisions where body could sort over turret at certain facings.
    let body_image = ground_pose
        .is_none()
        .then(|| VoxelImageKey::new(VoxelCache::Body, body_key.clone()));
    let body_entry_opt = voxel_part_entry(
        renderer.unit_frame.poses(),
        match_state,
        rules,
        process_assets,
        atlas,
        drawer,
        body_image,
        &body_key,
        ground_pose,
    )
    .map(|part| (part.entry, part.source));
    let entity_depth_y: f32 = match body_entry_opt {
        Some((e, _)) => center_y + e.offset_y + e.pixel_size[1] + dock_depth_y_offset,
        None => center_y + dock_depth_y_offset,
    };
    let entity_depth: f32 = body_sort_depth(
        &match_state.match_presentation,
        entity,
        entity_depth_y,
        z,
        geometry.lift_correction,
        high_terrain,
    );

    // Emit body first (always). Uses frame fallback for mismatched HVA counts.
    // Natively hull, turret and barrel are composited off-screen and blitted
    // as ONE rect (`UnitClass vtable+0x55C = 0x0073B140`), so all three share
    // the entry-2 seed of the composite rect: its top and height ride
    // `zshape_origin` (the voxel shader's `z_rect`).
    let turret_layers = native_turret_barrel_order(
        turret_facing,
        (&turret_key, turret_image, [tur_ox, tur_oy]),
        (&barrel_key, barrel_image, [barrel_ox, barrel_oy]),
    )
    .map(|(key, image, offset)| {
        voxel_part_entry(
            renderer.unit_frame.poses(),
            match_state,
            rules,
            process_assets,
            atlas,
            drawer,
            image,
            key,
            ground_pose,
        )
        .map(|part| (part.entry, part.source, offset))
    });
    let turret_layers = || turret_layers.iter().flatten().copied();
    let ground_shadow = prepare_ground_unit_shadow(
        renderer.unit_frame.poses(),
        match_state.match_presentation.voxel_images().flushes(),
        atlas,
        entity,
        type_id,
        body_facing,
        shadow_slope,
        no_shadow,
        slope_state,
        band,
        body_entry_opt
            .into_iter()
            .map(|(entry, source)| (entry, source, [0.0, 0.0]))
            .chain(turret_layers()),
    );
    let shadow_uncached = locomotor_shadow_uncached(entity, slope_state, geometry.pose.angles);
    let turret_shadow = ground_shadow.as_ref().and_then(|_| {
        TurretShadowKeys::for_type(rules, type_id, &turret_key, &barrel_key, || {
            if ground_pose.is_some() {
                let (ox, oy) = turret_screen_offset(art_offset, body_facing, slope_state);
                [ox, oy]
            } else {
                [tur_ox, tur_oy]
            }
        })
    });
    if matches!(ground_shadow, Some(GroundUnitShadow::UnmaskedFallback)) {
        emit_unit_shadow_sprite(
            &match_state.match_presentation,
            drawer,
            ground_pose.is_some(),
            shadow_uncached,
            GroundUnitShadow::UnmaskedFallback,
            no_shadow,
            voxel_adjust,
            atlas,
            entity,
            type_id,
            body_facing,
            center_x,
            center_y,
            entity_depth,
            draw_state,
            shadow_slope,
            band,
            pieces,
        );
    }
    // Emit unmasked Phobos TurretShadow/BarrelShadow stencils before body/turret/
    // barrel sprites on every ground shadow path (Retained, PoseMasked, and
    // UnmaskedFallback) so ReadOnly depth never paints shadows over the unit.
    if ground_shadow.is_some() {
        emit_turret_shadow_sprites(
            &match_state.match_presentation,
            drawer,
            shadow_uncached,
            no_shadow,
            voxel_adjust,
            atlas,
            entity,
            center_x,
            center_y,
            entity_depth,
            draw_state,
            band,
            turret_shadow.as_ref(),
            pieces,
        );
    }
    let bounds = composite_draw_bounds(
        body_entry_opt
            .into_iter()
            .map(|(entry, _)| (entry, [center_x, center_y]))
            .chain(
                turret_layers().map(|(entry, _, [ox, oy])| (entry, [center_x + ox, center_y + oy])),
            ),
    );
    let (composite_rect, split) = bounds.depth_rect(super::foot_depth::unit_bridge_split(
        match_state.sim_runtime,
        Some(frame),
        entity,
        true,
        geometry.depth_xyz,
    ));
    let body_draw_state = unit_body_draw_state(
        platform,
        renderer,
        screen,
        match_state,
        settings,
        entity,
        draw_state,
        bounds,
    );
    let part = SpriteInstance {
        depth: entity_depth,
        tint,
        palette_light,
        alpha,
        draw_state: body_draw_state,
        z_adjust: voxel_adjust,
        z_gradient: pack_voxel_z_gradient(ZGradient::Vertical, split),
        zshape_origin: composite_rect,
        ..Default::default()
    };
    if let Some((body, gun)) = pictures {
        super::hd_units::push_picture(body, part, [center_x, center_y], pieces);
        if let Some(gun) = gun {
            let turret_center = [center_x + tur_ox, center_y + tur_oy];
            super::hd_units::push_picture(gun, part, turret_center, pieces);
        }
        let voxel_body = body_entry_opt.map(|(entry, source)| (entry, source, [0.0, 0.0]));
        for (entry, source, [ox, oy]) in voxel_body.into_iter().chain(turret_layers()) {
            picture_shadow_parts.push(
                source,
                entry,
                [
                    center_x + entry.offset_x + ox,
                    center_y + entry.offset_y + oy,
                ],
                [center_x, center_y],
            );
        }
    } else {
        let body = body_entry_opt.map(|(entry, source)| (entry, source, [0.0, 0.0]));
        for (entry, texture_source, [ox, oy]) in body.into_iter().chain(turret_layers()) {
            let sprite = SpriteInstance {
                position: [
                    center_x + entry.offset_x + ox,
                    center_y + entry.offset_y + oy,
                ],
                size: entry.pixel_size,
                uv_origin: entry.uv_origin,
                uv_size: entry.uv_size,
                ..part
            };
            push_unit_sprite(texture_source, sprite, pieces);
        }
    }
    if let Some(shadow @ (GroundUnitShadow::Retained | GroundUnitShadow::PoseMasked(_))) =
        ground_shadow
    {
        emit_unit_shadow_sprite(
            &match_state.match_presentation,
            drawer,
            ground_pose.is_some(),
            shadow_uncached,
            shadow,
            no_shadow,
            voxel_adjust,
            atlas,
            entity,
            type_id,
            body_facing,
            center_x,
            center_y,
            entity_depth,
            draw_state,
            shadow_slope,
            band,
            pieces,
        );
    }
}

/// Frames per facing in `OREGATH.SHP`, the literal `15` of
/// `0x0073D1E2..0x0073D273`.
const STOCK_GATHER_FRAMES_PER_DIR: i32 = 15;

/// `UnitClass::DrawIt @ 0x0073CEC0`'s gather overlay: which SHP it draws and
/// which frame of that SHP. Phobos' `UnitClass_DrawIt_OreGath @ 0x73D223` hook
/// selects both from the resource the harvester is standing on.
struct HarvestOverlay<'a> {
    /// The stock OREGATH identity or the selected AnimType identity. The
    /// animation source owner, rather than raw Image text, resolves its Shape.
    type_id: &'a str,
    palette_context: ShpPaletteContext,
    frame: u16,
}

/// `UnitClass::DrawIt @ 0x0073CEC0`'s OREGATH.SHP frame, when it draws one: a
/// `Harvester=` type (`+0xE0E` of the unit's own type `+0x6C4`) whose unit is
/// harvesting (`+0x6D2`), whose locomotor is not moving now (`[loco+0x80]` at
/// `0x0073D114`: Drive `0x004AFC20`, rotating or moving with speed), and that
/// no Temporal weapon is warping (`+0x278`), warping out (vt+0x1D4) or warping
/// in (vt+0x1D8) (`0x0073D0DB..0x0073D221`). So a miner hopping to its next
/// ore cell shows none. With Ares, UnitClass_Draw_OreGatherAnim (Ares.dll
/// `10053E50`, hook `0x0073D219`) also refuses one under EMP (vt+0x37C).
fn harvest_overlay<'a>(
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    sim: &crate::sim::world::Simulation,
    entity: &crate::app::presentation::frame::ObjectRecord,
) -> Option<HarvestOverlay<'a>> {
    let rules = rules?;
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    if !object.harvester
        || !entity
            .miner
            .is_some_and(|miner| miner.is_harvesting_at_rest())
        || entity.warped
        || entity.is_warped_out()
        || entity.is_warping_in()
        || (rules.ares() && entity.is_under_emp())
    {
        return None;
    }
    let frame = sim.session().binary_frame();
    let facing = entity.primary_facing;
    let counter = entity.body_frame_counter.get();
    match gather_animation(rules, object, sim, entity) {
        Ok(Some((anim, frames_per_dir))) => {
            let (type_id, palette_context) = anim
                .map_or((HARVEST_OVERLAY_IMAGE, ShpPaletteContext::Legacy), |anim| {
                    (anim, ShpPaletteContext::Harvest)
                });
            return Some(HarvestOverlay {
                type_id,
                palette_context,
                frame: oregath_frame(counter, frame, facing, frames_per_dir)?,
            });
        }
        Ok(None) => {}
        Err(error) => {
            // A cell whose resource art cannot resolve is outside the custom
            // selection: the native hook's `GetContainedTiberiumIndex` would
            // answer -1 and still draw OREGATH.SHP, so keep the stock overlay.
            log::warn!("Cannot read the ore gathering cell: {error}");
        }
    }
    Some(HarvestOverlay {
        type_id: HARVEST_OVERLAY_IMAGE,
        palette_context: ShpPaletteContext::Legacy,
        frame: oregath_frame(counter, frame, facing, STOCK_GATHER_FRAMES_PER_DIR)?,
    })
}

/// Phobos' `UnitClass_DrawIt_OreGath @ 0x73D223` selection: the cell's
/// `GetContainedTiberiumIndex @ 0x00485010` indexes `OreGathering.Tiberiums=`,
/// and the slot it answers picks the animation and its frames per facing. An
/// empty `Tiberiums=` list means slot 0 for every resource; an empty `Anims=`
/// list keeps OREGATH.SHP and only takes the custom frame count. `None` means
/// the cell holds no resource, which leaves the stock draw.
fn gather_animation<'a>(
    rules: &'a crate::rules::ruleset::RuleSet,
    object: &'a crate::rules::object_type::ObjectType,
    sim: &crate::sim::world::Simulation,
    entity: &crate::app::presentation::frame::ObjectRecord,
) -> Result<Option<(Option<&'a str>, i32)>, crate::rules::overlay_types::TiberiumImageError> {
    if !rules.phobos() {
        return Ok(None);
    }
    let gathering = object.ore_gathering();
    let Some(grid) = sim.overlay_grid() else {
        return Ok(None);
    };
    let Some(resource) = crate::sim::tiberium::tiberium_cell_view(
        grid,
        rules.overlay_registry(),
        &rules.tiberium_types,
        (entity.position.rx(), entity.position.ry()),
    )?
    else {
        return Ok(None);
    };
    Ok(gather_slot(gathering, i32::from(resource.tiberium_type.0)))
}

/// Select the Phobos gather-overlay slot for a resource index. An empty
/// `Tiberiums=` list means slot 0 for every resource; a missing slot keeps the
/// stock image, and a missing or non-positive `FramesPerDir=` entry keeps the
/// stock 15-frame row.
fn gather_slot<'a>(
    gathering: &'a crate::rules::object_type::PhobosOreGathering,
    tiberium_index: i32,
) -> Option<(Option<&'a str>, i32)> {
    let slot = if gathering.tiberiums.is_empty() {
        0
    } else {
        gathering
            .tiberiums
            .iter()
            .position(|index| *index == tiberium_index)?
    };
    let anim = gathering.anims.get(slot).map(String::as_str);
    let frames = gathering
        .frames_per_dir
        .get(slot)
        .filter(|frames| **frames > 0)
        .copied()
        .unwrap_or(STOCK_GATHER_FRAMES_PER_DIR);
    Some((anim, frames))
}

/// The gather overlay's frame (`0x0073D1E2..0x0073D273`): `(Foot+0x538 + Frame)
/// % frames`, a signed remainder, in the row
/// `7 - ((((Current >> 12) + 1) >> 1) & 7)` of the body facing (`+0x388`),
/// `frames` frames to a row. A negative index draws nothing.
fn oregath_frame(
    body_frame_counter: u32,
    frame: u32,
    body_facing: u16,
    frames_per_dir: i32,
) -> Option<u16> {
    let within = (body_frame_counter as i32).wrapping_add(frame as i32) % frames_per_dir;
    let row = 7 - i32::from(crate::util::direction_tables::dir_from_facing16(
        body_facing,
    ));
    u16::try_from(row * frames_per_dir + within).ok()
}

/// `UnitClass::DrawIt`'s OREGATH point (`0x0073D122..0x0073D1D6`): the render
/// coordinate (vt+0xAC, a unit's Location) moved 30 leptons (double
/// `0x007F61D0`) along its body facing rounded to eight directions,
/// `(((Current >> 12) + 1) >> 1) << 13` (`0x0073D134..0x0073D145`), then
/// projected by `CoordsToClient2` (`0x0073D1D6`). The step is Walk's
/// instruction for instruction, with 30 for its speed.
fn harvest_arm_screen_position(
    entity: &crate::app::presentation::frame::ObjectRecord,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) -> (f32, f32) {
    let current = entity.primary_facing;
    // `MOVSX` takes the low word, so a heading from 0xF000 rounds up to north.
    let eighth = u16::from(crate::util::direction_tables::dir_from_facing16(current)) << 13;
    crate::render::locomotor_visual::facing_step_screen_position(entity, eighth, 30, high_terrain)
}

/// Emit the harvest overlay sprite [`harvest_overlay`] selected (OREGATH.SHP,
/// or a Phobos `OreGathering.Anims=` type's loaded Shape) on the arm point `arm`
/// ([`harvest_arm_screen_position`]), using the selected type's atlas identity.
/// `depth_xyz` is the body's Foot depth point: DrawIt hands the overlay the
/// body's own Z adjustment.
fn emit_harvest_overlay(
    match_state: PresentationMatch<'_>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    overlay: &HarvestOverlay<'_>,
    arm: (f32, f32),
    z: u8,
    tint: [f32; 3],
    brightness: i32,
    depth_xyz: [i32; 3],
) -> Option<(usize, SpriteInstance)> {
    let sprite_atlas = match_state.match_presentation.atlases().sprite_atlas()?;
    let key = ShpSpriteKey {
        palette_context: overlay.palette_context,
        type_id: overlay.type_id.into(),
        facing: 0,
        frame: overlay.frame,
        house_color: HouseColorIndex::default(),
    };
    let entry = sprite_atlas.get(&key)?;
    let page = entry.page as usize;
    let (_, draw_y) = arm;
    let depth_y: f32 = draw_y + entry.offset_y + entry.pixel_size[1];
    let depth: f32 = compute_sprite_depth(&match_state.match_presentation, depth_y, z);
    let unit_z_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        match_state
            .match_presentation
            .frame(&match_state.sim_runtime)
            .as_deref(),
        entity,
        false,
        Some(depth_xyz),
    );
    Some((
        page,
        harvest_overlay_instance(entry, arm, depth, tint, brightness, unit_z_adjust),
    ))
}

/// Build the `OREGATH.SHP` sprite instance at `arm` with hardcoded opaque
/// Z-read-only draw state (`DrawState::default()`), global ANIM palette light,
/// and the unit's Z adjustment minus 2 on the ground-flat gradient.
fn harvest_overlay_instance(
    entry: &ShpSpriteEntry,
    (draw_x, draw_y): (f32, f32),
    depth: f32,
    tint: [f32; 3],
    brightness: i32,
    unit_z_adjust: i32,
) -> SpriteInstance {
    SpriteInstance {
        position: [draw_x + entry.offset_x, draw_y + entry.offset_y],
        size: entry.pixel_size,
        uv_origin: entry.uv_origin,
        uv_size: entry.uv_size,
        source_palette: entry.source_palette,
        depth,
        tint,
        palette_light: crate::render::palette_light::PaletteLight::plain(53, brightness),
        alpha: 1.0,
        draw_state: DrawState::default(),
        ..harvest_overlay_depth(unit_z_adjust)
    }
}

/// OREGATH's Z terms: ground-flat gradient at the unit's Z adjustment minus 2.
fn harvest_overlay_depth(unit_z_adjust: i32) -> SpriteInstance {
    SpriteInstance {
        z_adjust: unit_z_adjust.wrapping_add(SHP_DRAW_Z_ADJUST_PX) as f32,
        z_gradient: pack_z_gradient(ZGradient::Flat, false),
        ..Default::default()
    }
}

/// Native VXL blits walk entry 2 with the Foot adjustment supplied by the
/// shared production adapter. Hull, turret and barrel retain one composite seed.
const VOXEL_Z_GRADIENT: u32 = pack_z_gradient(ZGradient::Vertical, false);

/// Units always reach the screen through their view-clipped composite blit;
/// aircraft draw through the unclipped cached RLE walker on cache hits and the
/// view-clipped rectangular blitter on misses or uncached draws.
const fn voxel_body_z_gradient(
    category: EntityCategory,
    bit_blit: bool,
    bridge_split: bool,
) -> u32 {
    if matches!(category, EntityCategory::Unit) || bit_blit {
        pack_voxel_z_gradient(ZGradient::Vertical, bridge_split)
    } else {
        VOXEL_Z_GRADIENT
    }
}

/// Cached voxel shadows (hits and cached misses alike) blit through the
/// unclipped RLE walker; only uncached shadows blit through the view-clipped
/// rectangular blitter.
const fn voxel_shadow_z_gradient(uncached_bit_blit: bool) -> u32 {
    if uncached_bit_blit {
        pack_voxel_z_gradient(ZGradient::Vertical, false)
    } else {
        VOXEL_Z_GRADIENT
    }
}

/// Map a HouseColorIndex to the per-house ramp row index in PaletteSet's
/// house_ramp_tex. Row 0 is the no-remap fallback (mirrors the theater
/// palette's [16, 32) range); civilian/neutral units (`NO_REMAP`) map to
/// row 0. Real players occupy rows 1..N (the +1 reserves row 0).
pub(super) fn house_color_to_remap_row(hc: HouseColorIndex) -> u32 {
    if hc == house_colors::NO_REMAP {
        0
    } else {
        (hc.0 as u32) + 1
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;
    use crate::app::presentation::frame::ObjectRecord;
    use crate::render::unit_atlas::PoseTilt;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::timer::CdTimer;
    use crate::sim::world::Simulation;

    /// Phobos `HeightShadowScaling=`: a `Fly` aircraft divides by
    /// `FlightLevel=`, a Rocket's shadow never scales, a `Jumpjet` unit divides
    /// by `JumpjetHeight=`, and another Unit's shadow only scales above 208
    /// leptons, by the global `CruiseHeight=`.
    #[test]
    fn height_shadow_scaling_picks_the_phobos_arm() {
        use crate::rules::art_data::ArtRegistry;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        let art = IniFile::from_str(
            "[PLANE]\nVoxel=yes\n[PLANE_HI]\nImage=PLANE\nShadowSizeCharacteristicHeight=1000\n\
             [ROCKET]\nVoxel=yes\n[JJ]\nVoxel=yes\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[AudioVisual]\nAirShadowBaseScale=0.5\nHeightShadowScaling=true\n\
                 [JumpjetControls]\nCruiseHeight=400\n\
                 [AircraftTypes]\n0=PLANE\n1=PLANE_HI\n2=ROCKET\n\
                 [PLANE]\nStrength=100\nFlightLevel=2000\n\
                 [PLANE_HI]\nStrength=100\nFlightLevel=2000\n\
                 [ROCKET]\nStrength=100\nFlightLevel=4000\n\
                 [VehicleTypes]\n0=JJ\n\
                 [JJ]\nStrength=100\nJumpjet=yes\nJumpjetHeight=1000\n",
            ),
            &art,
        )
        .unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        assert!(rules.phobos());
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let scale = |type_id: &str, height: i32, arm| {
            shadow_height_scale(Some(&rules), type_id, height, arm)
        };
        assert!((scale("PLANE", 2000, ShadowHeightArm::Fly) - 0.5).abs() < 1e-6);
        assert!(
            (scale("PLANE_HI", 2000, ShadowHeightArm::Fly) - 0.25).abs() < 1e-6,
            "the ART key replaces FlightLevel"
        );
        assert_eq!(scale("ROCKET", 4000, ShadowHeightArm::Unscaled), 1.0);
        assert!((scale("JJ", 1000, ShadowHeightArm::Jumpjet) - 0.5).abs() < 1e-6);
        assert_eq!(scale("JJ", 208, ShadowHeightArm::Lifted), 1.0);
        assert!((scale("JJ", 408, ShadowHeightArm::Lifted) - half).abs() < 1e-6);
    }

    /// OREGATH walks the ground gradient (`0x0073D233`): each row one unit
    /// nearer than the row above, from GetZAdjustment - 2 at its top row.
    #[test]
    fn oregath_steps_one_z_per_row_from_its_top() {
        let depth = harvest_overlay_depth(-15);
        assert_eq!(depth.z_adjust, -17.0);
        let gradient = ZGradient::from_index(depth.z_gradient);
        for row in [0, 1, 2, 23] {
            assert_eq!(
                crate::render::native_z::sprite_row_z(gradient, 100, 24, -17, row),
                crate::render::native_z::DEFAULT_Z - 100 - 17 - row,
            );
        }
    }

    /// OREGATH's row rounds the body facing to eight directions, `0x1000` on
    /// either side of each (`0x0073D1E7..0x0073D1FD`); the frame within the
    /// row is `(Foot+0x538 + Frame) % 15`, signed (`0x0073D25C..0x0073D273`).
    #[test]
    fn oregath_frame_rounds_the_facing_row_and_adds_the_global_frame() {
        assert_eq!(oregath_frame(0, 0, 0x0000, 15), Some(105));
        assert_eq!(oregath_frame(0, 0, 0x0FFF, 15), Some(105));
        assert_eq!(oregath_frame(0, 0, 0x1000, 15), Some(90));
        assert_eq!(oregath_frame(0, 0, 0x2FFF, 15), Some(90));
        assert_eq!(oregath_frame(0, 0, 0x3000, 15), Some(75));
        assert_eq!(oregath_frame(0, 0, 0xEFFF, 15), Some(0));
        assert_eq!(oregath_frame(0, 0, 0xF000, 15), Some(105));
        // (7 + 20) % 15 in row 6.
        assert_eq!(oregath_frame(7, 20, 0x2000, 15), Some(102));
        // A negative sum leaves a negative remainder, which row 0 cannot hold.
        assert_eq!(oregath_frame(u32::MAX - 20, 0, 0xE000, 15), None);
    }

    /// Phobos' `OreGathering.Tiberiums=`, `Anims=` and `FramesPerDir=` are
    /// parallel lists; an empty tiberium list selects slot 0, a missing slot
    /// keeps the stock image, and a missing or non-positive frame count keeps
    /// the literal 15.
    #[test]
    fn gather_slot_follows_the_phobos_parallel_lists() {
        use crate::rules::object_type::PhobosOreGathering;

        let two = PhobosOreGathering {
            anims: vec!["A".into(), "B".into()],
            tiberiums: vec![0, 2],
            frames_per_dir: vec![10, 20],
        };
        assert_eq!(gather_slot(&two, 0), Some((Some("A"), 10)));
        assert_eq!(gather_slot(&two, 2), Some((Some("B"), 20)));
        assert_eq!(gather_slot(&two, 1), None);

        let every_resource = PhobosOreGathering {
            anims: vec!["A".into()],
            tiberiums: Vec::new(),
            frames_per_dir: Vec::new(),
        };
        assert_eq!(
            gather_slot(&every_resource, 7),
            Some((Some("A"), STOCK_GATHER_FRAMES_PER_DIR))
        );

        let missing_anim = PhobosOreGathering {
            anims: Vec::new(),
            tiberiums: vec![0],
            frames_per_dir: vec![8],
        };
        assert_eq!(
            gather_slot(&missing_anim, 0),
            Some((None, 8)),
            "an absent Anims= entry keeps OREGATH.SHP but takes the slot's frames"
        );

        let non_positive = PhobosOreGathering {
            anims: vec!["A".into()],
            tiberiums: vec![0],
            frames_per_dir: vec![0],
        };
        assert_eq!(
            gather_slot(&non_positive, 0),
            Some((Some("A"), STOCK_GATHER_FRAMES_PER_DIR)),
            "a zero frame count falls back instead of dividing by zero"
        );
    }

    /// Phobos' `UnitClass_DrawIt_OreGath @ 0x73D223` keeps the same row and
    /// signed remainder with `OreGathering.FramesPerDir=` in place of the
    /// literal 15.
    #[test]
    fn oregath_frame_uses_the_custom_frames_per_facing_row() {
        assert_eq!(oregath_frame(0, 0, 0x0000, 10), Some(70));
        assert_eq!(oregath_frame(3, 24, 0x0000, 10), Some(77));
        // The same facing at the stock count lands in a different row.
        assert_eq!(oregath_frame(0, 0, 0x0000, 15), Some(105));
    }

    /// All51 active RGB565 rows execute original Unit73BF7B..73C166.
    /// Production Rules readers supply the stock table and per-row Iron index;
    /// the same material phase used by build_unit_instances must preserve the
    /// native intensity, palette rows and low16 caller/Iron/Berserk OR word.
    /// Native formats0/1 remain outside the active RGB565 renderer's scope.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn the_curtain_arm_matches_native() {
        let oracle: serde_json::Value =
            serde_json::from_str(crate::test_fixture::text("tools/superweapon_oracle.json"))
                .unwrap();
        let rows = oracle["curtain_draw_arm"].as_array().unwrap();
        assert_eq!(rows.len(), 55);
        let int = |value: &serde_json::Value| value.as_i64().unwrap() as i32;
        let mut sim = Simulation::new();
        let tint = [0.6, 0.9, 1.2];
        let mut rules_by_iron_index = std::collections::BTreeMap::new();
        for index in [0, 4, 9] {
            let patch = crate::rules::ini_parser::IniFile::from_str(&format!(
                "[AudioVisual]\nIronCurtainColor={index}\n"
            ));
            let Some(battle) =
                crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
                    "XMP03T4.MAP",
                    &patch,
                )
            else {
                return;
            };
            rules_by_iron_index.insert(index, battle.rules);
        }
        // The patch adds no Ares key, so the three fixtures share one answer.
        let ares = rules_by_iron_index[&0].ares();
        let mut compared = 0;
        for row in rows {
            if int(&row["pixel_format"]) != 2 {
                continue;
            }
            // Ares 1004CEA0 (hook 0x73C143) replaces the stock deactivated
            // halving with the DeactivateDim factors, which
            // `unit_light_tests::ares_deactivate_dims_replace_the_stock_unit_halving`
            // checks; these rows record the stock halving.
            if ares && row["deactivated"].as_bool().unwrap() {
                continue;
            }
            let mut unit = GameEntity::test_default(1, "HTNK", "Russians", 10, 10);
            unit.berserk_mut()
                .set_active_for_test(row["berzerk"].as_bool().unwrap());
            let mut status = crate::sim::entity_store::HotStatus::default();
            status
                .deactivated_mut_for_test()
                .set_for_test(row["deactivated"].as_bool().unwrap());
            unit.set_invulnerability(Some(
                crate::sim::superweapon::invulnerability::InvulnerabilityState::with_tint(
                    CdTimer::from_raw(int(&row["curtain"][0]), int(&row["curtain"][1])),
                    crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
                    u8::try_from(int(&row["stage"])).unwrap(),
                    CdTimer::from_raw(int(&row["tint"][0]), int(&row["tint"][1])),
                ),
            ));
            let record = ObjectRecord::of_test_in_with_hot(
                &unit,
                crate::sim::movement::FacingClass::default(),
                status,
                None,
                crate::rules::ruleset::RuleSet::empty_for_test(),
            )
            .with_flashing_frames_for_test(int(&row["flash"]));
            let intensity = int(&row["intensity"]);
            let light =
                crate::render::palette_light::PaletteLight::color_scheme([1000; 3], intensity)
                    .with_colour_word(int(&row["word"]) as u16);
            sim.session_mut_for_test()
                .set_binary_frame_for_test(int(&row["frame"]) as u32);
            let (lit_tint, lit) = crate::app::presentation::lighting::techno_effect_light(
                &record,
                tint,
                light,
                &sim,
                None,
                crate::app::presentation::lighting::TechnoDraw::Voxel,
            );
            let (lit_tint, lit) = crate::app::presentation::lighting::unit_voxel_effect_light(
                &record,
                lit_tint,
                lit,
                Some(&rules_by_iron_index[&int(&row["iron_color"])]),
                &sim,
                sim.session().binary_frame(),
            );
            let out = int(&row["out_intensity"]);
            assert_eq!(lit.brightness(), out, "{row}");
            assert_eq!(lit.rows(), light.rows(), "{row}");
            let ratio = out as f32 / intensity as f32;
            assert_eq!(lit_tint, tint.map(|channel| channel * ratio), "{row}");
            assert_eq!(
                u64::from(lit.colour_word()),
                row["out_word"].as_u64().unwrap() & 0xFFFF,
                "{row}"
            );
            compared += 1;
        }
        assert_eq!(compared, if ares { 49 } else { 51 });
    }

    #[test]
    fn jumpjet_unit_shadow_admission_matches_original_gates_across_bands() {
        let fixture = crate::test_fixture::json("tools/voxel_oracle/unit_shadow.json");
        for row in fixture["callers"].as_array().unwrap() {
            let mut entity = GameEntity::test_default(1, "ZEP", "Russians", 10, 10);
            entity.set_category_for_test(EntityCategory::Unit);
            entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Jumpjet));
            let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
            cloak.set_state_for_test(row["input"]["cloak"].as_i64().unwrap_or(0) as i32);
            entity.set_cloak_for_test(Some(Box::new(cloak)));
            if row["input"]["sinking"].as_bool().unwrap_or(false) {
                continue;
            }
            for band in [
                EntityDrawBand::Ground,
                EntityDrawBand::Air,
                EntityDrawBand::Top,
            ] {
                assert_eq!(
                    unit_shadow_admitted(
                        &ObjectRecord::of_test(&entity),
                        row["input"]["no_shadow"].as_bool().unwrap_or(false),
                        band
                    ),
                    row["draw_admitted"].as_bool().unwrap(),
                    "{row}"
                );
            }
        }
    }

    #[test]
    fn fly_body_draw_uses_the_executed_secondary_facing_cache_key() {
        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/voxel_oracle/aircraft_shadow.json",
        ))
        .unwrap();
        let mut compared = 0;
        for case in fixture["callers"].as_array().unwrap() {
            let Some(native_key) = case["body_cache_key"].as_u64() else {
                continue;
            };
            let input = &case["input"];
            let mut entity = GameEntity::test_default(1, "ORCA", "Americans", 10, 10);
            entity.set_category_for_test(EntityCategory::Aircraft);
            entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));
            let mut body_facing = crate::sim::movement::FacingClass::default();
            body_facing.snap(input["primary"].as_u64().unwrap() as u16, 0);
            entity.ensure_fly_secondary_facing(body_facing);
            entity
                .barrel_facing
                .as_mut()
                .unwrap()
                .snap(input["secondary"].as_u64().unwrap() as u16, 0);
            assert_eq!(
                crate::render::vxl_raster::voxel_facing_step_u16(
                    crate::app::presentation::render_pose::RenderPose::read(
                        &entity,
                        body_facing.current(0),
                        false,
                        0,
                        0,
                        crate::render::locomotor_visual::HighTerrainLift::Native,
                        false,
                    )
                    .body
                ) * 8,
                native_key as u8,
                "{input}"
            );
            compared += 1;
        }
        assert_eq!(compared, 4);
    }

    /// A missile draws its plain facing while CurrentPitch is zero and Rocket
    /// Draw_Matrix's pitched pose once Move_To sets it, in any band and ahead
    /// of the turret split.
    #[test]
    fn a_rocket_takes_its_pitched_pose_once_move_to_sets_its_pitch() {
        use crate::rules::missile_spawn::MissileSpawnRules;
        use crate::sim::components::DriveCoord;
        use crate::sim::movement::rocket_movement::move_to;
        let blocks = MissileSpawnRules::default();
        let destination = DriveCoord {
            x: 2560,
            y: 0,
            z: 0,
        };
        let launched = |block| {
            let mut entity = GameEntity::test_default(1, "V3ROCKET", "Russians", 0, 0);
            entity.set_category_for_test(EntityCategory::Aircraft);
            let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Rocket);
            let rocket = locomotor.rocket_runtime_mut().expect("a Rocket payload");
            assert_eq!(rocket.draw_pitch().to_bits(), 0);
            move_to(rocket, block, destination, 0);
            entity.locomotor = Some(locomotor);
            entity
        };
        // The constructor's V3 block starts at PitchInitial 0.
        let level = launched(&blocks.v3);
        assert_eq!(
            body_draw(
                &ObjectRecord::of_test(&level),
                EntityDrawBand::Top,
                false,
                false
            ),
            BodyDraw::Composite
        );
        // Its CMisl block starts vertical: PitchInitial 1 quarter turn.
        let raised = launched(&blocks.cmisl);
        let pitch = raised
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.rocket_runtime())
            .map(|rocket| rocket.draw_pitch())
            .unwrap();
        assert!((pitch - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        for band in [EntityDrawBand::Top, EntityDrawBand::Ground] {
            for turret_parts in [false, true] {
                assert_eq!(
                    body_draw(&ObjectRecord::of_test(&raised), band, false, turret_parts),
                    BodyDraw::Pose(PoseTilt::Rocket(pitch))
                );
            }
        }
    }

    #[test]
    fn a_restored_ship_draws_its_slope_at_the_committed_frame() {
        let mut sim = Simulation::with_seed(0);
        sim.session_mut_for_test().set_binary_frame_for_test(51);
        let mut entity = GameEntity::test_default(1, "SHIP", "Americans", 0, 0);
        entity.set_owner_for_test(sim.intern("Americans"));
        entity.set_type_ref_for_test(sim.intern("SHIP"));
        entity.locomotor = Some(LocomotorState::for_test_kind_at_frame(
            LocomotorKind::Ship,
            40,
        ));
        let slope = entity
            .locomotor
            .as_mut()
            .unwrap()
            .active_slope_transition_mut()
            .unwrap();
        slope.snap(4, 40);
        slope.sample_process_entry(9, 49);
        sim.entities_mut_for_test().insert(entity);

        let bytes = GameSnapshot::save(&sim, 1, 2, "slope display selector", 3);
        let restored = GameSnapshot::load(&bytes)
            .expect("current slope snapshot")
            .into_simulation_for_test();
        assert_eq!(restored.session().binary_frame(), 51);
        // MainTick draws (0x004F4480) before Logic (0x0055DC9E) and counts
        // the frame after it (0x0055DE7E): the picture of processed frame 50
        // reads the ramp timer (0x004AF9B0) at frame 51.
        assert_eq!(
            locomotor_render_slope_state(
                crate::app::presentation::frame::PresentationFrame::of_test(
                    &restored,
                    crate::rules::ruleset::RuleSet::empty_for_test(),
                )
                .object(1)
                .unwrap(),
            ),
            Some(UnitRenderSlopeState::Transition {
                from_slope: 4,
                to_slope: 9,
                phase_num: 2,
                phase_den: SLOPE_TRANSITION_FRAMES,
            }),
            "session frame 51 draws two thirds through a timer started at 49"
        );
    }

    /// A lifted (Hover / Jumpjet / falling) unit drawn with HD art pictures
    /// pushes `ShpPage` sprites onto `pieces`, which `emit_lifted_unit_shadow`
    /// ignores; keeping the substituted voxel parts in [`LiftedShadowParts`]
    /// preserves the exact mask inputs that native voxel draws produce.
    #[test]
    fn lifted_shadow_mask_uses_substituted_voxel_parts_when_hd_pictures_replace_body() {
        let anchor = [200.0, 300.0];
        let body_entry = UnitSpriteEntry {
            uv_origin: [0.1, 0.2],
            uv_size: [0.25, 0.25],
            pixel_size: [34.0, 22.0],
            offset_x: -17.0,
            offset_y: -14.0,
            native_draw_bounds: None,
            page: 2,
        };
        let turret_entry = UnitSpriteEntry {
            uv_origin: [0.4, 0.5],
            uv_size: [0.2, 0.2],
            pixel_size: [31.0, 28.0],
            offset_x: -15.0,
            offset_y: -25.0,
            native_draw_bounds: None,
            page: 3,
        };
        let mut substituted = LiftedShadowParts::default();
        substituted.push(
            UnitTextureSource::Stable(body_entry.page),
            body_entry,
            [
                anchor[0] + body_entry.offset_x,
                anchor[1] + body_entry.offset_y,
            ],
            anchor,
        );
        substituted.push(
            UnitTextureSource::Stable(turret_entry.page),
            turret_entry,
            [
                anchor[0] + turret_entry.offset_x + 2.0,
                anchor[1] + turret_entry.offset_y - 3.0,
            ],
            anchor,
        );
        let hd_pieces = vec![ObjectPieceInstance {
            target: ObjectTexture::ShpPage(9),
            render_z: RenderZPolicy::ReadOnly,
            instance: SpriteInstance::default(),
        }];
        let native_pieces = vec![
            ObjectPieceInstance {
                target: ObjectTexture::UnitAtlasPage(body_entry.page),
                render_z: RenderZPolicy::ReadOnly,
                instance: SpriteInstance {
                    position: [
                        anchor[0] + body_entry.offset_x,
                        anchor[1] + body_entry.offset_y,
                    ],
                    size: body_entry.pixel_size,
                    uv_origin: body_entry.uv_origin,
                    uv_size: body_entry.uv_size,
                    ..Default::default()
                },
            },
            ObjectPieceInstance {
                target: ObjectTexture::UnitAtlasPage(turret_entry.page),
                render_z: RenderZPolicy::ReadOnly,
                instance: SpriteInstance {
                    position: [
                        anchor[0] + turret_entry.offset_x + 2.0,
                        anchor[1] + turret_entry.offset_y - 3.0,
                    ],
                    size: turret_entry.pixel_size,
                    uv_origin: turret_entry.uv_origin,
                    uv_size: turret_entry.uv_size,
                    ..Default::default()
                },
            },
        ];

        let from_hd = lifted_shadow_mask_parts(&hd_pieces, substituted, anchor);
        let from_native =
            lifted_shadow_mask_parts(&native_pieces, LiftedShadowParts::default(), anchor);
        assert_eq!(from_hd.len(), 2);
        assert_eq!(from_hd.len(), from_native.len());
        for (hd, native) in from_hd.iter().zip(from_native.iter()) {
            assert_eq!(hd.entry.page, native.entry.page);
            assert_eq!(hd.entry.uv_origin, native.entry.uv_origin);
            assert_eq!(hd.entry.uv_size, native.entry.uv_size);
            assert_eq!(hd.entry.pixel_size, native.entry.pixel_size);
            assert_eq!(hd.point, native.point);
            assert_eq!(hd.posed, native.posed);
        }
        // Without substituted parts, ShpPage pieces yield no voxel shadow parts.
        assert!(
            lifted_shadow_mask_parts(&hd_pieces, LiftedShadowParts::default(), anchor).is_empty()
        );
    }

    #[test]
    fn voxel_view_clip_flag_matches_cached_rle_vs_clipped_bit_blit() {
        use crate::render::native_z::{
            Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG, Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG,
        };

        // Units always composite through the view-clipped rectangular blitter.
        assert_eq!(
            voxel_body_z_gradient(EntityCategory::Unit, false, false)
                & Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG,
            Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG
        );
        assert_eq!(
            voxel_body_z_gradient(EntityCategory::Unit, false, true)
                & (Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG | Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG),
            Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG | Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG
        );

        // Aircraft use the unclipped RLE walker on cache hits and view-clipped
        // blitting only on misses or uncached draws.
        assert_eq!(
            voxel_body_z_gradient(EntityCategory::Aircraft, false, false),
            VOXEL_Z_GRADIENT
        );
        assert_eq!(
            voxel_body_z_gradient(EntityCategory::Aircraft, true, false),
            pack_voxel_z_gradient(ZGradient::Vertical, false)
        );

        // Shadows only take the view-clipped blitter when uncached.
        assert_eq!(voxel_shadow_z_gradient(false), VOXEL_Z_GRADIENT);
        assert_eq!(
            voxel_shadow_z_gradient(true),
            pack_voxel_z_gradient(ZGradient::Vertical, false)
        );
    }

    #[test]
    fn draw_voxel_shadow_distinguishes_cached_misses_from_uncached_draws() {
        let key = UnitSpriteKey {
            type_id: "MTNK".into(),
            turret_index: 0,
            facing: 0,
            layer: VxlLayer::Shadow,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        };
        let entry = UnitSpriteEntry {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [24.0, 18.0],
            offset_x: -12.0,
            offset_y: -9.0,
            native_draw_bounds: Some([-12, -9, 24, 18]),
            page: 0,
        };
        let atlas = crate::render::unit_atlas::UnitAtlas::from_test_entries(
            std::collections::HashMap::from([(key.clone(), entry)]),
        );
        let mut images = crate::render::voxel_image_cache::VoxelImageCache::default();
        let image = crate::render::voxel_image_cache::VoxelImageKey::new(
            crate::render::voxel_image_cache::VoxelCache::Shadow,
            key.clone(),
        );
        let cached_drawer = VoxelDrawer::default();
        let uncached_drawer = VoxelDrawer {
            disable_shadow_cache: true,
            ..Default::default()
        };

        // Cached miss stores and blits via the unclipped cached path; hit stays unclipped.
        assert!(!draw_voxel_shadow_in(
            &mut images,
            &atlas,
            cached_drawer,
            Some(image.clone()),
            &key
        ));
        assert!(!draw_voxel_shadow_in(
            &mut images,
            &atlas,
            cached_drawer,
            Some(image.clone()),
            &key
        ));
        // Uncached key or DisableShadowCache=yes blits via the view-clipped blitter.
        assert!(draw_voxel_shadow_in(
            &mut images,
            &atlas,
            cached_drawer,
            None,
            &key
        ));
        assert!(draw_voxel_shadow_in(
            &mut images,
            &atlas,
            uncached_drawer,
            Some(image),
            &key
        ));

        // emit_shadow_stencil propagates native bounds and the view-clip flag.
        let mut pieces = Vec::new();
        emit_shadow_stencil(
            entry,
            UnitTextureSource::Stable(0),
            [100.0, 200.0],
            0.5,
            -3.0,
            DrawState::default(),
            true,
            1.0,
            &mut pieces,
        );
        assert_eq!(pieces.len(), 1);
        assert_eq!(
            pieces[0].instance.z_gradient,
            pack_voxel_z_gradient(ZGradient::Vertical, false)
        );
        assert_eq!(pieces[0].instance.zshape_origin, [191.0, 18.0]);
    }

    #[test]
    fn harvest_overlay_uses_opaque_default_draw_state_and_flat_z() {
        let entry = ShpSpriteEntry {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [20.0, 16.0],
            offset_x: -10.0,
            offset_y: -8.0,
            canvas_rect: [-10.0, -8.0, 20.0, 16.0],
            extended: true,
            page: 0,
            source_palette: 0,
        };
        let instance = harvest_overlay_instance(&entry, (100.0, 200.0), 0.5, [1.0; 3], 1000, -15);
        assert_eq!(instance.draw_state, DrawState::default());
        assert_eq!(instance.position, [90.0, 192.0]);
        assert_eq!(instance.z_adjust, -17.0);
        assert_eq!(instance.z_gradient, pack_z_gradient(ZGradient::Flat, false));
        assert_eq!(
            instance.palette_light,
            crate::render::palette_light::PaletteLight::plain(53, 1000)
        );
    }

    #[test]
    fn locomotor_shadow_uncached_matches_drive_ship_hover_and_tunnel() {
        let make = |kind| {
            let mut unit = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
            unit.locomotor = Some(LocomotorState::for_test_kind(kind));
            ObjectRecord::of_test(&unit)
        };
        let transition = UnitRenderSlopeState::Transition {
            from_slope: 0,
            to_slope: 2,
            phase_num: 1,
            phase_den: SLOPE_TRANSITION_FRAMES,
        };
        let stable = UnitRenderSlopeState::Stable(0);
        let level = [0.0, 0.0];
        let rocking = [0.02, 0.0];

        for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
            let record = make(kind);
            assert!(!locomotor_shadow_uncached(&record, stable, level));
            assert!(locomotor_shadow_uncached(&record, transition, level));
            assert!(locomotor_shadow_uncached(&record, stable, rocking));
        }

        let hover = make(LocomotorKind::Hover);
        assert!(!locomotor_shadow_uncached(&hover, stable, level));
        assert!(!locomotor_shadow_uncached(&hover, transition, level));
        assert!(locomotor_shadow_uncached(&hover, stable, rocking));

        let tunnel = make(LocomotorKind::Tunnel);
        assert!(!locomotor_shadow_uncached(&tunnel, stable, level));
        assert!(!locomotor_shadow_uncached(&tunnel, transition, rocking));
    }

    #[test]
    fn sloped_and_naval_ground_units_produce_pose_masked_shadows() {
        use crate::render::unit_atlas::UnitAtlas;
        let key = |layer, slope_type, frame| UnitSpriteKey {
            type_id: "MTNK".into(),
            turret_index: 0,
            facing: 0,
            layer,
            frame,
            slope_type,
            barrel_pitch: 0,
        };
        let body_key = key(VxlLayer::Body, 0, 0);
        let native_shadow_key = shadow_lookup_key(key(VxlLayer::Shadow, 0, 0), true);
        let atlas = UnitAtlas::from_test_pixel_sprites(vec![
            (body_key.clone(), vec![33; 16], 4, 4),
            (key(VxlLayer::Shadow, 0, 0), vec![1; 36], 6, 6),
            (native_shadow_key, vec![1; 36], 6, 6),
            (key(VxlLayer::Shadow, 2, 0), vec![1; 36], 6, 6),
        ]);
        let body_entry = atlas.get(&body_key).unwrap();
        let pose_cache = std::cell::RefCell::new(VxlPoseFrameCache::default());

        let make_unit = |kind| {
            let mut unit = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
            unit.set_category_for_test(EntityCategory::Unit);
            unit.locomotor = Some(LocomotorState::for_test_kind(kind));
            ObjectRecord::of_test(&unit)
        };

        let flat_drive = make_unit(LocomotorKind::Drive);
        assert!(matches!(
            prepare_ground_unit_shadow(
                &pose_cache,
                0,
                &atlas,
                &flat_drive,
                "MTNK",
                0,
                0,
                false,
                UnitRenderSlopeState::Stable(0),
                EntityDrawBand::Ground,
                [(
                    body_entry,
                    UnitTextureSource::Stable(body_entry.page),
                    [0.0, 0.0]
                )],
            ),
            Some(GroundUnitShadow::Retained)
        ));

        // Sloped Drive and Ship units receive pose-cached body-masked shadows
        // (drawn after body) with the 4x4 body silhouette punched out of the 6x6 shadow.
        let Some(GroundUnitShadow::PoseMasked(sloped_entry)) = prepare_ground_unit_shadow(
            &pose_cache,
            0,
            &atlas,
            &flat_drive,
            "MTNK",
            0,
            2,
            false,
            UnitRenderSlopeState::Stable(2),
            EntityDrawBand::Ground,
            [(
                body_entry,
                UnitTextureSource::Stable(body_entry.page),
                [0.0, 0.0],
            )],
        ) else {
            panic!("expected PoseMasked shadow for sloped Drive unit");
        };
        let sloped_texels = pose_cache.borrow().texels(sloped_entry);
        assert_eq!(sloped_texels.iter().filter(|&&b| b == 0).count(), 16);
        assert_eq!(sloped_texels.iter().filter(|&&b| b != 0).count(), 20);

        let ship = make_unit(LocomotorKind::Ship);
        let Some(GroundUnitShadow::PoseMasked(ship_entry)) = prepare_ground_unit_shadow(
            &pose_cache,
            0,
            &atlas,
            &ship,
            "MTNK",
            0,
            0,
            false,
            UnitRenderSlopeState::Stable(0),
            EntityDrawBand::Ground,
            [(
                body_entry,
                UnitTextureSource::Stable(body_entry.page),
                [0.0, 0.0],
            )],
        ) else {
            panic!("expected PoseMasked shadow for Ship unit");
        };
        let ship_texels = pose_cache.borrow().texels(ship_entry);
        assert_eq!(ship_texels.iter().filter(|&&b| b == 0).count(), 16);
        assert_eq!(ship_texels.iter().filter(|&&b| b != 0).count(), 20);

        // When locomotor slope is still flat Stable(0) while the live cell
        // shadow_slope is already sloped (e.g., smoothed ramp entry or cliff
        // collapse), do not fall into Retained (which only masks slope 0).
        assert!(matches!(
            prepare_ground_unit_shadow(
                &pose_cache,
                0,
                &atlas,
                &flat_drive,
                "MTNK",
                0,
                2,
                false,
                UnitRenderSlopeState::Stable(0),
                EntityDrawBand::Ground,
                [(
                    body_entry,
                    UnitTextureSource::Stable(body_entry.page),
                    [0.0, 0.0]
                )],
            ),
            Some(GroundUnitShadow::PoseMasked(_))
        ));

        let tunnel = make_unit(LocomotorKind::Tunnel);
        assert!(matches!(
            prepare_ground_unit_shadow(
                &pose_cache,
                0,
                &atlas,
                &tunnel,
                "MTNK",
                0,
                0,
                false,
                UnitRenderSlopeState::Stable(0),
                EntityDrawBand::Ground,
                [(
                    body_entry,
                    UnitTextureSource::Stable(body_entry.page),
                    [0.0, 0.0]
                )],
            ),
            Some(GroundUnitShadow::PoseMasked(_))
        ));
    }

    #[test]
    fn phobos_shadow_characteristic_height_resolves_via_object_image() {
        let rules_ini = crate::rules::ini_parser::IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [AudioVisual]\nAirShadowBaseScale=0.5\nHeightShadowScaling=yes\nHeightShadowScaling.MinScale=0.25\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nImage=GTNK\nStrength=300\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        );
        let art_ini = crate::rules::ini_parser::IniFile::from_str(
            "[GTNK]\nVoxel=yes\nShadowSizeCharacteristicHeight=1200\n",
        );
        let mut rules =
            crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
                .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        assert!(rules.phobos());
        let expected = rules.phobos_visuals.lifted_height_shadow_scale(600, 1200);
        let fallback_default = rules
            .phobos_visuals
            .lifted_height_shadow_scale(600, rules.general.display_cruise_height);
        assert_ne!(
            expected, fallback_default,
            "fixture must distinguish [GTNK] characteristic height 1200 from default cruise height"
        );
        assert_eq!(
            shadow_height_scale(Some(&rules), "MTNK", 600, ShadowHeightArm::Lifted),
            expected,
            "shadow_height_scale must read ShadowSizeCharacteristicHeight from [GTNK] via Image=GTNK"
        );
    }

    #[test]
    fn unmasked_turret_and_barrel_shadows_emit_independently_before_body_sprites() {
        use crate::render::unit_atlas::UnitAtlas;
        let key = |layer| UnitSpriteKey {
            type_id: "MTNK".into(),
            turret_index: 0,
            facing: 0,
            layer,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        };
        let turret_key = key(VxlLayer::Turret);
        let barrel_key = key(VxlLayer::Barrel);
        let atlas = UnitAtlas::from_test_pixel_sprites(vec![
            (key(VxlLayer::Body), vec![33; 16], 4, 4),
            (key(VxlLayer::Shadow), vec![1; 36], 6, 6),
            (key(VxlLayer::TurretShadow), vec![1; 16], 4, 4),
            (key(VxlLayer::BarrelShadow), vec![1; 16], 4, 4),
        ]);
        let mut unit = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
        unit.set_category_for_test(EntityCategory::Unit);
        unit.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
        let record = ObjectRecord::of_test(&unit);
        let rules_ini = crate::rules::ini_parser::IniFile::from_str(
            "[General]\nPhobos=yes\n[AudioVisual]\nDrawTurretShadow=yes\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nTurret=yes\n",
        );
        let rules = crate::rules::ruleset::RuleSet::from_ini(&rules_ini).unwrap();
        let turret_shadow =
            TurretShadowKeys::for_type(Some(&rules), "MTNK", &turret_key, &barrel_key, || {
                [2.0, -3.0]
            })
            .expect("turret shadow keys");
        let presentation =
            MatchPresentationState::new(crate::app::presentation::state::MatchPresentationInit {
                high_terrain_lift: crate::render::locomotor_visual::HighTerrainLift::Native,
                sidebar_layout_spec: Default::default(),
                tooltips: Default::default(),
                in_game_options: Default::default(),
                target_lines: Default::default(),
                digital_display_enabled: false,
                show_placement_preview: false,
                #[cfg(feature = "phobos")]
                show_flash_on_selecting: false,
                show_power_plant_enhancer_range: false,
                show_weeds_counter: false,
                type_select_use_ifv_mode: false,
                superweapon_sidebar_required_significance: 0,
                software_cursor: None,
                ra2_shell_cursor: None,
            });
        let drawer = VoxelDrawer::default();
        let mut pieces = Vec::new();
        // Pre-body emission emits both TurretShadow and BarrelShadow stencils.
        emit_turret_shadow_sprites(
            &presentation,
            drawer,
            false,
            false,
            0.0,
            &atlas,
            &record,
            100.0,
            100.0,
            0.5,
            DrawState::default(),
            EntityDrawBand::Ground,
            Some(&turret_shadow),
            &mut pieces,
        );
        assert_eq!(
            pieces.len(),
            2,
            "pre-body turret shadow emitter must emit both turret and barrel shadows"
        );
        // Post-body masked shadow emitter emits ONLY the body shadow (1 piece),
        // never re-emitting unmasked turret/barrel shadows over the unit body.
        let body_shadow_start = pieces.len();
        emit_unit_shadow_sprite(
            &presentation,
            drawer,
            false,
            false,
            GroundUnitShadow::Retained,
            false,
            0.0,
            &atlas,
            &record,
            "MTNK",
            0,
            100.0,
            100.0,
            0.5,
            DrawState::default(),
            0,
            EntityDrawBand::Ground,
            &mut pieces,
        );
        assert_eq!(
            pieces.len() - body_shadow_start,
            1,
            "post-body emit_unit_shadow_sprite must emit only the body shadow"
        );
    }
}
