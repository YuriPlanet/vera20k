//! Loading-only band decoding and nonblocking GPU retirement. Live growth
//! appends through [`ShpAtlasUpload::finish`]; both consume the parent atlas
//! owners.

use super::*;
use crate::render::picture_atlas::PreparedPictures;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::Poll;

enum RasterMessage {
    Band {
        page: usize,
        origin: [u32; 2],
        size: [u32; 2],
        bytes: Vec<u8>,
    },
    Finished,
}

struct InFlightBand {
    started: Instant,
    complete: Arc<AtomicBool>,
}

/// Private candidate: it is never visible to a scene until every band retires.
struct LoadingUpload {
    completion: Option<ShpAtlasUpload>,
    unrenderable: Vec<ShpSpriteKey>,
    atlas: Option<SpriteAtlas>,
    indices: Vec<wgpu::Texture>,
    pictures: Option<BrowserPictureUpload>,
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    messages: mpsc::Receiver<RasterMessage>,
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    retired: mpsc::Sender<()>,
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    messages: Box<dyn Iterator<Item = RasterMessage>>,
    in_flight: Option<InFlightBand>,
    texture_limit: u32,
}

// One group in flight at a time, including its GPU staging copies. The keys
// are installed after all their frames have placements.
struct BrowserPictureUpload {
    batches: VecDeque<PictureBatch>,
    buffered: BufferedPictureFrames,
    keys: PreparedPictures,
    worker: Option<(mpsc::Receiver<PreparedPictures>, Instant)>,
    submitted: Option<InFlightBand>,
}

impl BrowserPictureUpload {
    fn poll(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        atlas: &mut SpriteAtlas,
    ) -> anyhow::Result<bool> {
        if let Some(submitted) = &self.submitted {
            if !submitted.complete.load(Ordering::Acquire) {
                anyhow::ensure!(
                    submitted.started.elapsed() < PACK_BAND_TIMEOUT,
                    "picture upload timed out"
                );
                return Ok(false);
            }
            self.submitted = None;
        }
        let mut drawn = if let Some((worker, started)) = &self.worker {
            match worker.try_recv() {
                Ok(result) => {
                    self.worker = None;
                    result
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    anyhow::bail!("picture decoder disconnected")
                }
                Err(mpsc::TryRecvError::Empty) => {
                    #[cfg(all(
                        feature = "wasm-threads",
                        target_arch = "wasm32",
                        target_os = "unknown"
                    ))]
                    if let Some(error) = crate::web::sim_worker::worker_panic() {
                        anyhow::bail!("picture decoder failed: {error}");
                    }
                    // A wasm trap can terminate a worker without dropping its sender.
                    anyhow::ensure!(
                        started.elapsed() < std::time::Duration::from_secs(120),
                        "picture decoder timed out"
                    );
                    return Ok(false);
                }
            }
        } else if let Some(group) = self.batches.pop_front() {
            #[cfg(all(
                feature = "wasm-threads",
                target_arch = "wasm32",
                target_os = "unknown"
            ))]
            if crate::web::sim_worker::pool_started() {
                let (send, receive) = mpsc::channel();
                rayon::spawn(move || {
                    let _ = send.send(group.draw());
                });
                self.worker = Some((receive, Instant::now()));
                return Ok(false);
            }
            group.draw()
        } else {
            atlas.append_pictures(device, queue, batch, std::mem::take(&mut self.keys));
            return Ok(true);
        };
        self.buffered.coalesce(&mut drawn, self.batches.is_empty());
        let submits_textures = !drawn.frames.is_empty();
        atlas.append_pictures(device, queue, batch, drawn);
        if !submits_textures {
            return Ok(false);
        }
        let _ = queue.submit(std::iter::empty());
        let complete = Arc::new(AtomicBool::new(false));
        let callback = complete.clone();
        queue.on_submitted_work_done(move || callback.store(true, Ordering::Release));
        self.submitted = Some(InFlightBand {
            complete,
            started: Instant::now(),
        });
        Ok(false)
    }
}

pub(crate) struct SpriteAtlasLoadingJob {
    ready: Option<Option<SpriteAtlas>>,
    upload: Option<LoadingUpload>,
}

impl PreparedSpriteAtlas {
    pub(crate) fn start_loading(
        self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
    ) -> anyhow::Result<SpriteAtlasLoadingJob> {
        let (work, completion) = match self {
            Self::Unchanged => return Ok(SpriteAtlasLoadingJob::ready(None)),
            Self::Abandoned(failure) => return Err(sprite_atlas_load_error(failure)),
            Self::Raster(work, upload) => (work, upload),
        };
        anyhow::ensure!(completion.initial, "loading must not replace a live atlas");
        let mut completion = completion;
        let pictures = completion.take_pictures();
        // A map-load build that cannot draw a required frame fails here.
        let (rendered, unrenderable, palettes) = completion
            .drawn(work.render())
            .map_err(sprite_atlas_load_error)?;
        // A world whose every SHP is drawn from pictures (an art pack that
        // replaces them all) still makes the atlas, of picture pages only.
        if rendered.is_empty() && pictures.keys.is_empty() {
            log::warn!("No SHP sprites rendered");
            return Ok(SpriteAtlasLoadingJob::ready(None));
        }
        let texture_limit = device.limits().max_texture_dimension_2d;
        let mut plan = plan_shp_pages(rendered, texture_limit);
        let (mut atlas, indices) =
            create_packed_shp_atlas(device, queue, batch, &mut plan, palettes);
        let pictures = if completion.picture_batches.is_empty() {
            atlas.append_pictures(device, queue, batch, pictures);
            None
        } else {
            Some(BrowserPictureUpload {
                batches: std::mem::take(&mut completion.picture_batches),
                buffered: BufferedPictureFrames::default(),
                keys: pictures,
                worker: None,
                submitted: None,
            })
        };
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let (send, messages) = mpsc::sync_channel(1);
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let (retired, wait_retired) = mpsc::channel();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        std::thread::Builder::new()
            .name("shp-loading-bands".into())
            .spawn(move || {
                for (page, placement) in plan.pages.into_iter().enumerate() {
                    let bands = ShpUploadBands::new(
                        plan.sprites.clone(),
                        placement.placed,
                        placement.size[0],
                        PACK_BAND_BYTES,
                    );
                    for (origin, size, bytes) in bands {
                        if send
                            .send(RasterMessage::Band {
                                page,
                                origin,
                                size,
                                bytes,
                            })
                            .is_err()
                        {
                            return;
                        }
                        // Keep the existing one-band memory bound. The next
                        // band is decoded only after this staging copy retires.
                        // Dropping a cancelled job closes both channels; it
                        // never joins a worker or lends it process/GPU owners.
                        if wait_retired.recv().is_err() {
                            return;
                        }
                    }
                }
                let _ = send.send(RasterMessage::Finished);
            })?;
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let messages: Box<dyn Iterator<Item = RasterMessage>> = {
            let sprites = plan.sprites;
            Box::new(
                plan.pages
                    .into_iter()
                    .enumerate()
                    .flat_map(move |(page, placement)| {
                        ShpUploadBands::new(
                            sprites.clone(),
                            placement.placed,
                            placement.size[0],
                            PACK_BAND_BYTES,
                        )
                        .map(move |(origin, size, bytes)| {
                            RasterMessage::Band {
                                page,
                                origin,
                                size,
                                bytes,
                            }
                        })
                    })
                    .chain(std::iter::once(RasterMessage::Finished)),
            )
        };
        Ok(SpriteAtlasLoadingJob {
            ready: None,
            upload: Some(LoadingUpload {
                completion: Some(completion),
                unrenderable,
                atlas: Some(atlas),
                indices,
                pictures,
                messages,
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                retired,
                in_flight: None,
                texture_limit,
            }),
        })
    }
}

impl SpriteAtlasLoadingJob {
    fn ready(atlas: Option<SpriteAtlas>) -> Self {
        Self {
            ready: Some(atlas),
            upload: None,
        }
    }

    /// At most one small queue write per event-loop pass, with no GPU wait.
    /// wgpu's completion callback is dispatched by Device::poll(Poll);
    /// unlike PollType::Wait this returns control to the window immediately.
    pub(crate) fn poll(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
    ) -> anyhow::Result<Poll<Option<SpriteAtlas>>> {
        if let Some(atlas) = self.ready.take() {
            return Ok(Poll::Ready(atlas));
        }
        let upload = self
            .upload
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("SHP loading job already consumed"))?;
        device.poll(wgpu::PollType::Poll)?;
        if let Some(pictures) = &mut upload.pictures {
            if !pictures.poll(
                device,
                queue,
                batch,
                upload
                    .atlas
                    .as_mut()
                    .expect("unpublished loading candidate"),
            )? {
                return Ok(Poll::Pending);
            }
            upload.pictures = None;
        }
        if let Some(band) = &upload.in_flight {
            if !band.complete.load(Ordering::Acquire) {
                anyhow::ensure!(
                    band.started.elapsed() < PACK_BAND_TIMEOUT,
                    "SHP loading upload timed out"
                );
                return Ok(Poll::Pending);
            }
            upload.in_flight = None;
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            upload.retired.send(())?;
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let message = upload.messages.try_recv();
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let message = upload
            .messages
            .next()
            .ok_or(mpsc::TryRecvError::Disconnected);
        match message {
            Ok(RasterMessage::Band {
                page,
                origin,
                size,
                bytes,
            }) => {
                atlas_growth::write_texels(queue, &upload.indices[page], origin, size, 1, &bytes);
                let _ = queue.submit(std::iter::empty());
                let complete = Arc::new(AtomicBool::new(false));
                let callback = complete.clone();
                queue.on_submitted_work_done(move || callback.store(true, Ordering::Release));
                upload.in_flight = Some(InFlightBand {
                    started: Instant::now(),
                    complete,
                });
                Ok(Poll::Pending)
            }
            Ok(RasterMessage::Finished) => {
                let mut atlas = upload.atlas.take().expect("unpublished loading candidate");
                log_shp_atlas_pack(&atlas, upload.texture_limit);
                upload
                    .completion
                    .take()
                    .expect("one completion owner")
                    .publish(&mut atlas, 0, std::mem::take(&mut upload.unrenderable));
                self.upload = None;
                Ok(Poll::Ready(Some(atlas)))
            }
            Err(mpsc::TryRecvError::Empty) => Ok(Poll::Pending),
            Err(mpsc::TryRecvError::Disconnected) => {
                anyhow::bail!("SHP loading worker disconnected")
            }
        }
    }
}
