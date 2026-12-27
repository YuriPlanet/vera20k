// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! HD voxel pictures keep their native page coordinates at double density.
//! Allocating only the rows in use leaves the UVs of cached parts unchanged.

use super::{BatchRenderer, UnitAtlas, UnitSpriteEntry, atlas_growth};

/// Four subpixel occupancy bits per native pixel, shared by body masks and
/// shadow templates. The palette and auxiliary depth do not survive upload.
pub(super) struct Coverage(Vec<u8>);

impl Coverage {
    pub(super) fn new(samples: &[u8], width: u32) -> Self {
        let stride = 2 * width as usize;
        let mut masks = Vec::with_capacity(samples.len() / 4);
        for rows in samples.chunks_exact((2 * stride).max(1)) {
            let (top, bottom) = rows.split_at(stride);
            for (a, b) in top.chunks_exact(2).zip(bottom.chunks_exact(2)) {
                masks.push(
                    u8::from(a[0] != 0)
                        | (u8::from(a[1] != 0) << 1)
                        | (u8::from(b[0] != 0) << 2)
                        | (u8::from(b[1] != 0) << 3),
                );
            }
        }
        Self(masks)
    }

    pub(super) fn masks(&self) -> &[u8] {
        &self.0
    }

    /// Rebuild the visible 2× stencil, removing only the samples covered
    /// by the unit's parts. The original template stays intact for reuse.
    pub(super) fn masked(&self, width: u32, at: impl Fn(i32, i32) -> u8) -> Vec<u8> {
        let mut samples = vec![0; self.0.len() * 4];
        let w = width as usize;
        for (i, &stencil) in self.0.iter().enumerate() {
            if stencil == 0 {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let bits = stencil & !at(x as i32, y as i32);
            let start = 4 * w * y + 2 * x;
            for (bit, delta) in [0, 1, 2 * w, 2 * w + 1].into_iter().enumerate() {
                samples[start + delta] = (bits >> bit) & 1;
            }
        }
        samples
    }
}

/// A zero palette index is a real hole on an HD picture. The second byte
/// distinguishes that hole from a part without an HD picture on this page.
pub(in crate::render) fn write_hd_indices(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    origin: [u32; 2],
    size: [u32; 2],
    indices: &[u8],
    present: bool,
) {
    let texels: Vec<_> = indices
        .iter()
        .flat_map(|&index| [index, u8::from(present)])
        .collect();
    atlas_growth::write_texels(queue, texture, origin, size, 2, &texels);
}

fn hd_origin(entry: &UnitSpriteEntry, page: [u32; 2]) -> [u32; 2] {
    std::array::from_fn(|axis| 2 * (entry.uv_origin[axis] * page[axis] as f32).round() as u32)
}

impl UnitAtlas {
    pub(super) fn upload_hd_pages(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
    ) {
        let resident = self.resident.get_mut();
        let mut rows = vec![0; resident.page_sizes.len()];
        for &index in &resident.hd_uploads {
            let entry = &resident.pictures[index].entry;
            let top = hd_origin(entry, resident.page_sizes[entry.page])[1];
            rows[entry.page] = rows[entry.page].max(top + 2 * entry.pixel_size[1] as u32);
        }

        self.hd_pages.resize_with(rows.len(), || None);
        for (page, needed) in rows.into_iter().enumerate() {
            let slot = &mut self.hd_pages[page];
            if needed == 0
                || slot
                    .as_ref()
                    .is_some_and(|old| old.texture().height() >= needed)
            {
                continue;
            }
            let [width, full_height] = resident.page_sizes[page].map(|side| side * 2);
            if width > self.max_texture_dim || full_height > self.max_texture_dim {
                continue;
            }
            let height = needed.next_power_of_two().min(full_height);
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("HD unit atlas page"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rg8Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            if let Some(old) = slot {
                // Copy before this frame's writes, including any re-masked
                // stencils that replace an older region on the same page.
                let mut encoder = device.create_command_encoder(&Default::default());
                encoder.copy_texture_to_texture(
                    old.texture().as_image_copy(),
                    texture.as_image_copy(),
                    old.texture().size(),
                );
                queue.submit([encoder.finish()]);
            }
            let view = texture.create_view(&Default::default());
            batch.bind_unit_atlas_hd(device, &mut self.pages[page], &view);
            *slot = Some(view);
        }

        for index in resident.hd_uploads.drain(..) {
            let picture = &mut resident.pictures[index];
            let entry = &picture.entry;
            let Some(pixels) = picture.pending_hd.take() else {
                continue;
            };
            if let Some(view) = &self.hd_pages[entry.page] {
                write_hd_indices(
                    queue,
                    view.texture(),
                    hd_origin(entry, resident.page_sizes[entry.page]),
                    entry.pixel_size.map(|v| 2 * v as u32),
                    &pixels,
                    true,
                );
            }
        }
    }
}
