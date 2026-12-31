//! The shadow pass for walls, rubble and bridges only samples palette
//! indices. Keep these resident and defer the much larger bridge body colors
//! and filtered mip levels until a scenario needs them. Both bindings share
//! the original layout and index texture.

use super::{BatchRenderer, BatchTexture};

#[cfg(not(target_arch = "wasm32"))]
type Upload = std::sync::LazyLock<BatchTexture, Box<dyn FnOnce() -> BatchTexture + Send + Sync>>;

pub struct MapTexture(Storage);

enum Storage {
    Ready(BatchTexture),
    #[cfg(not(target_arch = "wasm32"))]
    Indexed {
        shadows: BatchTexture,
        colors: Upload,
    },
}

impl From<BatchTexture> for MapTexture {
    fn from(texture: BatchTexture) -> Self {
        Self(Storage::Ready(texture))
    }
}

impl MapTexture {
    #[allow(
        clippy::too_many_arguments,
        reason = "the existing sheet planes and their exact upload geometry"
    )]
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        rgba: &[u8],
        mips: &[u8],
        indices: &[u8],
        size: [u32; 2],
        levels: u32,
    ) -> Self {
        // HD twins can replace a binding before drawing. They and the
        // browser's separate packing path keep their eager upload.
        #[cfg(not(target_arch = "wasm32"))]
        if levels > 1 && !mips.is_empty() && !crate::render::hd_terrain::twin_available(device) {
            let index_view =
                super::source_index_texture_on_device(device, queue, indices, size[0], size[1]);
            // The shadow shader reads the dimensions and coverage from the
            // index plane. Supply the batch's existing neutral color view.
            let neutral = &batch.default_source_house;
            let shadows = BatchTexture {
                bind_group: batch.source_bind_group(device, neutral, &index_view),
                view: neutral.clone(),
                source_indices: index_view.clone(),
                width: size[0],
                height: size[1],
                own_cover: false,
                hd: None,
            };
            let rgba = Plane::pack(rgba);
            let mips = Plane::pack(mips);
            let layout = batch.texture_bind_group_layout.clone();
            let device = device.clone();
            let queue = queue.clone();
            let colors = Upload::new(Box::new(move || {
                BatchRenderer::upload_mip_texture(
                    &device,
                    &queue,
                    &layout,
                    &rgba.unpack(),
                    &mips.unpack(),
                    size,
                    levels,
                    &index_view,
                )
            }));
            return Self(Storage::Indexed { shadows, colors });
        }
        batch
            .create_mip_texture_on_device(device, queue, rgba, mips, size, levels, Some(indices))
            .into()
    }

    /// Overlay stencils never need a bridge body's colors. A separate HD
    /// pack can provide its own shadow coverage and keeps the full binding.
    pub fn for_shadow(&self) -> &BatchTexture {
        match &self.0 {
            Storage::Ready(texture) => texture,
            #[cfg(not(target_arch = "wasm32"))]
            Storage::Indexed { shadows, .. } => shadows,
        }
    }

    /// Resolve once, at the first draw that uses this sheet.
    pub fn for_draw(&self) -> &BatchTexture {
        match &self.0 {
            Storage::Ready(texture) => texture,
            #[cfg(not(target_arch = "wasm32"))]
            Storage::Indexed { colors, .. } => colors,
        }
    }

    pub(crate) fn for_twin(&mut self) -> &mut BatchTexture {
        match &mut self.0 {
            Storage::Ready(texture) => texture,
            #[cfg(not(target_arch = "wasm32"))]
            Storage::Indexed { colors, .. } => Upload::force_mut(colors),
        }
    }
}

/// Strip empty runs without moving a single texel. In particular, shadow
/// stencils can leave most of the filtered color plane empty.
#[cfg(not(target_arch = "wasm32"))]
struct Plane {
    len: usize,
    runs: Vec<std::ops::Range<usize>>,
    data: Vec<u8>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Plane {
    fn pack(bytes: &[u8]) -> Self {
        const BLOCK: usize = 256;
        let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
        let mut stored = 0;
        for (i, chunk) in bytes.chunks(BLOCK).enumerate() {
            if chunk == &[0; BLOCK][..chunk.len()] {
                continue;
            }
            let start = i * BLOCK;
            stored += chunk.len();
            match runs.last_mut() {
                Some(run) if run.end == start => run.end += chunk.len(),
                _ => runs.push(start..start + chunk.len()),
            }
        }
        let mut data = Vec::with_capacity(stored);
        for run in &runs {
            data.extend_from_slice(&bytes[run.clone()]);
        }
        Self {
            len: bytes.len(),
            runs,
            data,
        }
    }

    fn unpack(self) -> Vec<u8> {
        if self.data.len() == self.len {
            return self.data;
        }
        let mut bytes = vec![0; self.len];
        let mut src = self.data.as_slice();
        for run in self.runs {
            let (block, rest) = src.split_at(run.len());
            bytes[run].copy_from_slice(block);
            src = rest;
        }
        bytes
    }
}

#[cfg(all(test, tests_render_a_r, not(target_arch = "wasm32")))]
mod tests {
    use super::Plane;

    #[test]
    fn dormant_planes_preserve_padding_partial_rows_and_mip_tails() {
        for len in [0, 1, 255, 256, 257, 1025, 8651] {
            let mut bytes = vec![0u8; len];
            assert!(Plane::pack(&bytes).data.is_empty());
            assert_eq!(Plane::pack(&bytes).unpack(), bytes);
            for i in (0..len).step_by(863) {
                bytes[i] = (i % 254 + 1) as u8;
            }
            if let Some(last) = bytes.last_mut() {
                *last = 255;
            }
            assert_eq!(Plane::pack(&bytes).unpack(), bytes);
            bytes.fill(77);
            assert_eq!(Plane::pack(&bytes).unpack(), bytes);
        }
    }
}
