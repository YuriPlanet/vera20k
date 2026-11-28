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
