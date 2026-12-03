//! Bounded base-resolution picture decoding for browser sprite atlases.
//! Queued batches own references to the compressed MIX entries only.

use super::*;
use crate::assets::{asset_manager::AssetManager, picture_file::PictureHeader};
use std::collections::{BTreeMap, VecDeque};

struct FileWork {
    source: PictureSource,
    file: String,
    bytes: PictureBytes,
    frames: Vec<PictureFrameId>,
}

pub(crate) struct PictureBatch(Vec<FileWork>);

pub(crate) const BROWSER_PAGE_SIDE: u32 = 2048;

/// Big source canvases can crop to a handful of texels. Keep their small
/// frames together until there is roughly a page to upload, so the number
/// of decode batches does not consume the atlas's page IDs.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
#[derive(Default)]
pub(crate) struct BufferedPictureFrames {
    frames: Vec<(PictureFrameId, PictureFrame)>,
    texels: u64,
}

/// The browser build's buffer: [`BrowserPictureFrames`].
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(crate) type BufferedPictureFrames = BrowserPictureFrames;

/// The browser build's [`BufferedPictureFrames`]: it holds no frame back.
/// Its frames go onto the picture budget's pages one at a time
/// (`sprite_atlas_budget.rs`), so no batch waits for a page's worth of
/// texels; each frame's house layer is dropped when it holds no house
/// colour (`drop_empty_house_layer`), so it goes on a page without one.
#[cfg(any(
    all(test, tests_render_a_r),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[derive(Default)]
pub(crate) struct BrowserPictureFrames;

#[cfg(any(
    all(test, tests_render_a_r),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
impl BrowserPictureFrames {
    pub(crate) fn coalesce(&mut self, drawn: &mut PreparedPictures, _last: bool) {
        for (_, frame) in &mut drawn.frames {
            drop_empty_house_layer(&mut frame.sprite);
        }
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
impl BufferedPictureFrames {
    pub(crate) fn coalesce(&mut self, drawn: &mut PreparedPictures, last: bool) {
        for (_, frame) in &drawn.frames {
            // Base atlas frames have one texel per game pixel.
            let [w, h] = frame
                .sprite
                .size
                .map(|side| u64::from(side) + u64::from(2 * PAGE_GAP));
            self.texels = self.texels.saturating_add(w * h);
        }
        self.frames.append(&mut drawn.frames);
        if last || self.texels >= u64::from(BROWSER_PAGE_SIDE).pow(2) {
            std::mem::swap(&mut self.frames, &mut drawn.frames);
            self.texels = 0;
        }
    }
}

impl PictureBatch {
    /// Target working set for decoded frames and their compositing canvases.
    /// A single larger animation runs alone.
    pub(crate) const DECODE_BUDGET: u64 = 48 << 20;

    pub(crate) fn plan(
        frames: Vec<(PictureFrameId, &PictureSource)>,
        assets: &AssetManager,
        budget: u64,
    ) -> VecDeque<Self> {
        let mut files = BTreeMap::new();
        for (id, source) in frames {
            let (_, frames) = files
                .entry((id.file.clone(), id.size))
                .or_insert_with(|| (source, Vec::new()));
            frames.push(id);
        }
        let mut batches = VecDeque::new();
        let mut group = Vec::new();
        let mut total = 0u64;
        for ((file, size), (source, frames)) in files {
            // The file was resolved against this same asset manager while
            // gathering the frame IDs.
            let Some(bytes) = assets.get_shared(&file) else {
                continue;
            };
            let estimate = PictureHeader::read(&bytes).map_or(budget, |header| {
                let [w, h] = size
                    .map(|s| s.map(i32::unsigned_abs))
                    .unwrap_or([header.width, header.height]);
                // Account for full-resolution RGBA compositing too, for the
                // image and its mask. Only this group can decode concurrently.
                let canvases =
                    (u64::from(header.width) * u64::from(header.height)).saturating_mul(16);
                u64::from(w)
                    .saturating_mul(u64::from(h))
                    .saturating_mul(u64::from(header.frames))
                    .saturating_mul(5)
                    .saturating_add(canvases)
            });
            if !group.is_empty() && total.saturating_add(estimate) > budget {
                batches.push_back(Self(std::mem::take(&mut group)));
                total = 0;
            }
            total = total.saturating_add(estimate);
            group.push(FileWork {
                bytes: picture_bytes(&file, bytes, assets),
                source: source.clone(),
                file,
                frames,
            });
        }
        if !group.is_empty() {
            batches.push_back(Self(group));
        }
        batches
    }

    pub(crate) fn draw(self) -> PreparedPictures {
        let decoded = crate::sim::parallel::map(&self.0, |file| {
            let canvas = file.source.decl.size.map(|s| s.map(i32::unsigned_abs));
            GamePictureFrames::stream(file.bytes.clone(), canvas)
                .map(std::sync::Arc::new)
                .map_err(std::sync::Arc::new)
        });
        let mut result = PreparedPictures::default();
        for (file, decoded) in self.0.into_iter().zip(decoded) {
            let size = file.source.decl.size;
            let Some(decoded) = report_decoded(&file.source, &file.file, &decoded) else {
                result.empty.extend(file.frames);
                continue;
            };
            // The browser build draws a frame again from its file once the
            // picture budget emptied its page (`sprite_atlas_budget.rs`), and
            // streams none at its own resolution.
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            result.redraw.push((
                (file.file, size),
                file.bytes,
                file.source.decl.size.map(|s| s.map(i32::unsigned_abs)),
            ));
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            if let Some(hd) = decoded.hd_source() {
                result.hd_sources.push(((file.file, size), hd));
            }
            for id in file.frames {
                let house = if id.deferred {
                    HouseColor::Deferred
                } else {
                    HouseColor::Own
                };
                if let Some(sprite) = decoded.page_sprite(id.frame, house) {
                    result.frames.push((
                        id,
                        PictureFrame {
                            canvas: decoded.canvas,
                            sprite,
                        },
                    ));
                } else {
                    result.empty.push(id);
                }
            }
        }
        result
    }
}
