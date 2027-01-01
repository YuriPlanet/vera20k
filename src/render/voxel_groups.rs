//! One instance per compatible vehicle. A template holds two texels per
//! part (hull, gun parts in draw order, shadow) and a final texel for the
//! unpadded depth rectangles relative to the body and shadow anchors.

use super::foot_depth::gpu::{DepthPages, bounded_view};
use super::unit_atlas::UnitSpriteEntry;

/// Scratch for one display walk. Only the allocation and a hint about
/// the cost of the next walk survive a frame.
#[derive(Default)]
pub struct VoxelTables {
    pub depth: DepthPages,
    pub groups: VoxelGroups,
    pub visible_units: usize,
}

/// Only expose the tables this picture can use. Reusing sprite geometry
/// pays off in smaller crowds than packing a grid of terrain samples.
#[derive(Default)]
pub struct VoxelInputs<'a> {
    pub groups: Option<&'a mut VoxelGroups>,
    pub depth: Option<&'a mut DepthPages>,
}

impl VoxelTables {
    /// Last frame's admitted voxel count estimates whether the uploads
    /// will pay off. A camera jump changes the choice for just one frame.
    pub fn begin(&mut self, view_height: f32, pan: f32) -> VoxelInputs<'_> {
        const GROUP_MIN: usize = 2_048;
        const DEPTH_MIN: usize = 5_000;
        self.depth.clear();
        self.groups.shapes.clear();
        let visible = std::mem::take(&mut self.visible_units);
        if !bounded_view(view_height, pan) {
            return VoxelInputs::default();
        }
        VoxelInputs {
            groups: (visible >= GROUP_MIN).then_some(&mut self.groups),
            depth: (visible >= DEPTH_MIN).then_some(&mut self.depth),
        }
    }
}

const CAPACITY: usize = 2048;
const COLUMNS: usize = 9;
type Template = [[f32; 4]; COLUMNS];

#[derive(Default)]
pub struct VoxelGroups {
    shapes: Vec<Template>,
}

impl VoxelGroups {
    pub fn insert(
        &mut self,
        parts: [Option<UnitSpriteEntry>; 4],
        body_rect: [f32; 2],
    ) -> Option<u32> {
        let slot = self.shapes.len();
        if slot == CAPACITY {
            return None;
        }
        let [_, top, _, height] = parts[3]?.native_draw_bounds?;
        let mut shape = [[0.0; 4]; COLUMNS];
        for (i, sprite) in parts.iter().enumerate() {
            let Some(sprite) = sprite else {
                continue;
            };
            let [u, v] = sprite.uv_origin;
            let [du, dv] = sprite.uv_size;
            let [w, h] = sprite.pixel_size;
            shape[2 * i] = [u, v, du, dv];
            shape[2 * i + 1] = [sprite.offset_x, sprite.offset_y, w, h];
        }
        shape[8] = [body_rect[0], body_rect[1], top as f32, height as f32];
        self.shapes.push(shape);
        Some(slot as u32)
    }

    pub(crate) fn rows(&self) -> &[Template] {
        &self.shapes
    }
}

const fn extent(rows: usize) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: COLUMNS as u32,
        height: rows as u32,
        depth_or_array_layers: 1,
    }
}

pub(crate) fn texture(device: &wgpu::Device) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("Voxel unit sprites"),
        size: extent(CAPACITY),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    #[test]
    fn crowd_hint_only_selects_a_path_and_never_restores_a_previous_table() {
        let mut tables = VoxelTables::default();
        assert!(tables.begin(1080., 0.).groups.is_none());
        tables.visible_units = 3_000;
        let inputs = tables.begin(1080., 0.);
        assert!(inputs.groups.is_some() && inputs.depth.is_none());
        tables.visible_units = 25_000;
        let inputs = tables.begin(1080., 0.);
        assert!(inputs.groups.is_some() && inputs.depth.is_some());
        let mut key = 0;
        for _ in 0..128 {
            key =
                tables
                    .depth
                    .gradient([83, 40], 0, |coord| crate::render::foot_depth::DepthCell {
                        coord,
                        ..Default::default()
                    });
        }
        assert_ne!(key, 0);
        let part = UnitSpriteEntry {
            page: 3,
            uv_origin: [0., 0.],
            uv_size: [1., 1.],
            pixel_size: [8., 8.],
            offset_x: -4.,
            offset_y: -4.,
            native_draw_bounds: Some([-4, -4, 8, 8]),
        };
        for i in 0..CAPACITY {
            assert_eq!(
                tables.groups.insert([Some(part); 4], [-4., 8.]),
                Some(i as u32)
            );
        }
        assert_eq!(tables.groups.insert([Some(part); 4], [-4., 8.]), None);
        assert!(tables.begin(1080., 0.).groups.is_none());
        assert!(tables.groups.rows().is_empty());
        assert!(tables.depth.rows().is_empty());
        tables.visible_units = 25_000;
        assert!(tables.begin(20_000., 0.).groups.is_none());
        tables.visible_units = 25_000;
        assert!(tables.begin(1080., 25_000.).depth.is_none());
    }
}
