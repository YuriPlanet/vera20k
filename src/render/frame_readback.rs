//! Lossless readback of an already-composed GPU texture: a BGRA8 frame or a
//! rectangle of the tactical light and fog texture.
//!
//! This module never renders a replacement. The app gives it the actual
//! texture after the production draws have been encoded, and it adds one copy
//! into a CPU-mappable buffer. Readback is synchronous by design and is used
//! only by explicit captures, diagnostics and tests.

use thiserror::Error;

const BGRA8_BYTES_PER_PIXEL: u32 = 4;

#[derive(Debug, Error)]
pub enum FrameReadbackError {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    #[error("synchronous GPU capture is unavailable in the browser")]
    BrowserCaptureUnsupported,
    #[error("frame readback requires non-zero dimensions, got {width}x{height}")]
    EmptyExtent { width: u32, height: u32 },
    #[error("frame readback does not support {0:?} here")]
    UnsupportedFormat(wgpu::TextureFormat),
    #[error("frame readback row-size arithmetic overflowed for width {0}")]
    RowSizeOverflow(u32),
    #[error("frame readback buffer-size arithmetic overflowed for {width}x{height}")]
    BufferSizeOverflow { width: u32, height: u32 },
    #[error("frame readback submission did not reach the GPU")]
    SubmissionFailed,
    #[error("frame readback map callback was dropped: {0}")]
    MapCallbackDropped(#[from] std::sync::mpsc::RecvError),
    #[error("frame readback map callback was lost before it reported")]
    MapCallbackLost,
    #[error("frame readback mapped range failed: {0}")]
    MapRange(#[from] wgpu::MapRangeError),
    #[error("frame readback map failed: {0}")]
    MapFailed(#[from] wgpu::BufferAsyncError),
    #[error("frame readback device poll failed: {0}")]
    PollFailed(#[from] wgpu::PollError),
    #[error("mapped frame length {actual} is smaller than required padded length {required}")]
    ShortMappedBuffer { actual: usize, required: usize },
}

/// One encoded texture-to-buffer copy awaiting queue submission and mapping.
pub struct PendingTextureReadback {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    tight_bytes_per_row: u32,
    padded_bytes_per_row: u32,
    /// The texture was RGBA, whose bytes are swapped to the BGRA the callers
    /// read (Android's surface is RGBA, the desktop's BGRA).
    swizzle_rgba: bool,
}

impl PendingTextureReadback {
    /// Encode a copy from the final production BGRA8 texture into a mappable
    /// buffer.
    ///
    /// The caller must submit `encoder` before calling [`Self::finish`].
    pub fn encode(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Result<Self, FrameReadbackError> {
        let swizzle_rgba = match format {
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => false,
            // Android configures the surface as RGBA; its red and blue bytes
            // are swapped below so every caller keeps reading BGRA.
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => true,
            other => return Err(FrameReadbackError::UnsupportedFormat(other)),
        };
        Self::encode_rect(
            device,
            encoder,
            texture,
            [0, 0],
            [width, height],
            BGRA8_BYTES_PER_PIXEL,
            swizzle_rgba,
        )
    }

    /// Encode a copy of one rectangle of a one-byte-per-texel texture, such
    /// as the tactical A plane. The same submission rule applies.
    pub fn encode_r8(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        origin: [u32; 2],
        size: [u32; 2],
    ) -> Result<Self, FrameReadbackError> {
        if texture.format().block_copy_size(None) != Some(1) {
            return Err(FrameReadbackError::UnsupportedFormat(texture.format()));
        }
        Self::encode_rect(device, encoder, texture, origin, size, 1, false)
    }

    /// Read both bytes of each light and mist texel.
    pub(super) fn encode_rg8(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        origin: [u32; 2],
        size: [u32; 2],
    ) -> Result<Self, FrameReadbackError> {
        if texture.format() != wgpu::TextureFormat::Rg8Unorm {
            return Err(FrameReadbackError::UnsupportedFormat(texture.format()));
        }
        Self::encode_rect(device, encoder, texture, origin, size, 2, false)
    }

    fn encode_rect(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        origin: [u32; 2],
        [width, height]: [u32; 2],
        bytes_per_texel: u32,
        swizzle_rgba: bool,
    ) -> Result<Self, FrameReadbackError> {
        if width == 0 || height == 0 {
            return Err(FrameReadbackError::EmptyExtent { width, height });
        }
        let tight_bytes_per_row = width
            .checked_mul(bytes_per_texel)
            .ok_or(FrameReadbackError::RowSizeOverflow(width))?;
        let padded_bytes_per_row =
            align_up(tight_bytes_per_row, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
                .ok_or(FrameReadbackError::RowSizeOverflow(width))?;
        let buffer_size = u64::from(padded_bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or(FrameReadbackError::BufferSizeOverflow { width, height })?;

        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Texture Readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: origin[0],
                    y: origin[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        Ok(Self {
            buffer,
            width,
            height,
            tight_bytes_per_row,
            padded_bytes_per_row,
            swizzle_rgba,
        })
    }

    /// Wait for the submitted copy, remove GPU row padding, and return tight
    /// top-left texels.
    pub fn finish(
        self,
        device: &wgpu::Device,
        submission_index: Option<wgpu::SubmissionIndex>,
        timeout: std::time::Duration,
    ) -> Result<Vec<u8>, FrameReadbackError> {
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            let _ = (device, submission_index, timeout);
            Err(FrameReadbackError::BrowserCaptureUnsupported)
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            let submission_index = submission_index.ok_or(FrameReadbackError::SubmissionFailed)?;
            let slice = self.buffer.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
            device.poll(wgpu::PollType::Wait {
                submission_index: Some(submission_index),
                timeout: Some(timeout),
            })?;
            rx.recv()??;

            let mapped = slice.get_mapped_range()?;
            let mut tight = strip_row_padding(
                &mapped,
                self.width,
                self.height,
                self.tight_bytes_per_row,
                self.padded_bytes_per_row,
            )?;
            drop(mapped);
            self.buffer.unmap();
            if self.swizzle_rgba {
                for texel in tight.chunks_exact_mut(4) {
                    texel.swap(0, 2);
                }
            }
            Ok(tight)
        }
    }

    /// Start the map without waiting for the GPU. **Call only after the encoder
    /// carrying this copy has been submitted**: wgpu rejects a submit whose
    /// command buffer targets an already-mapped buffer. The live whole-map
    /// stream uses this so a readback never stalls the presentation thread;
    /// the frame loop pumps the device and polls
    /// [`AsyncTextureReadback::try_finish`].
    pub fn begin(self) -> AsyncTextureReadback {
        let (sender, result) = std::sync::mpsc::channel();
        let slice = self.buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |outcome| {
            let _ = sender.send(outcome);
        });
        AsyncTextureReadback {
            buffer: Some(self.buffer),
            width: self.width,
            height: self.height,
            tight_bytes_per_row: self.tight_bytes_per_row,
            padded_bytes_per_row: self.padded_bytes_per_row,
            result,
            done: false,
        }
    }
}

/// A mapped readback whose completion can be polled from the frame loop.
pub struct AsyncTextureReadback {
    buffer: Option<wgpu::Buffer>,
    width: u32,
    height: u32,
    tight_bytes_per_row: u32,
    padded_bytes_per_row: u32,
    result: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    done: bool,
}

impl AsyncTextureReadback {
    /// `None` while the GPU copy is still in flight, then exactly one result.
    pub fn try_finish(&mut self) -> Option<Result<Vec<u8>, FrameReadbackError>> {
        if self.done {
            return None;
        }
        let outcome = match self.result.try_recv() {
            Ok(outcome) => outcome,
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.done = true;
                return Some(Err(FrameReadbackError::MapCallbackLost));
            }
        };
        self.done = true;
        if let Err(error) = outcome {
            return Some(Err(FrameReadbackError::MapFailed(error)));
        }
        let Some(buffer) = self.buffer.take() else {
            return Some(Err(FrameReadbackError::MapCallbackLost));
        };
        // Always unmap, including on a short or failed range: a buffer left
        // mapped makes a later queue submit fail validation.
        let outcome = (|| {
            let slice = buffer.slice(..);
            let mapped = slice.get_mapped_range()?;
            let tight = strip_row_padding(
                &mapped,
                self.width,
                self.height,
                self.tight_bytes_per_row,
                self.padded_bytes_per_row,
            )?;
            drop(mapped);
            Ok::<Vec<u8>, FrameReadbackError>(tight)
        })();
        buffer.unmap();
        Some(outcome)
    }
}

fn align_up(value: u32, alignment: u32) -> Option<u32> {
    debug_assert!(alignment.is_power_of_two());
    value
        .checked_add(alignment - 1)
        .map(|sum| sum & !(alignment - 1))
}

fn strip_row_padding(
    mapped: &[u8],
    width: u32,
    height: u32,
    tight_bytes_per_row: u32,
    padded_bytes_per_row: u32,
) -> Result<Vec<u8>, FrameReadbackError> {
    let required = usize::try_from(
        u64::from(padded_bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or(FrameReadbackError::BufferSizeOverflow { width, height })?,
    )
    .map_err(|_| FrameReadbackError::BufferSizeOverflow { width, height })?;
    if mapped.len() < required {
        return Err(FrameReadbackError::ShortMappedBuffer {
            actual: mapped.len(),
            required,
        });
    }

    let tight_len = usize::try_from(
        u64::from(tight_bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or(FrameReadbackError::BufferSizeOverflow { width, height })?,
    )
    .map_err(|_| FrameReadbackError::BufferSizeOverflow { width, height })?;
    let tight_row = tight_bytes_per_row as usize;
    let padded_row = padded_bytes_per_row as usize;
    let mut out = Vec::with_capacity(tight_len);
    for row in 0..height as usize {
        let start = row * padded_row;
        out.extend_from_slice(&mapped[start..start + tight_row]);
    }
    Ok(out)
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn rejected_submission_fails_without_mapping_the_buffer() {
        use crate::render::gpu::block_on;

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = block_on(instance.request_adapter(&Default::default()))
            .expect("the regression requires a GPU adapter");
        let (device, _) = block_on(adapter.request_device(&Default::default()))
            .expect("request the regression device");
        let readback = PendingTextureReadback {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rejected submission readback"),
                size: 256,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            width: 1,
            height: 1,
            tight_bytes_per_row: 4,
            padded_bytes_per_row: 256,
            swizzle_rgba: false,
        };
        assert!(matches!(
            readback.finish(&device, None, std::time::Duration::ZERO),
            Err(FrameReadbackError::SubmissionFailed)
        ));
    }

    #[test]
    fn padding_between_rows_is_discarded() {
        let mut mapped = vec![0xEE; 16];
        mapped[0..4].copy_from_slice(&[1, 2, 3, 4]);
        mapped[8..12].copy_from_slice(&[5, 6, 7, 8]);
        let tight = strip_row_padding(&mapped, 1, 2, 4, 8).expect("tight rows");
        assert_eq!(tight, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn short_mapping_fails_closed() {
        let err = strip_row_padding(&[0; 7], 1, 2, 4, 4).expect_err("must reject");
        assert!(matches!(
            err,
            FrameReadbackError::ShortMappedBuffer {
                actual: 7,
                required: 8
            }
        ));
    }
}
