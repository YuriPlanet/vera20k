//! Voxel unit instance builders — per-frame SpriteInstance generation for VXL entities.
//!
//! One visitor resolves the pose and atlas data shared by the body,
//! gun parts, shadows and harvesting overlay.

#[path = "unit_groups.rs"]
mod grouped;
#[path = "unit_harvest.rs"]
mod harvest;
#[path = "unit_shadows.rs"]
mod shadows;
use grouped::{GroupKey, GroupShape};

use harvest::{emit_harvest_overlay, harvest_arm_screen_position, harvest_overlay};
use shadows::{
    GroundShadowDraw, TurretShadowKeys, aircraft_draw_shadow, emit_aircraft_shadow_sprite,
    emit_lifted_unit_shadow, locomotor_shadow_uncached, model_shadow_draw,
    prepare_ground_unit_shadow,
};
#[cfg(all(test, tests_app_presentation_instances))]
use shadows::{has_lifted_unit_shadow, lifted_unit_shadow_pose};

use super::foot_depth::UnitDepth;
use super::helpers::{
    EntityDrawBand, compute_sprite_depth, ground_sort_row, in_view, tactical_entity_admission,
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
use crate::map::voxel_slope::ramp_row;
use crate::render::batch::SpriteInstance;
use crate::render::draw_state::DrawState;
use crate::render::native_z::{ZGradient, pack_voxel_z_gradient, pack_z_gradient};
use crate::render::sprite_atlas::ShpSpriteEntry;
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::unit_atlas::{PoseTilt, UnitImages};
use crate::render::unit_atlas::{
    UnitSpriteEntry, UnitSpriteKey, VxlLayer, canonical_turret_facing, canonical_unit_facing,
};
use crate::render::unit_pose_cache::VxlPoseFrameCache;
use crate::render::voxel_image_cache::{VoxelCache, VoxelImageCache, VoxelImageKey};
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
#[path = "jumpjet_draw_tests.rs"]
mod jumpjet_draw_tests;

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

impl UnitRenderSlopeState {
    /// The ramp table rows these slopes are drawn from (`voxel_slope::ramp_row`).
    fn on_ramp_rows(self, phobos: bool) -> Self {
        match self {
            Self::Stable(slope) => Self::Stable(ramp_row(slope, phobos)),
            Self::Transition {
                from_slope,
                to_slope,
                phase_num,
                phase_den,
            } => Self::Transition {
                from_slope: ramp_row(from_slope, phobos),
                to_slope: ramp_row(to_slope, phobos),
                phase_num,
                phase_den,
            },
        }
    }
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

/// One part retrieved from the voxel atlas or pose cache, along with whether
/// retail blits it through the view-clipped rectangular blitter (cache miss or
/// uncached draw) rather than the unclipped cached RLE walker (cache hit).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct VoxelPartDraw {
    pub entry: UnitSpriteEntry,
    pub source: UnitTextureSource,
    pub bit_blit: bool,
}

/// One slot per layer and facing for the duration of a single display walk.
/// A hit on a keyed image has no raster side effects. Keep both keys because
/// a barrel uses its turret's image record but draws its own frame and pitch.
#[derive(Default)]
struct FrameParts {
    slots: Vec<Option<ResolvedPart>>,
}

struct ResolvedPart {
    key: UnitSpriteKey,
    image: VoxelImageKey,
    generation: u64,
    use_buffer: bool,
    draw: Option<VoxelPartDraw>,
}

impl FrameParts {
    const STEPS: usize = crate::render::vxl_raster::VOXEL_FACING_STEPS as usize;

    fn index(layer: VxlLayer, facing: u8) -> usize {
        let row = match layer {
            VxlLayer::Turret => 1,
            VxlLayer::Barrel => 2,
            VxlLayer::Shadow => 3,
            _ => 0,
        };
        row * Self::STEPS + usize::from(facing / crate::render::vxl_raster::UNIT_FACING_STEP)
    }

    fn slot(&mut self, key: &UnitSpriteKey) -> &mut Option<ResolvedPart> {
        if self.slots.is_empty() {
            self.slots.resize_with(4 * Self::STEPS, || None);
        }
        &mut self.slots[Self::index(key.layer, key.facing)]
    }

    fn stable(
        &mut self,
        poses: &mut VxlPoseFrameCache,
        images: &mut VoxelImageCache,
        atlas: &crate::render::unit_atlas::UnitAtlas,
        live: Option<UnitImages<'_>>,
        drawer: VoxelDrawer,
        image: Option<VoxelImageKey>,
        key: &UnitSpriteKey,
    ) -> Option<VoxelPartDraw> {
        let image = image.filter(|_| !drawer.disable_voxel_cache);
        self.resolve(images, drawer.use_buffer, image, key, |images, image| {
            cached_part_entry(poses, images, atlas, live, drawer, image, key)
        })
    }

    fn resolve(
        &mut self,
        images: &mut VoxelImageCache,
        use_buffer: bool,
        image: Option<VoxelImageKey>,
        key: &UnitSpriteKey,
        render: impl FnOnce(&mut VoxelImageCache, Option<VoxelImageKey>) -> Option<VoxelPartDraw>,
    ) -> Option<VoxelPartDraw> {
        let Some(record) = image else {
            return render(images, None);
        };
        let slot = self.slot(key);
        if let Some(last) = slot
            && last.generation == images.generation()
            && last.use_buffer == use_buffer
            && last.key == *key
            && last.image == record
        {
            return last.draw;
        }
        let draw = render(images, Some(record.clone()));
        // The first draw can be a clipped cache fill. Only subsequent draws
        // take the cached blit. An absent atlas layer stays absent this walk.
        *slot = Some(ResolvedPart {
            key: key.clone(),
            image: record,
            generation: images.generation(),
            use_buffer,
            draw: draw.map(|part| VoxelPartDraw {
                bit_blit: false,
                ..part
            }),
        });
        draw
    }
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
    poses: &mut VxlPoseFrameCache,
    images: &mut VoxelImageCache,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    depth_tested_images: Option<UnitImages<'_>>,
    drawer: VoxelDrawer,
    image: Option<VoxelImageKey>,
    key: &UnitSpriteKey,
) -> Option<VoxelPartDraw> {
    use crate::render::unit_pose_cache::LivePage;
    let (drawn, entry) = atlas_get_with_frame_fallback(atlas, key)?;
    // Entry-only component fixtures have no model and retain their drawer's
    // matching atlas style. Production admission always installs the model.
    let atlas_style = atlas.raster_style(&drawn).unwrap_or(drawer.use_buffer);
    let variant = |poses: &mut VxlPoseFrameCache, depth_tested: bool| {
        let images = depth_tested_images.filter(|_| depth_tested != atlas_style)?;
        poses.render_styled(images, &drawn, depth_tested)
    };
    let live = |poses: &mut VxlPoseFrameCache, render, depth: &mut _, page| {
        poses.render_part(depth_tested_images?, render, depth, &drawn, None, page)
    };
    let size = entry.native_size();
    let (depth_tested, stale, bit_blit) = match image.filter(|_| !drawer.disable_voxel_cache) {
        Some(image) => {
            let mut bit_blit = false;
            let stored = images.draw(
                image,
                drawer.use_buffer,
                key.barrel_pitch,
                size,
                |render, depth| {
                    bit_blit = true;
                    match live(poses, render, depth, LivePage::Retained) {
                        Some((stale, bytes)) => (Some(stale), bytes),
                        None => (
                            None,
                            variant(poses, render.depth_tested).map_or_else(
                                || atlas.pool_bytes(&drawn).unwrap_or(0),
                                |(_, bytes)| bytes,
                            ),
                        ),
                    }
                },
            );
            (stored.depth_tested, stored.stale, bit_blit)
        }
        None => {
            let render = images.render_part(drawer.use_buffer, size);
            let stale = depth_tested_images
                .filter(|_| render.live)
                .and_then(|live| {
                    poses.uncached_body(live, &drawn, images.depth_map(), render.stale)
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
    let (entry, _) = variant(poses, depth_tested)?;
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
    if entity.on_bridge() || entity.category().is_aircraft() {
        return UnitRenderSlopeState::Stable(0);
    }
    let kind = entity.locomotor;
    // `JumpjetLocomotionClass` Draw_Matrix (`0x0054DCC0`) is the facing matrix
    // of `LocomotionClass::Draw_Matrix @ 0x0055A730`, tilted only by its
    // `TiltCrashJumpjet=` arm: a Jumpjet body never takes a cell slope, landed
    // or airborne. Phobos gives a landed one its cell's slope, through the
    // pose's phase above.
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
    if !entity.category().is_aircraft() {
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
            rules,
            native.fly_bank_direction,
        );
        let location = entity.hud.location;
        let xyz = [location.x, location.y, location.z];
        let air = matches!(
            (entity.category(), kind),
            (EntityCategory::Aircraft, Some(LocomotorKind::Fly))
                | (EntityCategory::Unit, Some(LocomotorKind::Jumpjet))
        );
        let surface_vehicle = entity.category().is_unit()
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
                Some(PoseTilt::Fly { angles, .. }) if native.phobos_jumpjet.is_some() => angles,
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
                } else if kind == Some(LocomotorKind::Fly) || native.phobos_jumpjet.is_some() {
                    if native.phobos_jumpjet.is_some()
                        || matches!(native_tilt, Some(PoseTilt::Fly { .. }))
                    {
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
#[cfg(any(test, feature = "test-support"))]
fn voxel_body_light(
    grid: &lighting::CellLightGrid,
    entity: &ObjectRecord,
    own_cell: (u16, u16),
    drawn: Option<crate::sim::components::DriveCoord>,
    rules: &crate::rules::ruleset::RuleSet,
    sim: &crate::sim::world::Simulation,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    voxel_body_light_with_smooth(grid, entity, own_cell, drawn, rules, sim, cells, None)
}

#[allow(clippy::too_many_arguments)]
fn voxel_body_light_with_smooth(
    grid: &lighting::CellLightGrid,
    entity: &ObjectRecord,
    own_cell: (u16, u16),
    drawn: Option<crate::sim::components::DriveCoord>,
    rules: &crate::rules::ruleset::RuleSet,
    sim: &crate::sim::world::Simulation,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    smooth_lift_px: Option<i32>,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    let cell = crate::app::presentation::lighting::body_light_cell(own_cell, drawn);
    let extra_light =
        crate::app::presentation::lighting::body_extra_light_at(entity, drawn, rules, sim, cells);
    (
        vxl_body_tint(grid, cell, entity.category(), extra_light),
        crate::app::presentation::lighting::body_palette_light_with_smooth(
            grid,
            cell,
            extra_light,
            smooth_lift_px,
        ),
    )
}

/// The page has already excluded bridges and side tiles. Use its cell
/// only when the light and depth probes address the same map position.
#[allow(clippy::too_many_arguments)]
fn page_body_light(
    pages: &mut crate::render::foot_depth::gpu::DepthPages,
    depth: &mut UnitDepth,
    light: crate::render::palette_light::PaletteLight,
    grid: &lighting::CellLightGrid,
    own_cell: (u16, u16),
    drawn: Option<crate::sim::components::DriveCoord>,
    [x, y]: [i32; 2],
    lift: Option<i32>,
) -> Option<crate::render::palette_light::PaletteLight> {
    use crate::app::presentation::lighting::{body_cell_light, body_light_cell};
    use crate::render::palette_light::SMOOTH_MODE_LIFT;
    let cell = body_light_cell(own_cell, drawn);
    if (i32::from(cell.0), i32::from(cell.1)) != (x / 256, y / 256)
        || !pages.set_light(depth.terrain_bits, || {
            body_cell_light(grid, cell, lift.is_some())
        })
    {
        return None;
    }
    depth.terrain_bits |= crate::render::foot_depth::gpu::CELL_LIGHT;
    Some(match lift {
        Some(lift) => light.with_smooth(lift, SMOOTH_MODE_LIFT),
        None => light,
    })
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
    renderer: &mut RendererState,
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
        &frame,
        platform,
        renderer,
        screen,
        match_state,
        rules,
        process_assets,
        settings,
        display_order,
        Default::default(),
    ) else {
        return;
    };
    for (entity, band) in super::helpers::drawn_display_entities(&frame) {
        visit(&mut renderer.unit_frame, objects, entity, band, None);
    }
}

/// [`build_unit_instances`] for one Display member with its band: the Unit
/// or voxel object, if it draws. The caller visits the members in Display
/// order, so each voxel render meets the buffers the render before it left
/// ([`crate::render::voxel_image_cache`]). Returns true when the Unit's
/// voxel dispatch also settles the SHP visitor's model choice.
pub(crate) fn unit_visitor<'a>(
    frame: &'a crate::app::presentation::frame::PresentationFrame,
    platform: &'a PlatformState,
    renderer: &RendererState,
    screen: &'a GameScreen,
    match_state: PresentationMatch<'a>,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    process_assets: &'a ProcessAssets,
    settings: &'a RetailOptionsProfile,
    display_order: &'a NativeDisplayOrder,
    tables: crate::render::voxel_groups::VoxelInputs<'a>,
) -> Option<
    impl FnMut(
        &mut crate::app::renderer_state::UnitFrameCaches,
        &mut PlannedObjects,
        &crate::app::presentation::frame::ObjectRecord,
        EntityDrawBand,
        Option<&mut super::shp::ShpVisit<'_>>,
    ) -> bool
    + 'a
    + use<'a>,
> {
    let runtime = match_state.sim_runtime.presentation()?;
    let sim = &runtime.simulation;
    let atlas = match_state.match_presentation.atlases().unit_atlas()?;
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
    let admission =
        super::helpers::tactical_admission(platform, renderer, screen, match_state, settings);
    let (corner, size) = admission.corner_and_size();
    let local_owner =
        crate::app::input::commands::preferred_local_owner_name(&match_state.sim_runtime);
    let local_owner_id = local_owner.as_deref().and_then(|o| sim.interner().get(o));
    let ignore_visibility = match_state.sandbox_full_visibility();
    let smooth_lighting = renderer.smooth_lightmap.is_enabled();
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
        .retain_frame_waterlines(frame);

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
    let mut models = FrameModels::default();
    // Both visitors dispatch a Unit on the same model before water art is
    // substituted. Keep the independent check if the shell supplies other rules.
    let same_rules = rules.is_some_and(|r| std::ptr::eq(r, &runtime.resources.rules));
    // One object's pieces and its cargo's, built here before the object is
    // planned: the pieces' builders read the object's own pieces so far, and
    // the cargo draws first though it is built after the body. That copy into
    // the plan stays; reused for every unit of the draw, it allocates nothing
    // once these have grown.
    let mut pieces = Vec::new();
    let mut cargo_pieces = Vec::new();
    let mut parts = FrameParts::default();
    let mut depth_pages = tables.depth;
    let mut groups = tables.groups;
    let mut templates = crate::util::lookup_hash::LookupMap::<GroupKey, GroupShape>::default();
    let grid = match_state.match_presentation.effects().lighting().grid();
    // The vertex shader can supply just the cell term for a stock,
    // additive body. All such bodies share the same palette and offset.
    let page_light = depth_pages
        .as_ref()
        .filter(|_| same_rules && !runtime.resources.rules.phobos())
        .map(|_| {
            crate::render::palette_light::PaletteLight::color_scheme(
                grid.color_scheme_rgb(),
                runtime.resources.rules.general.extra_unit_light,
            )
        });
    let scene = UnitScene {
        presentation: match_state.match_presentation,
        runtime,
        rules,
        frame,
        images: process_assets
            .manager()
            .map(|assets| atlas.images(assets, rules)),
        atlas,
        clip_height: size[1],
    };
    let mut depth = super::foot_depth::voxel_depths(runtime, frame);
    Some(
        move |caches: &mut crate::app::renderer_state::UnitFrameCaches,
              objects: &mut PlannedObjects,
              entity: &crate::app::presentation::frame::ObjectRecord,
              member_band: EntityDrawBand,
              shp_cargo: Option<&mut super::shp::ShpVisit<'_>>| {
            // One object's pieces: the visited member, or the cargo a Carryall
            // draws inside its own Draw_It (`carried`).
            let scene = &scene;
            let mut draw = |entity: &crate::app::presentation::frame::ObjectRecord,
                            carried: Option<CarriedDraw>,
                            pieces: &mut Vec<ObjectPieceInstance>|
             -> Option<DrawnBody> {
                if !entity.category().is_unit() && !entity.is_voxel() {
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
                    let distant = if entity.category().is_unit() {
                        !admission.contains_world_point(entity.pose.screen)
                            && !motion
                                .painted_anchor(entity.stable_id())
                                .is_some_and(|p| admission.contains_world_point(p))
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
                let phobos = rules.is_some_and(|rules| rules.phobos());
                let mut aircraft_shadow =
                    aircraft_draw_shadow(entity, object_type, terrain, &geometry);
                if let Some(shadow) = &mut aircraft_shadow {
                    shadow.slope = ramp_row(shadow.slope, phobos);
                }
                let mut render_pose = geometry.pose;
                // The array and its field share one bearing, independent of the hull.
                let array = object_type
                    .filter(|object| object.radar_arc < 360)
                    .and_then(|_| {
                        scene
                            .presentation
                            .radar_coverage()
                            .array_pose(entity.stable_id())
                    });
                if let Some((bearing, _)) = array {
                    render_pose.turret = bearing;
                }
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
                    body = BodyDraw::Pose(match tilt {
                        PoseTilt::FlyNormal {
                            pitch,
                            roll,
                            aircraft_pitch,
                        } if render_pose.flight_tilt.is_some() => PoseTilt::Flight {
                            facing: render_pose.body,
                            angles: [pitch, roll, aircraft_pitch],
                        },
                        _ => tilt,
                    });
                } else if matches!(body, BodyDraw::Pose(_)) {
                    body = BodyDraw::Composite;
                }
                let no_shadow = object_type.is_some_and(|object| object.no_shadow);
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
                    })
                    .on_ramp_rows(phobos);
                // Lifted shadows read their own slope at the projected point.
                let shadow_slope = if no_shadow || shadows::has_lifted_unit_shadow(entity) {
                    0
                } else {
                    let slope = unit_shadow_slope(cells.as_ref(), entity.on_bridge(), geometry.xyz);
                    ramp_row(slope, phobos)
                };
                let interp_z = pos.z();
                let draw_state = draw_decision.state;
                // A carried cargo has its Carryall's Location (AircraftClass::
                // AI, SetLocation vt+0x1B4 at `0x004151AA`), so it is lit
                // where its Carryall is drawn.
                let light_at =
                    carried.map_or_else(|| geometry.drawn_point(), |carried| carried.light_at);
                let non_additive_effect =
                    crate::app::presentation::lighting::has_non_additive_effect_light(
                        entity, sim, rules, false, true,
                    );
                let smooth_lift = (smooth_lighting && !non_additive_effect).then(|| {
                    let z_leptons = light_at.map_or(geometry.xyz[2], |c| c.z);
                    let drop = if carried.is_some() && entity.on_carryall {
                        CARRIED_DROP_PIXELS as i32
                    } else {
                        0
                    };
                    let ion_lift = if carried.is_some() {
                        i32::from(entity.ion_blast_lift_pixels())
                    } else {
                        0
                    };
                    crate::util::native_x87::adjust_for_z_standard(z_leptons)
                        + render_pose.visual_lift.round() as i32
                        + ion_lift
                        - drop
                });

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
                let model = models.get(type_str, turret_index, || {
                    let turret_offset = art_reg
                        .and_then(|art| drawn_model_art_entry(art, type_str, model_object))
                        .map_or([0; 3], |entry| {
                            entry.effective_turret_offset(rules.is_some_and(|rules| rules.phobos()))
                        });
                    let (body_frames, turret_frames) =
                        atlas.animation_counts(type_str, turret_index);
                    let voxel = hd_voxels.and_then(|_| rules?.loaded_voxel_model(type_str));
                    // Phobos multi-turret/multi-barrel units can still draw
                    // HD pictures: extra turrets repeat the combined gun
                    // picture, while barrel-level layout requires the pack's
                    // separate turret and barrel pictures (`hd_units`).
                    let phobos_custom_gun = rules.is_some_and(|rules| rules.phobos())
                        && model_object.or(drawn_object).is_some_and(|object| {
                            object.extra_turret_count() > 0
                                || object.extra_barrel_count() > 0
                                || object.barrel_offset() != 0
                                || object.barrel_over_turret().is_some()
                        });
                    let phobos_split_gun = phobos_custom_gun
                        && model_object.or(drawn_object).is_some_and(|object| {
                            object.extra_barrel_count() > 0
                                || object.barrel_offset() != 0
                                || object.barrel_over_turret().is_some()
                        });
                    ModelFacts {
                        fixed_gun: groups.is_some()
                            && turret_index == 0
                            && turret_offset == [0; 3]
                            && rules
                                .and_then(|rules| rules.loaded_voxel_model(type_str))
                                .is_some_and(|m| m.auxiliary().is_some() && m.indexed_count() == 0),
                        rest_pitch: crate::render::vxl_raster::voxel_facing_step_u16(
                            crate::sim::game_entity::unlimbo_barrel_target(
                                model_object.map_or(8, |object| object.fire_angle),
                            ),
                        ) as i8
                            - 8,
                        body_frames,
                        turret_frames,
                        turret_offset,
                        body_pictures: hd_voxels.zip(rules).and_then(|(hd, rules)| {
                            super::hd_units::body_pictures_for(hd, rules, type_str, drawn_object)
                        }),
                        gun_pictures: match hd_voxels.zip(voxel) {
                            Some((hd, voxel))
                                if object_draws_turret_parts(model_object, turret_index) =>
                            {
                                let indexed = object_indexed_turret_count(model_object) > 0;
                                let index = indexed.then_some(turret_index);
                                super::hd_units::gun_pictures(hd, voxel, index, phobos_split_gun)
                            }
                            Some(_) => super::hd_units::GunPictures::NoneNeeded,
                            None => super::hd_units::GunPictures::Missing,
                        },
                    }
                });
                let (anim_frame, mut turret_frame) =
                    animation_frames_with(entity, model.body_frames, || model.turret_frames);
                // Only an articulated radar opts into indexed elevation poses.
                // Other turret animations keep their own frame counter.
                if let Some((_, angle)) = array
                    && let Some(count) = model.turret_frames.filter(|&n| n > 1)
                    && let Some(hva) = rules
                        .and_then(|r| r.loaded_voxel_model(type_str))
                        .and_then(|m| m.auxiliary())
                        .and_then(|part| part.hva())
                    && hva.frame_count == count
                    && hva
                        .section_names
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case("ELEVATION"))
                {
                    turret_frame = super::super::radar_coverage::elevation_frame(angle, count);
                }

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
                let (poses, images) = caches.voxels();
                if let Some(pose) = aircraft_shadow.filter(|_| declared_model.is_none()) {
                    emit_aircraft_shadow_sprite(
                        scene,
                        images,
                        drawer,
                        entity,
                        type_str,
                        anim_frame,
                        pose,
                        geometry.xyz,
                        draw_state,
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
                // VERA-only: HD art's pictures (`hd_units`). A unit on a slope
                // or a pitched Rocket has pictures of its own there; the
                // nearest one ready leans the rest of the way. A tunnelling
                // dig tilt or banked airplane keeps its voxel.
                let level =
                    ground_pose.is_none() && matches!(slope_state, UnitRenderSlopeState::Stable(0));
                let rocket_pitch = match body {
                    BodyDraw::Pose(PoseTilt::Rocket(pitch)) if pitch.is_finite() => Some(pitch),
                    _ => None,
                };
                let use_pictures = model.body_pictures.is_some()
                    && ground_pose.is_none_or(|pose| pose.tunnel_tilt.is_none())
                    && (!matches!(body, BodyDraw::Pose(_)) || rocket_pitch.is_some());
                let tilts = if let Some(pitch) = rocket_pitch.filter(|_| use_pictures) {
                    super::hd_units::rocket_pitches(pitch)
                } else if use_pictures {
                    super::hd_units::picture_tilts(
                        stable_slope_for_key(slope_state),
                        slope_blend_for_render_state(slope_state),
                    )
                } else {
                    [crate::render::hd_voxel::Tilt::Slope(0); 4]
                };
                let lean = |drawn| {
                    if ground_pose.is_none()
                        && matches!(slope_state, UnitRenderSlopeState::Stable(_))
                        && drawn == tilts[0]
                    {
                        return [0.0; 4];
                    }
                    hd_voxels
                        .filter(|_| use_pictures)
                        .and_then(|_| {
                            super::hd_units::slope_affine(
                                drawn,
                                stable_slope_for_key(slope_state),
                                crate::render::vxl_raster::GroundPose {
                                    angles: ground_pose.map_or([0.0, 0.0], |pose| pose.angles),
                                    tunnel_tilt: None,
                                    body_facing: crate::render::vxl_raster::voxel_facing_step_u16(
                                        render_pose.body,
                                    ) * 8,
                                    slope_blend: slope_blend_for_render_state(slope_state),
                                    turret_offset: [0; 3],
                                },
                            )
                        })
                        .unwrap_or_default()
                };
                let picture = |pictures: Option<usize>, tilt, pitch, step, frame| {
                    let (hd, pictures) = hd_voxels.zip(pictures).filter(|_| use_pictures)?;
                    match tilt {
                        crate::render::hd_voxel::Tilt::Slope(0) => {
                            hd.entry(pictures, step, frame, hc)
                        }
                        _ => hd.tilted(pictures, tilt, pitch, step, frame, hc),
                    }
                };
                let body_step = crate::render::vxl_raster::voxel_facing_step(body_facing);
                let body_picture =
                    |tilt| picture(model.body_pictures, tilt, 0, body_step, anim_frame);
                let body_ready = super::hd_units::nearest_ready(tilts, body_picture);
                if use_pictures
                    && !crate::render::hd_art::read_at_once()
                    && let Some(prewarm_pitch) = rocket_pitch.or_else(|| {
                        matches!(entity.details().motion, Some(Motion::Rocket { .. }))
                            .then_some(0.0)
                    })
                {
                    for tilt in super::hd_units::rocket_prewarm(prewarm_pitch) {
                        let _ = body_picture(tilt);
                    }
                }
                // A declared model or replacement picture can use an SHP
                // shader. Only the voxel vertex path reads terrain pages.
                let pages = if declared_model.is_none() && body_ready.is_none() {
                    depth_pages.as_deref_mut()
                } else {
                    None
                };
                let mut unit_depth = depth(entity, geometry.depth_xyz, pages);
                let (tint, palette_light) = if unit_depth.terrain_bits != 0
                    && let Some(light) = page_light
                    && !non_additive_effect
                    && !entity.place.airstrike_tint_active
                    && carried.is_none()
                    && entity.miner.is_none()
                    && draw_state.fx_flags == 0
                    && draw_state.native_selector_bits() == 0
                    && let Some(pages) = depth_pages.as_deref_mut()
                    && let Some(light) = page_body_light(
                        pages,
                        &mut unit_depth,
                        light,
                        grid,
                        (pos.rx(), pos.ry()),
                        light_at,
                        [drawn_x, drawn_y],
                        smooth_lift,
                    ) {
                    // A palette draw ignores the compatibility RGB tint.
                    ([1.; 3], light)
                } else {
                    voxel_body_light_with_smooth(
                        grid,
                        entity,
                        (pos.rx(), pos.ry()),
                        light_at,
                        &runtime.resources.rules,
                        sim,
                        cells.as_ref(),
                        smooth_lift,
                    )
                };
                // Apply flash, curtain and deactivation once to the whole
                // body. The gathering overlay keeps the original light.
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
                let body_light = crate::app::presentation::lighting::apply_paintball_light(
                    entity,
                    sim,
                    &runtime.resources.rules,
                    Some(match_state.match_presentation.effective_house_color_map()),
                    body_light,
                );
                // OREGATH is drawn before the harvester's body and shadow,
                // with hardcoded opaque Z-read-only flags so the harvester
                // hull paints over overlapping gathering pixels.
                if carried.is_none()
                    && entity.miner.is_some()
                    && let Some(overlay) = harvest_overlay(rules, sim, entity)
                    && let Some((page, instance)) = emit_harvest_overlay(
                        scene,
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
                        palette_light,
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

                let mut lifted = if entity.on_carryall {
                    carried.and_then(|_| {
                        if !shadows::unit_shadow_admitted(entity, no_shadow, band) {
                            return None;
                        }
                        let xyz = light_at.map_or(geometry.xyz, |c| [c.x, c.y, c.z]);
                        let mut shadow = shadows::carried_shadow_pose(
                            entity,
                            terrain?,
                            xyz,
                            [center_x, center_y],
                        )?;
                        shadow.slope = ramp_row(shadow.slope, phobos);
                        Some(shadow)
                    })
                } else if declared_model.is_none() {
                    let flat_level = depth_pages
                        .as_ref()
                        .and_then(|pages| pages.flat_level(unit_depth.terrain_bits));
                    shadows::admitted_lifted_shadow(
                        scene, entity, &geometry, no_shadow, band, flat_level,
                    )
                } else {
                    None
                };
                let visible = |p: [f32; 2], rect: [f32; 2]| {
                    in_view(
                        p[0], p[1], rect[0], rect[1], corner[0], corner[1], size[0], size[1], 0.0,
                    )
                };
                let drawn = |seen| DrawnBody {
                    render_pose,
                    sample: geometry.sample.filter(|_| seen),
                    body_point,
                    committed_body_point: [
                        entity.pose.screen[0],
                        entity.pose.screen[1] - entity.pose.visual_lift
                            + geometry.committed_body_offset_y,
                    ],
                    band,
                    light_at,
                };
                let group = |record: &GroupShape, shadow| {
                    record.piece(
                        [center_x, center_y],
                        shadow,
                        draw_state,
                        body_tint,
                        body_light,
                        unit_depth,
                        visible,
                    )
                };
                // The first occurrence must fill the real image cache,
                // including the retained stencil. Only a subsequent draw
                // with the same identity can bypass the part lookups.
                let to_learn = if groups.is_some()
                    && carried.is_none()
                    && declared_model.is_none()
                    && same_rules
                    && model.fixed_gun
                    && level
                    && matches!(body, BodyDraw::Turret { .. })
                    && turret_images_cached(entity, slope_state)
                    && body_ready.is_none()
                    && body_pieces_start == 0
                    && entity.type_ref() == drawer_type
                    && sim.interner().resolve(drawer_type) == type_str
                    && grouped::can_group(scene, entity, drawer, draw_state, unit_depth)
                    && grouped::stable_shadow(
                        entity,
                        lifted.as_ref(),
                        band,
                        no_shadow,
                        shadow_slope,
                        slope_state,
                        render_pose.angles,
                        rules,
                    ) {
                    let key = GroupKey::new(
                        images.generation(),
                        drawer_type,
                        (anim_frame, turret_frame),
                        body_facing,
                        render_pose.turret,
                        lifted.as_ref(),
                    );
                    let anchor = lifted.as_ref().map_or([center_x, center_y], |s| s.anchor);
                    if let Some(record) = templates.get(&key) {
                        let (piece, seen) = group(record, anchor);
                        pieces.push(piece);
                        return Some(drawn(seen));
                    }
                    Some((key, anchor))
                } else {
                    None
                };
                let mut ground_stencil = None;
                // Whether HD art's picture stands in for the voxel body.
                let mut pictured = false;
                if let Some(declared) = declared_model {
                    let (turret_facing, barrel_elevation) = match body {
                        BodyDraw::Turret { .. } => (render_pose.turret, render_pose.barrel),
                        _ => (render_pose.body, render_pose.barrel),
                    };
                    let shadow = model_shadow_draw(
                        scene,
                        entity,
                        [type_str, sim.interner().resolve(entity.type_ref())],
                        no_shadow,
                        band,
                        aircraft_shadow.as_ref(),
                        lifted.take(),
                        &geometry,
                        unit_depth.z_adjust,
                        body_facing,
                        shadow_slope,
                        [center_x, center_y],
                    );
                    super::model_units::emit_model_unit(
                        scene,
                        caches.models_mut(),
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
                            radar: array,
                            barrel_pitch: crate::render::vxl_raster::voxel_facing_step_u16(
                                barrel_elevation,
                            ) as i8
                                - 8,
                            turret_offset: model.turret_offset,
                            gun: u32::try_from(turret_index).ok(),
                        },
                        super::model_units::ModelUnitDraw {
                            entity,
                            type_id: type_str,
                            center: body_point,
                            depth: unit_depth,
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
                    let image = extra.map(|extra| VoxelImageKey {
                        cache: VoxelCache::Body,
                        sprite: key.clone(),
                        extra,
                    });
                    let rocket_picture = rocket_pitch.and_then(|pitch| {
                        let (picture, drawn_tilt) = body_ready?;
                        let affine = super::hd_units::rocket_affine(drawn_tilt, pitch, body_facing)
                            .unwrap_or_default();
                        Some((picture, affine))
                    });
                    pictured = rocket_picture.is_some();
                    emit_pose_sprite(
                        scene,
                        poses,
                        images,
                        &geometry,
                        unit_depth,
                        pieces,
                        entity,
                        drawer,
                        image,
                        &key,
                        tilt,
                        rocket_picture,
                        body_point,
                        interp_z,
                        body_tint,
                        body_light,
                        draw_state,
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
                    // Hull and turret in the same tilt.
                    let (pictures, picture_affine) =
                        super::hd_units::nearest_ready(tilts, |tilt| {
                            super::hd_units::turret_pictures(
                                body_picture(tilt),
                                model.gun_pictures,
                                |gun| {
                                    let pitch = model.rest_pitch;
                                    picture(Some(gun), tilt, pitch, gun_step, turret_frame)
                                },
                            )
                        })
                        .map_or((None, [0.0; 4]), |(pictures, tilt)| {
                            (Some(pictures), lean(tilt))
                        });
                    pictured = pictures.is_some();
                    ground_stencil = emit_turret_unit_sprites(
                        scene,
                        &mut parts,
                        poses,
                        images,
                        pictures,
                        no_shadow,
                        &geometry,
                        unit_depth,
                        drawer,
                        model.turret_offset,
                        entity,
                        type_str,
                        body_facing,
                        turret_facing,
                        turret_index,
                        barrel_elevation,
                        center_x,
                        center_y,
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
                        picture_affine,
                        render_pose.recoil,
                        entity.recoil_extra.as_deref(),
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
                    let image = VoxelImageKey::new(VoxelCache::Body, key.clone());
                    if let Some(VoxelPartDraw {
                        entry,
                        source: texture_source,
                        bit_blit,
                    }) = voxel_part_entry(
                        scene,
                        &mut parts,
                        poses,
                        images,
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
                        let voxel_adjust = unit_depth.z_adjust as f32;
                        let ground_shadow = prepare_ground_unit_shadow(
                            poses,
                            images.flushes(),
                            atlas,
                            entity,
                            type_str,
                            body_facing,
                            shadow_slope,
                            no_shadow,
                            slope_state,
                            band,
                            body_ready.is_some(),
                            [(
                                entry,
                                texture_source,
                                [body_point[0] - center_x, body_point[1] - center_y],
                            )],
                        );
                        let shadow = GroundShadowDraw {
                            shadow: ground_shadow,
                            atlas,
                            drawer,
                            posed: false,
                            shadow_uncached: locomotor_shadow_uncached(
                                entity,
                                slope_state,
                                render_pose.angles,
                            ),
                            anchor: [center_x, center_y],
                            depth,
                            voxel_adjust,
                            draw_state,
                        };
                        shadow.before_body(images, None, pieces);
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
                        let (composite_rect, split) = bounds.depth_rect(unit_depth.split);
                        let z_gradient = voxel_body_z_gradient(entity.category(), bit_blit, split);
                        let body_draw_state = if crate::render::native_z::unit_composite(z_gradient)
                        {
                            scene.body_state(entity, draw_state, bounds)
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
                        // VERA-only: HD art's picture of the body draws in the
                        // voxel image's place.
                        match body_ready {
                            Some((picture, tilt)) => {
                                super::hd_units::push_picture(
                                    picture,
                                    SpriteInstance {
                                        affine: lean(tilt),
                                        ..sprite
                                    },
                                    body_center,
                                    pieces,
                                );
                                pictured = true;
                            }
                            None => push_unit_sprite(texture_source, sprite, pieces),
                        }
                        let _ = shadow.after_body(images, pieces);
                    }
                }

                // A declared model draws its own shadow (`model_units`).
                if let Some(shadow) = lifted
                    && pieces.len() > body_pieces_start
                {
                    let (poses, images) = caches.voxels();
                    let body_pieces_end = pieces.len();
                    emit_lifted_unit_shadow(
                        scene,
                        &mut parts,
                        poses,
                        images,
                        drawer,
                        entity,
                        type_str,
                        [center_x, center_y],
                        &geometry,
                        unit_depth.z_adjust,
                        slope_state,
                        shadow,
                        draw_state,
                        pieces,
                        pictured,
                    );
                    // Under HD art's picture of the body, not round a mask of it.
                    if pictured {
                        let shadows = pieces.len() - body_pieces_end;
                        pieces[body_pieces_start..].rotate_right(shadows);
                    }
                }

                if unit_depth.terrain_bits != 0 {
                    for piece in &mut pieces[body_pieces_start..] {
                        debug_assert!(matches!(
                            piece.target,
                            ObjectTexture::UnitAtlasPage(_) | ObjectTexture::UnitPosePage(_)
                        ));
                        piece.instance.z_gradient |= unit_depth.terrain_bits;
                    }
                }
                if let Some((key, anchor)) = to_learn
                    && caches.voxels().1.generation() == key.generation
                    && let Some(table) = groups.as_deref_mut()
                    && let Some(record) = GroupShape::learn(
                        table,
                        &parts,
                        key,
                        &pieces[body_pieces_start..],
                        ground_stencil,
                    )
                {
                    let (piece, seen) = group(&record, anchor);
                    templates.insert(key, record);
                    pieces.truncate(body_pieces_start);
                    pieces.push(piece);
                    return Some(drawn(seen));
                }
                Some(drawn(
                    geometry.sample.is_some()
                        && pieces.iter().any(|p| {
                            let [left, top, right, bottom] = p.instance.world_bounds();
                            visible([left, top], [right - left, bottom - top])
                        }),
                ))
            };
            pieces.clear();
            cargo_pieces.clear();
            let Some(drawn) = draw(entity, None, &mut pieces) else {
                return false;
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
                            caches,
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
                    if let Some(sample) = drawn.sample {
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
                    let planned = objects.object_with(parent, |sink| {
                        sink.append(&mut cargo_pieces);
                        sink.append(&mut pieces);
                    });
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
            same_rules && entity.category().is_unit()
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
/// ([`unit_visitor`]): its body and turret frame counts and its art's
/// `TurretOffset=`.
#[derive(Clone, Copy)]
struct ModelFacts {
    body_frames: u32,
    turret_frames: Option<u32>,
    turret_offset: [i32; 3],
    /// One fixed-pivot turret with an optional barrel.
    fixed_gun: bool,
    /// HD art's pictures of its body, and of its turret and barrel
    /// (`hd_units`).
    body_pictures: Option<usize>,
    gun_pictures: super::hd_units::GunPictures,
    /// The pitch its barrel rests at, in steps of 11.25 degrees.
    rest_pitch: i8,
}

/// Consecutive units of one model can reuse its resolved art without
/// allocating or hashing a model key again. Keep all entries for mixed armies.
#[derive(Default)]
struct FrameModels {
    entries: crate::util::lookup_hash::LookupMap<(smol_str::SmolStr, i32), ModelFacts>,
    last: Option<(smol_str::SmolStr, i32, ModelFacts)>,
}

impl FrameModels {
    fn get(&mut self, name: &str, gun: i32, load: impl FnOnce() -> ModelFacts) -> ModelFacts {
        if let Some((model, index, facts)) = &self.last
            && *index == gun
            && model.as_str() == name
        {
            return *facts;
        }
        let name = smol_str::SmolStr::new(name);
        let facts = *self.entries.entry((name.clone(), gun)).or_insert_with(load);
        self.last = Some((name, gun, facts));
        facts
    }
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
    atlas: &crate::render::unit_atlas::UnitAtlas,
) -> (u32, u32) {
    let (body, turret) = atlas.animation_counts(model, turret_index);
    animation_frames_with(entity, body, || turret)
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
    if entity.category().is_unit()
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
    if entity.category().is_unit() && entity.unit_deploying() {
        return None;
    }
    let model = drawn_model_id(entity, interner, rules, binary_frame, observer);
    if !super::helpers::drawn_type_uses_voxel(entity, &model, interner, rules) {
        return None;
    }
    // DrawIt73D317 dispatches before Ares' WaterType hook73B4A0 and Phobos'
    // damaged/water condition override hook73B4DA.
    let model = condition_image_type(entity, interner, rules, cells, binary_frame)
        .or_else(|| water_image_type(entity, interner, rules, cells))
        .map_or(model, Cow::Borrowed);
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
    if !entity.category().is_unit() || entity.on_bridge() {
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

/// Phobos `UnitExt::GetUnitTypeExtra`: the damaged type name a SHP VXL
/// Vehicle draws instead of its own at yellow/red health. Water cells use
/// `WaterImage.Condition*` without falling back to the land keys. The result
/// is a registered `VehicleType` (other categories and unknown names are
/// discarded as Phobos' typed `UnitTypeClass*` cast does) and the hook only
/// runs while the local player clearly sees the unit's real type.
pub(super) fn condition_image_type<'a>(
    entity: &crate::app::presentation::frame::ObjectRecord,
    interner: &crate::sim::intern::StringInterner,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    binary_frame: u32,
) -> Option<&'a str> {
    let rules = rules.filter(|rules| rules.phobos())?;
    if !entity.category().is_unit()
        || entity.is_fully_deployed()
        || crate::render::draw_state::DrawState::draws_disguise(
            entity,
            binary_frame,
            entity.seen.observer,
        )
    {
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
    let on_water = cells.filter(|_| !entity.on_bridge()).is_some_and(|cells| {
        let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
        cells.land_type(cells.lookup_world(x, y))
            == crate::rules::terrain_rules::LandType::Water.as_index() as i32
    });
    let (yellow, red) = if on_water {
        (
            object.water_image_condition_yellow(),
            object.water_image_condition_red(),
        )
    } else {
        (
            object.image_condition_yellow(),
            object.image_condition_red(),
        )
    };
    if yellow.is_none() && red.is_none() {
        return None;
    }
    let band = crate::sim::combat::health_category(
        entity.health.current(),
        object.strength,
        rules.general.condition_red,
        rules.general.condition_yellow,
    );
    let selected = match band {
        0 => red.or(yellow),
        1 => yellow,
        _ => None,
    }?;
    let selected =
        rules.object_in_category(crate::rules::object_type::ObjectCategory::Vehicle, selected)?;
    Some(selected.id.as_str())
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

/// The ART section a drawn voxel unit reads its `TurretOffset` from: the
/// drawn type's rules `Image=` section, falling back to its own ID when the
/// selected model has no rules record. This is the same section `firer_art`
/// reads for FLH, so the drawn turret and its firing offset stay in step.
pub(super) fn drawn_model_art_entry<'r>(
    art: &'r crate::rules::art_data::ArtRegistry,
    type_id: &str,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> Option<&'r crate::rules::art_data::ArtEntry> {
    match object {
        Some(object) => art.resolve_metadata_entry(type_id, &object.image),
        None => art.get(type_id),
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
/// passes its gate (`0x0054DCDA..0x0054DD13`), crashing or not; Phobos' tilts
/// any type. Rocket
/// Draw_Matrix (`0x00663470`) pitches the body whenever CurrentPitch is not
/// zero; at zero it is the plain facing matrix.
fn body_pose(
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    tilt_crash_jumpjet: bool,
) -> Option<crate::render::unit_atlas::PoseTilt> {
    // The pose's rocking angles and rocket pitch.
    let angles = entity.pose.angles;
    let pitch = entity.pose.rocket_pitch;
    body_pose_with_angles(
        entity,
        band,
        tilt_crash_jumpjet,
        angles,
        pitch,
        None,
        None,
        None,
    )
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
    if let Some([pitch, roll]) = entity.pose.flight_tilt {
        return Some(PoseTilt::FlyNormal {
            pitch,
            roll,
            aircraft_pitch: entity.pose.aircraft_pitch,
        });
    }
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

/// Phobos `JumpjetTilt=`: an airborne moving Jumpjet adds its speed and
/// acceleration forward tilt and, while turning, its sideways tilt. The hook
/// only runs while no native rocking is active, the unit is alive, and it is
/// not held by another locomotor (`IsAttackedByLocomotor`). Returns the raw
/// computed `[sideways, forwards]` radians before the body hook's `DirStruct`
/// quantisation; the shadow hook uses the same raw angles.
fn phobos_jumpjet_tilt(
    entity: &crate::app::presentation::frame::ObjectRecord,
    object_type: Option<&crate::rules::object_type::ObjectType>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    angles: [f32; 2],
) -> Option<[f32; 2]> {
    let (Some(object_type), Some(rules)) = (object_type, rules) else {
        return None;
    };
    if !rules.phobos()
        || !rules.jumpjet_tilt_for(object_type)
        || crate::map::voxel_pose::voxel_tilt_applies(angles)
        || entity.health.current() <= 0
        || entity.details().attacked_by_locomotor
    {
        return None;
    }
    let Some(Motion::Jumpjet {
        speed,
        accel,
        rotating,
        rotation_delta,
        grounded,
    }) = entity.details().motion
    else {
        return None;
    };
    if grounded || !(speed > 0.0) {
        return None;
    }
    const BASE_TILT: f32 = std::f32::consts::FRAC_PI_8;
    const FORWARD_BASE_TILT: f32 = BASE_TILT / 32.0;
    const SIDEWAYS_BASE_TILT: f32 = BASE_TILT / (32768.0 * 32.0);
    const MAX_TILT: f32 = std::f32::consts::FRAC_PI_2;
    let speed = speed as f32;
    let forward_speed = speed * rules.jumpjet_tilt_forward_speed_factor_for(object_type) as f32;
    let forward_accel = accel * rules.jumpjet_tilt_forward_accel_factor_for(object_type) as f32;
    let forward = ((forward_accel + forward_speed) * FORWARD_BASE_TILT).clamp(-MAX_TILT, MAX_TILT);
    let sideways = if rotating {
        let sideways_speed =
            speed * rules.jumpjet_tilt_sideways_speed_factor_for(object_type) as f32;
        let sideways_rotation =
            rotation_delta * rules.jumpjet_tilt_sideways_rotation_factor_for(object_type) as f32;
        (sideways_speed * sideways_rotation * SIDEWAYS_BASE_TILT).clamp(-MAX_TILT, MAX_TILT)
    } else {
        0.0
    };
    (forward != 0.0 || sideways != 0.0).then_some([sideways, forward])
}

fn body_pose_with_angles(
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    tilt_crash_jumpjet: bool,
    angles: [f32; 2],
    pitch: f32,
    object_type: Option<&crate::rules::object_type::ObjectType>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    bank_direction: Option<crate::sim::movement::facing_class::RotationDirection>,
) -> Option<crate::render::unit_atlas::PoseTilt> {
    use crate::render::unit_atlas::PoseTilt;
    use crate::rules::locomotor_type::LocomotorKind;
    if let Some(extra) = phobos_jumpjet_tilt(entity, object_type, rules, angles) {
        return Some(PoseTilt::JumpjetPhobos { angles, extra });
    }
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
        // Phobos rocks an airborne Jumpjet about its own origin, as a crashing
        // Fly, and a landed one as a ground vehicle (`ground_pose_with_angles`).
        LocomotorKind::Jumpjet if let Some(landed) = entity.pose.phobos_jumpjet => {
            let rocks = !landed && crate::map::voxel_pose::voxel_tilt_applies(angles);
            rocks.then_some(PoseTilt::Fly {
                angles,
                aircraft_pitch: 0.0,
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
    let landed_jumpjet = entity.pose.phobos_jumpjet == Some(true);
    if !landed_jumpjet
        && !matches!(
            kind,
            LocomotorKind::Drive
                | LocomotorKind::Ship
                | LocomotorKind::Hover
                | LocomotorKind::Tunnel
        )
    {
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
    // The native three-frame ramp blend (`Drive::Process 0x004B0500` starting
    // a `CDTimerClass` of 3, read by `0x004AF9B0` for
    // `Drive::Draw_Matrix 0x004AFF60`) still runs in `unit_render_slope_state`
    // and picks the settled atlas body through `stable_slope_for_key`. Only VERA
    // used this transition to swap the whole hull onto a live VXL pose page,
    // and that swap made a Drive hull jump entering/leaving a ramp in play.
    // Leave Tunnel's dig tilt and rocking's tilt on the live pose path.
    (tunnel_tilt.is_some() || crate::map::voxel_pose::voxel_tilt_applies(angles)).then_some(
        crate::render::vxl_raster::GroundPose {
            angles,
            tunnel_tilt,
            body_facing: crate::render::vxl_raster::voxel_facing_step_u16(entity.primary_facing)
                * 8,
            slope_blend: slope_blend_for_render_state(slope),
            turret_offset: [0; 3],
        },
    )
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
    scene: &UnitScene<'_>,
    poses: &mut VxlPoseFrameCache,
    images: &mut VoxelImageCache,
    geometry: &VehicleGeometry,
    unit_depth: UnitDepth,
    pieces: &mut Vec<ObjectPieceInstance>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    drawer: VoxelDrawer,
    image: Option<VoxelImageKey>,
    key: &UnitSpriteKey,
    tilt: crate::render::unit_atlas::PoseTilt,
    picture: Option<(ShpSpriteEntry, [f32; 4])>,
    [center_x, center_y]: [f32; 2],
    z: u8,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    draw_state: DrawState,
) {
    use crate::render::unit_pose_cache::LivePage;
    let Some(live) = scene.images else {
        return;
    };
    let image = image.filter(|_| !drawer.disable_voxel_cache);
    let stored = image.as_ref().and_then(|image| images.hit(image));
    let depth_tested = stored.map_or_else(
        || images.part_style(drawer.use_buffer),
        |stored| stored.depth_tested,
    );
    let Some(clean) = poses.render(live, key, tilt, depth_tested) else {
        return;
    };
    let size = clean.native_size();
    let stale = match (image, stored) {
        (_, Some(stored)) => stored.stale,
        // The atlas's composite stands for the keyed image's size.
        (Some(image), None) => {
            let bytes = atlas_pool_bytes(scene.presentation, key);
            images
                .draw(
                    image,
                    drawer.use_buffer,
                    0,
                    size,
                    |render, depth| match poses.render_part(
                        live,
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
            poses
                .render_part(
                    live,
                    render,
                    images.depth_map(),
                    key,
                    Some(tilt),
                    LivePage::Frame,
                )
                .map(|(stale, _)| stale)
        }
    };
    let entry = stale.unwrap_or(clean);
    let depth_y = center_y + entry.offset_y + entry.pixel_size[1];
    let depth = body_sort_depth(
        scene.presentation,
        entity,
        depth_y,
        z,
        geometry.lift_correction,
        scene.frame.high_terrain_lift(),
    );
    let voxel_adjust = unit_depth.z_adjust as f32;
    let bounds = composite_draw_bounds([(entry, [center_x, center_y])]);
    let (composite_rect, split) = bounds.depth_rect(unit_depth.split);
    let z_gradient = voxel_body_z_gradient(entity.category(), stored.is_none(), split);
    let body_draw_state = if crate::render::native_z::unit_composite(z_gradient) {
        scene.body_state(entity, draw_state, bounds)
    } else {
        draw_state
    };
    let sprite = SpriteInstance {
        affine: [0.0; 4],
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
    };
    match picture {
        Some((picture, affine)) => {
            super::hd_units::push_picture(
                picture,
                SpriteInstance { affine, ..sprite },
                [center_x, center_y],
                pieces,
            );
        }
        None => pieces.push(ObjectPieceInstance {
            target: ObjectTexture::UnitPosePage(entry.page),
            render_z: RenderZPolicy::ReadOnly,
            instance: sprite,
        }),
    }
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
    scene: &UnitScene<'_>,
    parts: &mut FrameParts,
    poses: &mut VxlPoseFrameCache,
    images: &mut VoxelImageCache,
    drawer: VoxelDrawer,
    image: Option<VoxelImageKey>,
    key: &UnitSpriteKey,
    ground_pose: Option<crate::render::vxl_raster::GroundPose>,
) -> Option<VoxelPartDraw> {
    let atlas = scene.atlas;
    if let Some(pose) = ground_pose {
        let live = scene.images?;
        let tilt = crate::render::unit_atlas::PoseTilt::Ground(pose);
        let clean = poses.render(live, key, tilt, images.part_style(drawer.use_buffer))?;
        let render = images.render_part(drawer.use_buffer, clean.native_size());
        let entry = poses
            .render_part(
                live,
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
    parts.stable(poses, images, atlas, scene.images, drawer, image, key)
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
/// (the padded tactical view); an aircraft's is a cull to the
/// render view `[x, y, width, height]` in world pixels, or its shadow's.
fn unit_draw_anchor(
    entity: &crate::app::presentation::frame::ObjectRecord,
    [x, y]: [f32; 2],
    admission: super::helpers::LocalTacticalView,
    render_view: [f32; 4],
    shadow_anchor: Option<[f32; 2]>,
) -> Option<[f32; 2]> {
    // Unit draw admission precedes stateful +3CA capture. A smaller visual
    // cull delays that first capture and changes later visible clipping.
    let admitted = if entity.category().is_unit() {
        admission.contains_world_point([x, y])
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
    fn raster_bottom(self) -> Option<i32> {
        self.native.map(|[_, y, _, height]| y.wrapping_add(height))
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

/// Resources bound once when a unit pass starts. Every sprite, shadow and
/// model reads the same presentation frame and tactical clip height.
pub(super) struct UnitScene<'a> {
    pub(super) presentation: &'a MatchPresentationState,
    pub(super) rules: Option<&'a crate::rules::ruleset::RuleSet>,
    runtime: &'a crate::sim::runtime::SimRuntime,
    pub(super) frame: &'a crate::app::presentation::frame::PresentationFrame,
    images: Option<UnitImages<'a>>,
    atlas: &'a crate::render::unit_atlas::UnitAtlas,
    clip_height: f32,
}

impl UnitScene<'_> {
    pub(super) fn depth_world(&self) -> super::foot_depth::DepthWorld<'_> {
        super::foot_depth::DepthWorld {
            runtime: Some(self.runtime),
            frame: Some(self.frame),
        }
    }

    pub(super) fn body_state(
        &self,
        entity: &ObjectRecord,
        mut state: DrawState,
        bounds: CompositeDrawBounds,
    ) -> DrawState {
        state.fx_params[3] = self.clip_height;
        if entity.category().is_unit() {
            let clip = self.presentation.unit_waterline(
                entity.stable_id(),
                entity.sinking,
                bounds.raster_bottom(),
            );
            crate::render::sinking::apply_waterline_clip(&mut state, clip);
        }
        state
    }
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
    scene: &UnitScene<'_>,
    parts: &mut FrameParts,
    poses: &mut VxlPoseFrameCache,
    images: &mut VoxelImageCache,
    pictures: Option<(ShpSpriteEntry, Option<super::hd_units::GunPicture>)>,
    no_shadow: bool,
    geometry: &VehicleGeometry,
    unit_depth: UnitDepth,
    drawer: VoxelDrawer,
    art_offset: [i32; 3],
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    body_facing: u8,
    turret_facing: u16,
    turret_index: i32,
    barrel_elevation: u16,
    center_x: f32,
    center_y: f32,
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
    picture_affine: [f32; 4],
    recoil: ([f32; 2], bool),
    recoil_extra: Option<&crate::sim::game_entity::voxel_recoil_state::VoxelRecoilExtras>,
) -> Option<UnitSpriteEntry> {
    let rules = scene.rules;
    let atlas = scene.atlas;
    let slope_type = stable_slope_for_key(slope_state);
    let voxel_adjust = unit_depth.z_adjust as f32;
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
        type_id: body_key.type_id.clone(),
        turret_index,
        facing: canonical_turret_facing(turret_facing),
        layer: VxlLayer::Turret,
        frame: turret_frame,
        slope_type,
        barrel_pitch: 0,
    };
    let mut barrel_key = UnitSpriteKey {
        layer: VxlLayer::Barrel,
        frame: anim_frame,
        ..turret_key.clone()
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
        .and_then(|image| images.hit(image))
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
        scene,
        parts,
        poses,
        images,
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
        scene.presentation,
        entity,
        entity_depth_y,
        z,
        geometry.lift_correction,
        scene.frame.high_terrain_lift(),
    );

    // Emit body first (always). Uses frame fallback for mismatched HVA counts.
    // Natively hull, turret and barrel are composited off-screen and blitted
    // as ONE rect (`UnitClass vtable+0x55C = 0x0073B140`), so all three share
    // the entry-2 seed of the composite rect: its top and height ride
    // `zshape_origin` (the voxel shader's `z_rect`).
    //
    // Phobos `ExtraBarrelCount` / `BarrelOffset` / `BarrelOverTurret`: draw
    // one copy of the barrel sprite per barrel slot, shifted sideways in the
    // turret frame. Native order is kept when none of those keys apply.
    let mut resolve = |(key, image, offset)| {
        voxel_part_entry(scene, parts, poses, images, drawer, image, key, ground_pose)
            .map(|part| (part.entry, part.source, offset))
    };
    let recoil_offset = |mut offset: [f32; 2], travel: f32, facing: u8| {
        let (dx, dy) = crate::render::vxl_raster::recoil_screen_offset(
            travel,
            facing,
            slope_type,
            slope_blend_for_render_state(slope_state),
        );
        offset[0] += dx;
        offset[1] += dy;
        offset
    };
    let raw_turret = resolve((&turret_key, turret_image, [tur_ox, tur_oy]));
    let raw_barrel = resolve((&barrel_key, barrel_image, [barrel_ox, barrel_oy]));
    let extra_turret_travel = |index: usize| {
        recoil_extra
            .and_then(|extras| extras.turrets.get(index))
            .copied()
            .unwrap_or(0.0)
    };
    let extra_barrel_travel = |index: usize| {
        recoil_extra
            .and_then(|extras| extras.barrels.get(index))
            .copied()
            .unwrap_or(0.0)
    };
    let barrel_meta = scene
        .rules
        .filter(|rules| rules.phobos())
        .and_then(|rules| rules.object(type_id))
        .and_then(|object| {
            let count = object.extra_barrel_count().max(0) as usize;
            let turret_count = object.extra_turret_count().max(0) as usize;
            let extra_turrets = (0..turret_count)
                .map(|index| {
                    object
                        .extra_turret_offset(index)
                        .map(|flh| [flh.forward, flh.lateral, flh.height])
                        .unwrap_or([0; 3])
                })
                .collect::<Vec<_>>();
            let customized = count > 0
                || object.barrel_offset() != 0
                || object.barrel_over_turret().is_some()
                || !extra_turrets.is_empty();
            customized.then(|| {
                let extras = (0..count)
                    .map(|index| object.extra_barrel_offset(index))
                    .collect::<Vec<_>>();
                (
                    object.barrel_offset(),
                    extras,
                    object.barrel_over_turret(),
                    extra_turrets,
                )
            })
        });
    #[derive(Clone, Copy)]
    enum GunLayerKind {
        Turret,
        Barrel,
    }
    // Shared by the VXL layers and the HD separate-part pictures: every
    // emitted turret/barrel copy with its screen offset, in Phobos draw order.
    let build_gun_layout = |base_turret: [f32; 2],
                            base_barrel: [f32; 2],
                            primary_anchor: [f32; 2],
                            has_turret: bool,
                            has_barrel: bool|
     -> Vec<(GunLayerKind, [f32; 2])> {
        if let Some((primary_offset, ref extras, over, ref extra_turrets)) = barrel_meta {
            let turret_dir = ((turret_facing >> 14) & 3) as u8;
            let barrel_over_turret = over.unwrap_or(turret_dir != 0 && turret_dir != 3);
            let face_right = turret_dir == 0 || turret_dir == 1;
            let layout_anchor = |offset: [i32; 3]| {
                let (x, y) = crate::render::vxl_raster::turret_pivot_screen_offset_for_slope_state(
                    offset,
                    body_facing,
                    slope_type,
                    slope_blend_for_render_state(slope_state),
                    1.0,
                );
                [x, y]
            };
            let extra_barrel_count = extras.len();
            let build_group = |turret_slot: Option<usize>, shift: [f32; 2]| {
                let turret_travel = match turret_slot {
                    Some(slot) => extra_turret_travel(slot),
                    None => recoil.0[0],
                };
                let turret_layer = has_turret.then(|| {
                    let offset = recoil_offset(base_turret, turret_travel, turret_key.facing);
                    (
                        GunLayerKind::Turret,
                        [offset[0] + shift[0], offset[1] + shift[1]],
                    )
                });
                let mut barrels: Vec<(i32, usize, (GunLayerKind, [f32; 2]))> = Vec::new();
                if has_barrel {
                    for (order, (index, offset)) in std::iter::once((usize::MAX, primary_offset))
                        .chain(extras.iter().copied().enumerate())
                        .enumerate()
                    {
                        let travel = match (turret_slot, order) {
                            (None, 0) => recoil.0[1],
                            (None, order) => extra_barrel_travel(order - 1),
                            (Some(slot), 0) => {
                                extra_barrel_travel((slot + 1) * (extra_barrel_count + 1) - 1)
                            }
                            (Some(slot), order) => extra_barrel_travel(
                                (slot + 1) * (extra_barrel_count + 1) + order - 1,
                            ),
                        };
                        let shifted = recoil_offset(base_barrel, turret_travel, turret_key.facing);
                        let mut shifted = recoil_offset(shifted, travel, barrel_key.facing);
                        let (dx, dy) = crate::render::vxl_raster::barrel_lateral_screen_offset(
                            offset,
                            turret_key.facing,
                            slope_type,
                            slope_blend_for_render_state(slope_state),
                            1.0,
                        );
                        shifted[0] += dx + shift[0];
                        shifted[1] += dy + shift[1];
                        let _ = index;
                        barrels.push((offset, order, (GunLayerKind::Barrel, shifted)));
                    }
                }
                barrels.sort_by(|a, b| {
                    let order = if face_right {
                        b.0.cmp(&a.0)
                    } else {
                        a.0.cmp(&b.0)
                    };
                    order.then(a.1.cmp(&b.1))
                });
                let mut layers = Vec::with_capacity(barrels.len() + 1);
                if barrel_over_turret {
                    if let Some(turret) = turret_layer {
                        layers.push(turret);
                    }
                    layers.extend(barrels.into_iter().map(|(_, _, layer)| layer));
                } else {
                    layers.extend(barrels.into_iter().map(|(_, _, layer)| layer));
                    if let Some(turret) = turret_layer {
                        layers.push(turret);
                    }
                }
                layers
            };
            let primary_layers = build_group(None, [0.0, 0.0]);
            let mut groups: Vec<([i32; 3], [f32; 2], Vec<_>)> =
                vec![(art_offset, layout_anchor(art_offset), primary_layers)];
            for (slot, offset) in extra_turrets.iter().copied().enumerate() {
                let anchor = layout_anchor(offset);
                let shift = [anchor[0] - primary_anchor[0], anchor[1] - primary_anchor[1]];
                groups.push((offset, anchor, build_group(Some(slot), shift)));
            }
            // Phobos sorts extra turrets by height Z, then projected screen Y,
            // then screen X (`Hooks.MatrixOp.cpp`).
            groups.sort_by(|a, b| {
                a.0[2]
                    .cmp(&b.0[2])
                    .then(a.1[1].total_cmp(&b.1[1]))
                    .then(a.1[0].total_cmp(&b.1[0]))
            });
            groups.into_iter().flat_map(|(_, _, group)| group).collect()
        } else {
            let turret_layer = has_turret.then(|| {
                (
                    GunLayerKind::Turret,
                    recoil_offset(base_turret, recoil.0[0], turret_key.facing),
                )
            });
            let barrel_layer = has_barrel.then(|| {
                (
                    GunLayerKind::Barrel,
                    recoil_offset(base_barrel, recoil.0[1], barrel_key.facing),
                )
            });
            let [first, second] =
                native_turret_barrel_order(turret_facing, (0u8, turret_layer), (1u8, barrel_layer));
            [first, second]
                .into_iter()
                .filter_map(|(_, layer)| layer)
                .collect()
        }
    };
    let (vxl_turret_base, vxl_barrel_base) = if ground_pose.is_some() {
        ([0.0, 0.0], [0.0, 0.0])
    } else {
        ([tur_ox, tur_oy], [barrel_ox, barrel_oy])
    };
    let vxl_layout = build_gun_layout(
        vxl_turret_base,
        vxl_barrel_base,
        vxl_turret_base,
        raw_turret.is_some(),
        raw_barrel.is_some(),
    );
    let gun_layers: Vec<_> = vxl_layout
        .iter()
        .filter_map(|(kind, offset)| {
            let (entry, source, _) = match kind {
                GunLayerKind::Turret => raw_turret?,
                GunLayerKind::Barrel => raw_barrel?,
            };
            Some((entry, source, *offset))
        })
        .collect();
    let turret_layers = || gun_layers.iter().copied();
    let ground_shadow = prepare_ground_unit_shadow(
        poses,
        images.flushes(),
        atlas,
        entity,
        type_id,
        body_facing,
        shadow_slope,
        no_shadow,
        slope_state,
        band,
        pictures.is_some(),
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
    let shadow = GroundShadowDraw {
        shadow: ground_shadow,
        atlas,
        drawer,
        posed: ground_pose.is_some(),
        shadow_uncached,
        anchor: [center_x, center_y],
        depth: entity_depth,
        voxel_adjust,
        draw_state,
    };
    shadow.before_body(images, turret_shadow.as_ref(), pieces);
    let bounds = composite_draw_bounds(
        body_entry_opt
            .into_iter()
            .map(|(entry, _)| (entry, [center_x, center_y]))
            .chain(
                turret_layers().map(|(entry, _, [ox, oy])| (entry, [center_x + ox, center_y + oy])),
            ),
    );
    let (composite_rect, split) = bounds.depth_rect(unit_depth.split);
    let body_draw_state = scene.body_state(entity, draw_state, bounds);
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
        let part = SpriteInstance {
            affine: picture_affine,
            ..part
        };
        super::hd_units::push_picture(body, part, [center_x, center_y], pieces);
        if let Some(gun) = gun {
            use super::hd_units::GunPicture;
            match gun {
                GunPicture::Whole(gun) => {
                    if barrel_meta.is_some() {
                        // Phobos extra turrets repeat the combined gun picture;
                        // the pack has no separate barrel picture to split here.
                        let (ox, oy) = turret_screen_offset(art_offset, body_facing, slope_state);
                        let hd_layout =
                            build_gun_layout([ox, oy], [0.0, 0.0], [ox, oy], true, false);
                        for (kind, offset) in hd_layout {
                            if matches!(kind, GunLayerKind::Turret) {
                                super::hd_units::push_picture(
                                    gun,
                                    part,
                                    [center_x + offset[0], center_y + offset[1]],
                                    pieces,
                                );
                            }
                        }
                    } else {
                        // Ahead of a pose, whose matrices carry the voxel parts' offset.
                        let (ox, oy) = turret_screen_offset(art_offset, body_facing, slope_state);
                        let turret_center = [center_x + ox, center_y + oy];
                        super::hd_units::push_picture(gun, part, turret_center, pieces);
                    }
                }
                GunPicture::Parts { turret, barrel } => {
                    let (ox, oy) = turret_screen_offset(art_offset, body_facing, slope_state);
                    let (pivot_x, pivot_y) = crate::render::vxl_raster::barrel_pivot_screen_offset(
                        art_offset,
                        body_facing,
                        barrel_key.facing,
                        slope_type,
                        slope_blend_for_render_state(slope_state),
                        barrel_key.barrel_pitch,
                    );
                    let hd_layout = build_gun_layout(
                        [ox, oy],
                        [ox + pivot_x, oy + pivot_y],
                        [ox, oy],
                        true,
                        true,
                    );
                    for (kind, offset) in hd_layout {
                        let entry = match kind {
                            GunLayerKind::Turret => turret,
                            GunLayerKind::Barrel => barrel,
                        };
                        super::hd_units::push_picture(
                            entry,
                            part,
                            [center_x + offset[0], center_y + offset[1]],
                            pieces,
                        );
                    }
                }
            }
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
    shadow.after_body(images, pieces)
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
    if category.is_unit() || bit_blit {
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
            let unit = GameEntity::test_default(1, "HTNK", "Russians", 10, 10);
            let berserk = row["berzerk"].as_bool().unwrap();
            let mut status = crate::sim::entity_store::HotStatus::default();
            status
                .deactivated_mut_for_test()
                .set_for_test(row["deactivated"].as_bool().unwrap());
            let invulnerability = Some(
                crate::sim::superweapon::invulnerability::InvulnerabilityState::with_tint(
                    CdTimer::from_raw(int(&row["curtain"][0]), int(&row["curtain"][1])),
                    crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
                    u8::try_from(int(&row["stage"])).unwrap(),
                    CdTimer::from_raw(int(&row["tint"][0]), int(&row["tint"][1])),
                ),
            );
            let record = ObjectRecord::of_test_in_with_hot_and_berserk_and_invulnerability(
                &unit,
                crate::sim::movement::FacingClass::default(),
                status,
                None,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                berserk,
                invulnerability,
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
                        // No store behind this bare test entity; the test
                        // reads only `.body`.
                        0.0,
                        ([0.0; 2], false),
                        [0.0; 2],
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

    /// Phobos tilts a body less on the four straight ramps, standing on one
    /// or driving on to it, and nowhere else.
    #[test]
    fn phobos_draws_vehicles_flatter_on_straight_ramps() {
        use crate::map::voxel_pose::compute_slope_rotation;
        let tilt = |state: UnitRenderSlopeState| {
            let slope = stable_slope_for_key(state);
            let up = compute_slope_rotation(slope).transform_vector3(glam::Vec3::Z);
            up.z.acos().to_degrees().round() as i32
        };
        for (slope, stock, phobos) in [
            (0, 0, 0),
            (1, 29, 21),
            (4, 29, 21),
            (5, 21, 21),
            (13, 29, 29),
        ] {
            let state = UnitRenderSlopeState::Stable(slope);
            assert_eq!(state.on_ramp_rows(false), state);
            assert_eq!(tilt(state), stock, "slope {slope}");
            assert_eq!(tilt(state.on_ramp_rows(true)), phobos, "slope {slope}");
        }
        let onto = |to_slope| UnitRenderSlopeState::Transition {
            from_slope: 0,
            to_slope,
            phase_num: 1,
            phase_den: 3,
        };
        assert_eq!(onto(2).on_ramp_rows(false), onto(2));
        assert_eq!(onto(2).on_ramp_rows(true), onto(22));
        assert!(slope_blend_for_render_state(onto(22)).is_some());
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
}
