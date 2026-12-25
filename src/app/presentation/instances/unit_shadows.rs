//! Ground, lifted and aircraft shadows emitted in body draw order.
use super::super::{foot_depth, model_units};
use super::{
    DrawState, EntityCategory, EntityDrawBand, LocomotorKind, ObjectPieceInstance, ObjectRecord,
    ObjectTexture, SpriteInstance, UnitRenderSlopeState, UnitScene, UnitSpriteEntry, UnitSpriteKey,
    UnitTextureSource, VehicleGeometry, VoxelDrawer, VxlLayer, VxlPoseFrameCache,
    atlas_get_with_frame_fallback, body_sort_depth, canonical_unit_facing, compute_sprite_depth,
    push_unit_sprite, voxel_shadow_z_gradient,
};
use crate::map::lighting;
use crate::render::draw_state::FX_SHADOW;
use crate::render::unit_atlas::UnitShadowPart;
use crate::render::voxel_image_cache::VoxelImageCache;

/// Resolved ground-unit shadow mask strategy: flat Drive units reuse the
/// retained atlas mask, while sloped, rocking, naval, and tunnel units mask
/// against their live body/turret/barrel silhouette in the pose cache so the
/// shadow draws after the body without darkening translucent hulls.
#[derive(Clone, Copy)]
pub(super) enum GroundUnitShadow {
    Retained,
    PoseMasked(UnitSpriteEntry),
    UnmaskedFallback,
}

/// Prepare the body-masked ground-unit shadow for `entity` from its emitted
/// `parts`, returning `None` when no ground shadow should draw.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_ground_unit_shadow(
    pose_cache: &mut VxlPoseFrameCache,
    flushes: u32,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    entity: &ObjectRecord,
    type_id: &str,
    body_facing: u8,
    shadow_slope: u8,
    no_shadow: bool,
    slope: UnitRenderSlopeState,
    band: EntityDrawBand,
    parts: impl IntoIterator<Item = (UnitSpriteEntry, UnitTextureSource, [f32; 2]), IntoIter: Clone>,
) -> Option<(GroundUnitShadow, UnitSpriteKey)> {
    prepare_ground_unit_shadow_with_offset(
        pose_cache,
        flushes,
        atlas,
        entity,
        type_id,
        body_facing,
        shadow_slope,
        no_shadow,
        slope,
        band,
        0.0,
        parts,
    )
}

/// Like [`prepare_ground_unit_shadow`], with an additional Y offset from the
/// unit's body point to its shadow anchor (used for carried cargo whose shadow
/// sits above its lowered body point or drops over a bridge cell).
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_ground_unit_shadow_with_offset(
    pose_cache: &mut VxlPoseFrameCache,
    flushes: u32,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    entity: &ObjectRecord,
    type_id: &str,
    body_facing: u8,
    shadow_slope: u8,
    no_shadow: bool,
    slope: UnitRenderSlopeState,
    band: EntityDrawBand,
    shadow_offset_y: f32,
    parts: impl IntoIterator<Item = (UnitSpriteEntry, UnitTextureSource, [f32; 2]), IntoIter: Clone>,
) -> Option<(GroundUnitShadow, UnitSpriteKey)> {
    if !unit_shadow_admitted(entity, no_shadow, band) || has_lifted_unit_shadow(entity) {
        return None;
    }
    // Keep the draw order and the original rounding of each offset. A
    // retained hit never constructs a list or reads the body pixels.
    let parts = parts.into_iter();
    let can_retain = shadow_slope == 0
        && shadow_offset_y == 0.0
        && !entity.on_carryall
        && entity.locomotor == Some(LocomotorKind::Drive)
        && matches!(slope, UnitRenderSlopeState::Stable(0))
        && !parts
            .clone()
            .any(|(_, source, _)| matches!(source, UnitTextureSource::Pose(_)));
    let shadow_parts = parts.map(|(entry, source, offset)| UnitShadowPart {
        entry,
        point: [
            128 + entry.offset_x as i32 + offset[0] as i32,
            128 + entry.offset_y as i32 + (offset[1] - shadow_offset_y).round() as i32,
        ],
        posed: !matches!(source, UnitTextureSource::Stable(_)),
    });
    let key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index: 0,
        facing: canonical_unit_facing(body_facing),
        layer: VxlLayer::Shadow,
        frame: 0,
        slope_type: shadow_slope,
        barrel_pitch: 0,
    };
    if can_retain {
        let stencil = shadow_lookup_key(key.clone(), true);
        if atlas.prepare_native_shadow_with(&stencil, flushes, |body| {
            pose_cache.stamp_shadow_parts(atlas, shadow_parts.clone(), body)
        }) {
            return Some((GroundUnitShadow::Retained, key));
        }
    }
    if let Some(masked) = pose_cache.render_unit_shadow(atlas, &key, [0, 0], shadow_parts) {
        return Some((GroundUnitShadow::PoseMasked(masked), key));
    }
    Some((GroundUnitShadow::UnmaskedFallback, key))
}

/// Unit73C5C4 -> Foot4DB0D0 -> Techno706BD0: raw +220 must be
/// zero (706BDD), and TechnoType+D98 NoShadow must be false (706BF3).
/// A real StartCloaking703799/+224=0 is still character0; presentation FX
/// therefore cannot supply this decision. This owner serves cache and emit.
/// Native caller references: tools/procedural_drawing_oracle/translucent_blitter_a.md.
pub(super) fn unit_shadow_admitted(
    entity: &ObjectRecord,
    no_shadow: bool,
    band: EntityDrawBand,
) -> bool {
    entity.category() == EntityCategory::Unit
        && !entity.sinking
        && (band == EntityDrawBand::Ground || has_lifted_unit_shadow(entity) || entity.on_carryall)
        // Foot4DB0D0 asks the locomotor's Is_To_Have_Shadow (0x004DB0FB):
        // Tunnel's (0x0072A060) refuses while it sinks, travels and rises.
        && entity.tunnel().is_none_or(|tunnel| tunnel.has_shadow())
        && techno_shadow_admitted(entity, no_shadow)
}

/// Native `UnitClass::DrawVoxelBody` shadow Y offset for a carried Unit
/// relative to its lowered body point:
/// - `0x0073C36C`: when `IsOnCarryall` (`+0x424`) is set, raises the shadow
///   by [`super::CARRIED_DROP_PIXELS`] (14 px), back to the Carryall's body point.
/// - `0x0073C3B9..0x0073C41B`: when the Unit is not on a bridge over a
///   structural bridge cell, lowers the shadow by the bridge deck lift
///   (`AdjustForZ(deck_z - floor)`).
pub(super) fn carried_shadow_offset_y(
    entity: &ObjectRecord,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    xyz: [i32; 3],
) -> f32 {
    if !entity.on_carryall {
        return 0.0;
    }
    let mut offset_y = -super::CARRIED_DROP_PIXELS;
    if !entity.on_bridge()
        && let Some(terrain) = terrain
    {
        let coord = [(xyz[0] / 256) as i16, (xyz[1] / 256) as i16];
        let cell = foot_depth::depth_cell(terrain, None, None, coord);
        if cell.flags & 0x100 != 0
            && let Ok(floor) = crate::util::lepton::ground_height_leptons(
                cell.level as u8,
                cell.ramp,
                xyz[0],
                xyz[1],
            )
        {
            let deck_lift = cell.deck_z(floor).wrapping_sub(floor);
            if xyz[2].wrapping_sub(floor) >= deck_lift {
                let delta = if cell.flags & 0x800 != 0 {
                    [0, -1]
                } else {
                    [-1, 0]
                };
                let neighbor = [
                    cell.coord[0].wrapping_add(delta[0]),
                    cell.coord[1].wrapping_add(delta[1]),
                ];
                if foot_depth::depth_cell(terrain, None, None, neighbor).flags & 0x100 != 0 {
                    offset_y += crate::util::native_x87::adjust_for_z_standard(deck_lift) as f32;
                }
            }
        }
    }
    offset_y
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
pub(super) fn has_lifted_unit_shadow(entity: &ObjectRecord) -> bool {
    entity.category() == EntityCategory::Unit
        && !entity.on_carryall
        && (entity.is_falling_down()
            || matches!(
                entity.locomotor,
                Some(LocomotorKind::Jumpjet | LocomotorKind::Hover)
            ))
}

fn techno_shadow_admitted(entity: &ObjectRecord, no_shadow: bool) -> bool {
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
pub(super) fn locomotor_shadow_uncached(
    entity: &ObjectRecord,
    slope: UnitRenderSlopeState,
    angles: [f32; 2],
) -> bool {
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
pub(super) struct TurretShadowKeys {
    turret: UnitSpriteKey,
    barrel: UnitSpriteKey,
    offset: [f32; 2],
}

impl TurretShadowKeys {
    /// `None` unless Phobos is on and the type (or the global) enables it.
    pub(super) fn for_type(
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

/// A ground shadow is admitted and keyed once. Unmasked stencils and
/// Phobos gun shadows go below the sprites. A masked body goes above.
pub(super) struct GroundShadowDraw<'a> {
    pub(super) shadow: Option<(GroundUnitShadow, UnitSpriteKey)>,
    pub(super) atlas: &'a crate::render::unit_atlas::UnitAtlas,
    pub(super) drawer: VoxelDrawer,
    pub(super) posed: bool,
    pub(super) shadow_uncached: bool,
    pub(super) anchor: [f32; 2],
    pub(super) depth: f32,
    pub(super) voxel_adjust: f32,
    pub(super) draw_state: DrawState,
}

impl GroundShadowDraw<'_> {
    pub(super) fn before_body(
        &self,
        images: &mut VoxelImageCache,
        guns: Option<&TurretShadowKeys>,
        pieces: &mut Vec<ObjectPieceInstance>,
    ) {
        let Some((shadow, key)) = &self.shadow else {
            return;
        };
        if matches!(shadow, GroundUnitShadow::UnmaskedFallback) {
            let _ = self.emit_body(images, *shadow, key, pieces);
        }
        let Some(guns) = guns else {
            return;
        };
        for key in [&guns.turret, &guns.barrel] {
            let Some((selected, entry)) = atlas_get_with_frame_fallback(self.atlas, key) else {
                continue;
            };
            let key = selected.as_ref();
            let image = (!self.shadow_uncached).then(|| {
                crate::render::voxel_image_cache::VoxelImageKey::new(
                    crate::render::voxel_image_cache::VoxelCache::Shadow,
                    key.clone(),
                )
            });
            let uncached = draw_voxel_shadow(images, self.atlas, self.drawer, image, key);
            emit_shadow_stencil(
                entry,
                UnitTextureSource::Stable(entry.page),
                [
                    self.anchor[0] + guns.offset[0],
                    self.anchor[1] + guns.offset[1],
                ],
                self.depth,
                self.voxel_adjust,
                self.draw_state,
                uncached,
                1.0,
                pieces,
            );
        }
    }

    pub(super) fn after_body(
        &self,
        images: &mut VoxelImageCache,
        pieces: &mut Vec<ObjectPieceInstance>,
    ) -> Option<UnitSpriteEntry> {
        let (mask @ (GroundUnitShadow::Retained | GroundUnitShadow::PoseMasked(_)), key) =
            self.shadow.as_ref()?
        else {
            return None;
        };
        self.emit_body(images, *mask, key, pieces)
            .filter(|_| matches!(mask, GroundUnitShadow::Retained))
    }

    fn emit_body(
        &self,
        images: &mut VoxelImageCache,
        shadow: GroundUnitShadow,
        key: &UnitSpriteKey,
        pieces: &mut Vec<ObjectPieceInstance>,
    ) -> Option<UnitSpriteEntry> {
        let lookup_key =
            shadow_lookup_key(key.clone(), matches!(shadow, GroundUnitShadow::Retained));
        let (drawn, entry, source) = match shadow {
            GroundUnitShadow::PoseMasked(entry) => {
                (key, entry, UnitTextureSource::Pose(entry.page))
            }
            GroundUnitShadow::Retained | GroundUnitShadow::UnmaskedFallback => {
                let (drawn, entry) = [&lookup_key, key]
                    .into_iter()
                    .find_map(|drawn| self.atlas.get(drawn).map(|entry| (drawn, entry)))?;
                (drawn, entry, UnitTextureSource::Stable(entry.page))
            }
        };
        let image = if self.shadow_uncached {
            None
        } else if self.posed {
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
        let uncached_bit_blit = draw_voxel_shadow(images, self.atlas, self.drawer, image, drawn);
        emit_shadow_stencil(
            entry,
            source,
            self.anchor,
            self.depth,
            self.voxel_adjust,
            self.draw_state,
            uncached_bit_blit,
            1.0,
            pieces,
        );
        Some(entry)
    }
}

fn draw_voxel_shadow(
    images: &mut VoxelImageCache,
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
pub(super) fn lifted_unit_shadow_pose(
    entity: &ObjectRecord,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    geometry: &VehicleGeometry,
) -> Option<crate::render::unit_shadow::UnitShadowPose> {
    lifted_shadow_at(entity, terrain, geometry, None)
}

fn lifted_shadow_at(
    entity: &ObjectRecord,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    geometry: &VehicleGeometry,
    flat_level: Option<i8>,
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
        |coord| match flat_level {
            Some(level) => crate::render::foot_depth::DepthCell {
                coord,
                level,
                ..Default::default()
            },
            None => foot_depth::depth_cell(terrain, None, None, coord),
        },
    )?;
    geometry.align_shadow(&mut shadow.anchor);
    shadow.anchor[1] -= f32::from(entity.ion_blast_lift_pixels());
    Some(shadow)
}

/// Voxel parts whose draw was replaced by HD art pictures (`hd_units`),
/// kept on the stack so [`emit_lifted_unit_shadow`] still stamps the
/// unit's native voxel silhouette into its lifted shadow mask.
#[derive(Default)]
pub(super) struct LiftedShadowParts {
    parts: [Option<UnitShadowPart>; 3],
}

impl LiftedShadowParts {
    pub(super) fn push(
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
        if let Some(slot) = self.parts.iter_mut().find(|p| p.is_none()) {
            *slot = Some(UnitShadowPart {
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
        }
    }
}

fn lifted_shadow_mask_parts(
    pieces: &[ObjectPieceInstance],
    picture_shadow_parts: LiftedShadowParts,
    body_anchor: [f32; 2],
) -> impl Iterator<Item = UnitShadowPart> + Clone + '_ {
    let pieces = if picture_shadow_parts.parts[0].is_some() {
        &[][..]
    } else {
        pieces
    };
    picture_shadow_parts
        .parts
        .into_iter()
        .flatten()
        .chain(pieces.iter().filter_map(move |piece| {
            let (page, posed) = match piece.target {
                ObjectTexture::UnitAtlasPage(page) => (page, false),
                ObjectTexture::UnitPosePage(page) => (page, true),
                _ => return None,
            };
            let sprite = &piece.instance;
            Some(UnitShadowPart {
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
        }))
}

/// Resolve admission, the live ground anchor and mask once. A grouped
/// flight and an individual stencil must make identical decisions here.
pub(super) fn admitted_lifted_shadow(
    scene: &UnitScene<'_>,
    entity: &ObjectRecord,
    geometry: &VehicleGeometry,
    no_shadow: bool,
    band: EntityDrawBand,
    flat_level: Option<i8>,
) -> Option<crate::render::unit_shadow::UnitShadowPose> {
    if !has_lifted_unit_shadow(entity) || !unit_shadow_admitted(entity, no_shadow, band) {
        return None;
    }
    lifted_shadow_at(
        entity,
        scene.runtime.view().resolved_terrain()?,
        geometry,
        flat_level,
    )
}

/// The original Unit suffix follows stable, split-gun and posed bodies alike.
/// Its composed mask reads those exact pieces; a high-flight stencil is
/// unmasked, and positive low flight uses the existing frame-local pages.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_lifted_unit_shadow(
    scene: &UnitScene<'_>,
    parts: &mut super::FrameParts,
    cache: &mut VxlPoseFrameCache,
    images: &mut VoxelImageCache,
    drawer: VoxelDrawer,
    entity: &ObjectRecord,
    type_id: &str,
    body_anchor: [f32; 2],
    geometry: &VehicleGeometry,
    z_adjust: i32,
    slope_state: UnitRenderSlopeState,
    pose: crate::render::unit_shadow::UnitShadowPose,
    draw_state: DrawState,
    pieces: &mut Vec<ObjectPieceInstance>,
    picture_shadow_parts: LiftedShadowParts,
) {
    let rules = scene.rules;
    let atlas = scene.atlas;
    use crate::render::unit_shadow::UnitShadowMask;
    let view = scene.runtime.view();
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
    use crate::render::voxel_image_cache::{VoxelCache, VoxelImageKey};
    let image = image
        .filter(|_| !drawer.disable_shadow_cache)
        .map(|sprite| VoxelImageKey::new(VoxelCache::Shadow, sprite));
    // Only the stencil is reusable. The mask below still reads this body's
    // parts and the current height, including on a stencil cache hit.
    let Some(stencil) = parts.resolve(images, drawer.use_buffer, image, &key, |images, image| {
        let bit_blit = draw_voxel_shadow(images, atlas, drawer, image, &key);
        let entry = atlas.get(&key).filter(|e| e.native_draw_bounds.is_some())?;
        Some(super::VoxelPartDraw {
            entry,
            source: UnitTextureSource::Stable(entry.page),
            bit_blit,
        })
    }) else {
        return;
    };
    let entry = stencil.entry;
    let uncached_bit_blit = stencil.bit_blit;
    let (entry, source) = if pose.mask == UnitShadowMask::None {
        (entry, stencil.source)
    } else {
        let parts = lifted_shadow_mask_parts(pieces, picture_shadow_parts, body_anchor);
        let flushes = images.flushes();
        if pose.mask == UnitShadowMask::Retained {
            if !atlas.prepare_native_shadow_with(&key, flushes, |body| {
                cache.stamp_shadow_parts(atlas, parts, body)
            }) {
                return;
            }
            (entry, UnitTextureSource::Stable(entry.page))
        } else {
            let Some(entry) = cache.render_unit_shadow(atlas, &key, pose.mask_offset, parts) else {
                return;
            };
            (entry, UnitTextureSource::Pose(entry.page))
        }
    };
    let depth = body_sort_depth(
        scene.presentation,
        entity,
        pose.anchor[1] + entry.offset_y + entry.pixel_size[1],
        entity.position.z(),
        geometry.lift_correction,
        scene.frame.high_terrain_lift(),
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
pub(super) fn model_shadow_draw(
    scene: &UnitScene<'_>,
    entity: &ObjectRecord,
    types: [&str; 2],
    no_shadow: bool,
    band: EntityDrawBand,
    aircraft_shadow: Option<&crate::render::aircraft_shadow::AircraftShadowPose>,
    geometry: &VehicleGeometry,
    body_z_adjust: i32,
    body_facing: u8,
    shadow_slope: u8,
    body_anchor: [f32; 2],
) -> Option<model_units::ModelShadowDraw> {
    let rules = scene.rules;
    use model_units::{ModelShadowDraw, ShadowDepth};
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
            z_adjust: foot_depth::unit_z_adjust(
                scene.depth_world(),
                entity,
                false,
                Some([geometry.xyz[0], geometry.xyz[1], pose.world_z]),
            ) as f32,
        });
    }
    if !unit_shadow_admitted(entity, no_shadow, band) {
        return None;
    }
    let z_adjust = body_z_adjust as f32;
    if has_lifted_unit_shadow(entity) {
        let runtime = scene.runtime;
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
pub(super) fn aircraft_draw_shadow(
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
        |coord| foot_depth::depth_cell(terrain, None, None, coord),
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

pub(super) fn emit_aircraft_shadow_sprite(
    scene: &UnitScene<'_>,
    images: &mut VoxelImageCache,
    drawer: VoxelDrawer,
    entity: &ObjectRecord,
    type_id: &str,
    frame: u32,
    pose: crate::render::aircraft_shadow::AircraftShadowPose,
    xyz: [i32; 3],
    draw_state: DrawState,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    let rules = scene.rules;
    let atlas = scene.atlas;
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
        images,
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
        scene.presentation,
        pose.anchor[1] + entry.offset_y + entry.pixel_size[1],
        0,
    );
    let z_adjust = foot_depth::unit_z_adjust(
        scene.depth_world(),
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

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "unit_shadow_draw_tests.rs"]
mod tests;
