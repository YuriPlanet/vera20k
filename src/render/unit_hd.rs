// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! HD voxel pictures keep their native page coordinates at double density.
//! Allocating only the rows in use leaves the UVs of cached parts unchanged.

use super::{BatchRenderer, UnitAtlas, UnitSpriteEntry, atlas_growth};

/// Each pixel has four subpixel occupancy bits. Pairs share a byte, even
/// across odd-width rows. Keep the exact count for the last half-byte.
pub(super) struct Coverage {
    packed: Vec<u8>,
    len: usize,
}

impl Coverage {
    pub(super) fn new(samples: &[u8], width: u32) -> Self {
        let stride = 2 * width as usize;
        let len = samples.len() / 4;
        let mut packed = Vec::with_capacity(len.div_ceil(2));
        let mut low = None;
        for rows in samples.chunks_exact((2 * stride).max(1)) {
            let (top, bottom) = rows.split_at(stride);
            for (a, b) in top.chunks_exact(2).zip(bottom.chunks_exact(2)) {
                let bits = u8::from(a[0] != 0)
                    | (u8::from(a[1] != 0) << 1)
                    | (u8::from(b[0] != 0) << 2)
                    | (u8::from(b[1] != 0) << 3);
                if let Some(first) = low.take() {
                    packed.push(first | (bits << 4));
                } else {
                    low = Some(bits);
                }
            }
        }
        if let Some(last) = low {
            packed.push(last);
        }
        Self { packed, len }
    }

    pub(super) fn mask(&self, index: usize) -> u8 {
        (self.packed[index / 2] >> ((index & 1) * 4)) & 15
    }

    /// Rebuild the visible 2× stencil, removing only the samples covered
    /// by the unit's parts. The original template stays intact for reuse.
    pub(super) fn masked(&self, width: u32, at: impl Fn(i32, i32) -> u8) -> Vec<u8> {
        let mut samples = vec![0; self.len * 4];
        let w = width as usize;
        for i in 0..self.len {
            let stencil = self.mask(i);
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

/// The native page supplies the logical size. HD and native-only pictures
/// use separate bindings, so an HD page stores one byte per texel, including
/// zero for a transparent sample. Only its populated rows need backing.
pub(in crate::render) fn grow_hd_page(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    native: &mut crate::render::batch::BatchTexture,
    slot: &mut Option<wgpu::TextureView>,
    needed: u32,
    preserve: bool,
) {
    if needed == 0
        || slot
            .as_ref()
            .is_some_and(|v| v.texture().height() >= needed)
    {
        return;
    }
    let width = 2 * native.width;
    let height = needed.next_power_of_two().min(2 * native.height);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("HD voxel indices"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    if preserve && let Some(old) = slot {
        // Submit before this frame's writes, including replacement stencils.
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_texture(
            old.texture().as_image_copy(),
            texture.as_image_copy(),
            old.texture().size(),
        );
        queue.submit([encoder.finish()]);
    }
    let view = texture.create_view(&Default::default());
    batch.bind_unit_atlas_hd(device, native, &view);
    *slot = Some(view);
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
        let mut rows = vec![0; resident.page_slots.len()];
        for &index in &resident.hd_uploads {
            let entry = &resident.pictures[index].entry;
            let top = hd_origin(entry, resident.page_slots[entry.page].size)[1];
            rows[entry.page] = rows[entry.page].max(top + 2 * entry.pixel_size[1] as u32);
        }

        self.hd_pages.resize_with(rows.len(), || None);
        for (page, needed) in rows.into_iter().enumerate() {
            let [w, h] = resident.page_slots[page].size;
            if 2 * w <= self.max_texture_dim && 2 * h <= self.max_texture_dim {
                grow_hd_page(
                    device,
                    queue,
                    batch,
                    &mut self.pages[page],
                    &mut self.hd_pages[page],
                    needed,
                    true,
                );
            }
        }

        for index in resident.hd_uploads.drain(..) {
            let picture = &mut resident.pictures[index];
            let entry = &picture.entry;
            let Some(pixels) = picture.pending_hd.take() else {
                continue;
            };
            if let Some(view) = &self.hd_pages[entry.page] {
                atlas_growth::write_texels(
                    queue,
                    view.texture(),
                    hd_origin(entry, resident.page_slots[entry.page].size),
                    entry.pixel_size.map(|v| 2 * v as u32),
                    1,
                    &pixels,
                );
            }
        }
    }
}
