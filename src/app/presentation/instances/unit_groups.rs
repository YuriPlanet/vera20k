//! Stable vehicle parts can share one input record. A new combination goes
//! through the ordinary visitor first, including all image fills, cache
//! invalidation and native masking decisions.

use super::*;

use crate::render::foot_depth::gpu::{GRADIENT_MASK, MAX_ADJUST};
use crate::render::unit_shadow::{UnitShadowMask, UnitShadowPose};
use crate::render::voxel_groups::VoxelGroups;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "unit_group_tests.rs"]
mod tests;

/// Exclude anything that can alter the cache, move or scale the
/// stencil, require a different compositor, or change depth admission.
pub(super) fn can_group(
    scene: &UnitScene<'_>,
    entity: &ObjectRecord,
    drawer: VoxelDrawer,
    state: DrawState,
    depth: UnitDepth,
) -> bool {
    !drawer.disable_voxel_cache
        && !drawer.disable_shadow_cache
        && !depth.split
        && depth.z_adjust.unsigned_abs() <= MAX_ADJUST as u32
        && state.fx_flags & !crate::render::draw_state::FX_SUBPIXEL == 0
        && state.fx_params[..3] == [1., 0., 1.]
        && !scene
            .rules
            .is_some_and(|r| r.phobos() && r.phobos_visuals.height_scaling_active())
        && scene
            .presentation
            .unit_waterline(entity.stable_id(), false, None)
            .is_none()
}

/// A low flying shadow needs the current body's pixels every time.
/// Ground masks and unmasked high flight only need the retained image.
#[allow(clippy::too_many_arguments)]
pub(super) fn stable_shadow(
    entity: &ObjectRecord,
    lifted: Option<&UnitShadowPose>,
    band: EntityDrawBand,
    no_shadow: bool,
    shadow_slope: u8,
    slope: UnitRenderSlopeState,
    angles: [f32; 2],
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> bool {
    match (entity.locomotor, lifted) {
        (Some(LocomotorKind::Jumpjet), Some(pose)) => pose.mask != UnitShadowMask::Fresh,
        (Some(LocomotorKind::Drive), None) => {
            shadow_slope == 0
                && !shadows::has_lifted_unit_shadow(entity)
                && shadows::unit_shadow_admitted(entity, no_shadow, band)
                && !shadows::locomotor_shadow_uncached(entity, slope, angles)
                && !rules.is_some_and(|r| r.phobos())
        }
        _ => false,
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
enum Stencil {
    Ground,
    Lifted,
    LiftedMasked,
}

/// Barrel pitch is latched by the first image fill for this gun. The
/// generation fences that pitch and the first-fill mask. Local gun order
/// uses the full facing even when two facings select the same picture.
#[derive(Copy, Clone, PartialEq, Eq, Hash)]
pub(super) struct GroupKey {
    pub(super) generation: u64,
    model: crate::sim::intern::InternedId,
    body_frame: u32,
    gun_frame: u32,
    hull: u8,
    gun: u8,
    stencil: u8,
    slope: u8,
    mask: Stencil,
    turret_first: bool,
}

impl GroupKey {
    pub(super) fn new(
        generation: u64,
        model: crate::sim::intern::InternedId,
        frames: (u32, u32),
        hull: u8,
        gun: u16,
        shadow: Option<&UnitShadowPose>,
    ) -> Self {
        Self {
            generation,
            model,
            body_frame: frames.0,
            gun_frame: frames.1,
            hull: canonical_unit_facing(hull),
            gun: canonical_turret_facing(gun),
            stencil: shadow.map_or_else(|| canonical_unit_facing(hull), |s| s.facing),
            slope: shadow.map_or(0, |s| s.slope),
            mask: match shadow {
                None => Stencil::Ground,
                Some(s) if s.mask == UnitShadowMask::Retained => Stencil::LiftedMasked,
                Some(_) => Stencil::Lifted,
            },
            turret_first: native_turret_barrel_order(gun, true, false)[0],
        }
    }
}

#[derive(Clone, Copy)]
struct Rectangle {
    offset: [f32; 2],
    size: [f32; 2],
}

pub(super) struct GroupShape {
    page: usize,
    slot: u32,
    rects: [Option<Rectangle>; 4],
}

impl GroupShape {
    /// Cache only when every part used the same retained atlas page.
    /// A pool flush between them invalidates the whole combination.
    pub(super) fn learn(
        groups: &mut VoxelGroups,
        parts: &FrameParts,
        key: GroupKey,
        pieces: &[ObjectPieceInstance],
        ground: Option<UnitSpriteEntry>,
    ) -> Option<Self> {
        let (body, middle, shadow) = match pieces {
            [body, mid @ .., shadow] if (1..=2).contains(&mid.len()) => (body, mid, shadow),
            _ => return None,
        };
        let ObjectTexture::UnitAtlasPage(page) = body.target else {
            return None;
        };
        let shape = |layer: VxlLayer, facing: u8, piece: &ObjectPieceInstance| {
            let is_shadow = layer == VxlLayer::Shadow;
            let entry = if key.mask == Stencil::Ground && is_shadow {
                ground?
            } else {
                let index = FrameParts::index(layer, facing);
                let resolved = parts.slots.get(index)?.as_ref()?;
                let part = resolved.draw?;
                if key.generation != resolved.generation
                    || resolved.key.layer != layer
                    || resolved.key.facing != facing
                    || (is_shadow
                        && (key.mask == Stencil::LiftedMasked)
                            != (resolved.key.frame
                                == crate::render::unit_atlas::GROUNDED_SHADOW_FRAME_FLAG))
                    || part.source != UnitTextureSource::Stable(page)
                {
                    return None;
                }
                part.entry
            };
            let sprite = &piece.instance;
            let gradient = if is_shadow {
                VOXEL_Z_GRADIENT
            } else {
                pack_voxel_z_gradient(ZGradient::Vertical, false)
            };
            let flags = if is_shadow {
                crate::render::draw_state::FX_SHADOW
            } else {
                0
            };
            (entry.page == page
                && entry.native_draw_bounds.is_some()
                && piece.target == body.target
                && piece.render_z == RenderZPolicy::ReadOnly
                && entry.uv_origin == sprite.uv_origin
                && entry.uv_size == sprite.uv_size
                && entry.pixel_size == sprite.size
                && sprite.source_palette == 0
                && sprite.alpha == 1.0
                && sprite.affine == [0.0; 4]
                && sprite.draw_state.fx_params[..3] == [1., 0., 1.]
                && sprite.z_adjust == body.instance.z_adjust
                && sprite.z_gradient & GRADIENT_MASK == gradient
                && sprite.draw_state.fx_flags & !crate::render::draw_state::FX_SUBPIXEL == flags)
                .then_some(entry)
        };
        let hull = shape(VxlLayer::Body, key.hull, body)?;
        let (first, second) = if let [first, second] = middle {
            let order = if key.turret_first {
                [VxlLayer::Turret, VxlLayer::Barrel]
            } else {
                [VxlLayer::Barrel, VxlLayer::Turret]
            };
            (
                shape(order[0], key.gun, first)?,
                Some(shape(order[1], key.gun, second)?),
            )
        } else {
            (shape(VxlLayer::Turret, key.gun, &middle[0])?, None)
        };
        let stencil = shape(VxlLayer::Shadow, key.stencil, shadow)?;
        let sprites = [Some(hull), Some(first), second, Some(stencil)];
        let bounds =
            composite_draw_bounds(sprites[..3].iter().copied().flatten().map(|s| (s, [0.; 2])));
        Some(Self {
            page,
            slot: groups.insert(sprites, bounds.depth_rect(false).0)?,
            rects: sprites.map(|slot| {
                slot.map(|entry| Rectangle {
                    offset: [entry.offset_x, entry.offset_y],
                    size: entry.pixel_size,
                })
            }),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn piece(
        &self,
        center: [f32; 2],
        shadow: [f32; 2],
        state: DrawState,
        tint: [f32; 3],
        palette_light: crate::render::palette_light::PaletteLight,
        depth: UnitDepth,
        visible: impl Fn([f32; 2], [f32; 2]) -> bool,
    ) -> (ObjectPieceInstance, bool) {
        // Mixed passes need a conservative outer box. Motion tracking must
        // still use the individual footprints, including the ground shadow.
        let mut start = [f32::INFINITY; 2];
        let mut end = [f32::NEG_INFINITY; 2];
        let mut seen = false;
        for (rect, anchor) in self.rects.iter().zip([center, center, center, shadow]) {
            let Some(rect) = rect else {
                continue;
            };
            let p = [anchor[0] + rect.offset[0], anchor[1] + rect.offset[1]];
            seen = seen || visible(p, rect.size);
            for axis in 0..2 {
                start[axis] = start[axis].min(p[axis]);
                end[axis] = end[axis].max(p[axis] + rect.size[axis]);
            }
        }
        // The visible pose already belongs to motion tracking, picking
        // and attached effects. Send its two anchors in the UV lanes and
        // the rectangle table index in place of the default palette.
        (
            ObjectPieceInstance {
                target: ObjectTexture::VoxelGroup(self.page),
                render_z: RenderZPolicy::ReadOnly,
                instance: SpriteInstance {
                    position: start,
                    size: [end[0] - start[0], end[1] - start[1]],
                    uv_origin: center,
                    uv_size: shadow,
                    tint,
                    alpha: 1.,
                    draw_state: state,
                    z_adjust: depth.z_adjust as f32,
                    z_gradient: pack_voxel_z_gradient(ZGradient::Vertical, false)
                        | depth.terrain_bits,
                    palette_light,
                    source_palette: self.slot
                        | if state.fx_flags & crate::render::draw_state::FX_SUBPIXEL != 0 {
                            0x10000
                        } else {
                            0
                        },
                    ..Default::default()
                },
            },
            seen,
        )
    }
}
