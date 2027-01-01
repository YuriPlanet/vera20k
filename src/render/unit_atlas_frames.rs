//! Sprite admission for a voxel model. A range describes one layer of
//! one gun or body. Keys are tested only when a picture is first requested.
use super::{
    AssetManager, GROUNDED_SHADOW_FRAME_FLAG, RuleSet, ShadowModel, UnitAtlasDemand, UnitSpriteKey,
    VxlLayer, building_voxel_names, unit_atlas_variants, vxl_raster,
};
use crate::render::vxl_raster::UNIT_FACING_STEP;
use crate::rules::voxel_asset_catalog::LoadedVoxelModel;
use crate::rules::voxel_frame_catalog::frame_layers;
use crate::util::voxel_slope::row_slope;
use smol_str::SmolStr;
use std::collections::BTreeMap;
use std::ops::Range;

/// Every pitch step a unit's barrel is drawn at. Unlimbo is the only writer
/// of a unit's barrel elevation: it snaps it level and turns it toward the
/// `FireAngle=` target ([`crate::sim::game_entity_state::unlimbo_barrel_target`]),
/// so the steps are those along that turn's short arc, `d32 - 8` of each
/// heading.
pub fn unit_barrel_pitches(fire_angle: i32) -> Vec<i8> {
    use crate::sim::game_entity_state::{BARREL_LEVEL, unlimbo_barrel_target};
    let arc = i32::from(unlimbo_barrel_target(fire_angle).wrapping_sub(BARREL_LEVEL) as i16);
    let mut pitches = Vec::new();
    // One step spans 0x800; sampling every 0x100 visits each one.
    for turned in (0..=arc.abs()).step_by(0x100) {
        let heading = BARREL_LEVEL.wrapping_add((turned * arc.signum()) as u16);
        let pitch = vxl_raster::voxel_facing_step_u16(heading) as i8 - 8;
        if !pitches.contains(&pitch) {
            pitches.push(pitch);
        }
    }
    pitches
}

#[derive(Debug, PartialEq, Eq)]
struct Layer {
    kind: VxlLayer,
    gun: i32,
    frames: Range<u32>,
    max_slope: u8,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct ModelFrames {
    layers: Vec<Layer>,
    pitches: Vec<i8>,
    fixed_barrel: bool,
}

impl ModelFrames {
    pub(super) fn load(
        name: &str,
        ground: bool,
        parts: Option<&LoadedVoxelModel>,
        assets: &AssetManager,
        rules: Option<&RuleSet>,
    ) -> Self {
        let mut layers = Vec::new();
        let mut hull_frames = 1;
        for (kind, gun, count) in frame_layers(parts, assets, name, rules) {
            if matches!(kind, VxlLayer::Composite | VxlLayer::Body) {
                hull_frames = count;
            }
            layers.push(Layer {
                kind,
                gun,
                frames: 0..count,
                max_slope: if ground { 16 } else { 0 },
            });
        }
        // Keep the diagnostic frame order stable. Only the barrel of a
        // building that also has a turret always draws its first frame.
        layers.sort_unstable_by_key(|layer| (layer.kind, layer.gun));
        let fixed_barrel = building_voxel_names(name, rules).is_some()
            && layers
                .iter()
                .any(|l| l.kind == VxlLayer::Turret && l.gun == 0);
        let pitches = rules
            .and_then(|rules| rules.object(name))
            .map_or_else(|| vec![0], |o| unit_barrel_pitches(o.fire_angle));
        let shadow = rules.and_then(|rules| ShadowModel::for_type(rules, name));
        let aircraft = shadow.is_some_and(|s| s.aircraft);
        let jumpjet = shadow.is_some_and(|s| s.jumpjet);
        if ground || aircraft || jumpjet {
            let count = if aircraft { hull_frames } else { 1 };
            layers.push(Layer {
                kind: VxlLayer::Shadow,
                gun: 0,
                frames: 0..count,
                max_slope: 16,
            });
            if shadow.is_some() && !aircraft {
                let first = GROUNDED_SHADOW_FRAME_FLAG;
                layers.push(Layer {
                    kind: VxlLayer::Shadow,
                    gun: 0,
                    frames: first..first + 1,
                    max_slope: if jumpjet { 16 } else { 0 },
                });
            }
        }
        Self {
            layers,
            pitches,
            fixed_barrel,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    pub(super) fn counts(&self) -> impl Iterator<Item = (VxlLayer, i32, u32)> + '_ {
        self.layers
            .iter()
            .filter(|l| l.kind != VxlLayer::Shadow)
            .map(|l| (l.kind, l.gun, l.frames.end))
    }

    fn drawable_frames(&self, l: &Layer) -> Range<u32> {
        if self.fixed_barrel && l.kind == VxlLayer::Barrel {
            0..1
        } else {
            l.frames.clone()
        }
    }

    fn pitches(&self, kind: VxlLayer) -> &[i8] {
        if kind == VxlLayer::Barrel {
            &self.pitches
        } else {
            &[0]
        }
    }

    pub(super) fn admits(&self, key: &UnitSpriteKey) -> bool {
        key.facing.is_multiple_of(UNIT_FACING_STEP)
            && self.pitches(key.layer).contains(&key.barrel_pitch)
            && self.layers.iter().any(|layer| {
                layer.kind == key.layer
                    && layer.gun == key.turret_index
                    && row_slope(key.slope_type) <= layer.max_slope
                    && self.drawable_frames(layer).contains(&key.frame)
            })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn set_test_count(&mut self, kind: VxlLayer, gun: i32, count: u32) {
        self.layers.retain(|l| (l.kind, l.gun) != (kind, gun));
        self.layers.push(Layer {
            kind,
            gun,
            frames: 0..count,
            max_slope: 0,
        });
    }

    #[cfg(all(test, tests_render_s_z))]
    pub(super) fn keys(&self, name: &SmolStr) -> Vec<UnitSpriteKey> {
        let mut keys = Vec::new();
        for l in &self.layers {
            for frame in self.drawable_frames(l) {
                for slope_type in 0..=l.max_slope {
                    for &barrel_pitch in self.pitches(l.kind) {
                        for facing in (0..=u8::MAX).step_by(UNIT_FACING_STEP as usize) {
                            let key = UnitSpriteKey {
                                type_id: name.clone(),
                                turret_index: l.gun,
                                layer: l.kind,
                                frame,
                                facing,
                                slope_type,
                                barrel_pitch,
                            };
                            assert!(self.admits(&key));
                            keys.push(key);
                        }
                    }
                }
            }
        }
        keys
    }
}

/// A ground occurrence widens a shared model's slope range.
pub(super) fn variants(
    demand: &UnitAtlasDemand,
    rules: Option<&RuleSet>,
) -> BTreeMap<SmolStr, bool> {
    let mut variants = BTreeMap::new();
    for (types, ground) in [(&demand.ground, true), (&demand.air, false)] {
        for name in types {
            for id in unit_atlas_variants(name, rules) {
                variants.entry(SmolStr::new(id)).or_insert(ground);
            }
        }
    }
    for id in &demand.turrets {
        variants.entry(SmolStr::new(id)).or_insert(false);
    }
    variants
}
