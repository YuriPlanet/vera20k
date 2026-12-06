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
    /// A map-load build drawn on a worker thread, one chunk at a time.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    chunks: Option<ChunkedUpload>,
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
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            start_loading_planned(device, queue, batch, work, completion)
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            start_loading_chunks(device, queue, batch, work, completion)
        }
    }
}

/// Frames drawn per chunk by a map-load build. A chunk's RGBA is a few tens of
/// megabytes, so the build's peak stops scaling with the total frame count:
/// the eight thousand or twenty thousand frames a world can draw no longer all
/// exist at once, which is what "Not enough space" on a full console measured.
const LOAD_CHUNK_KEYS: usize = 1200;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
enum ChunkMessage {
    Chunk(DrawnShpSprites),
    Done,
    Failed(String),
}

/// A map-load build flowing chunk by chunk: a worker draws the next chunk while
/// this thread packs and uploads the one before it.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
struct ChunkedUpload {
    messages: mpsc::Receiver<ChunkMessage>,
    /// One token per chunk: the worker draws the next one only after this
    /// thread released the last, so at most two chunks' pixels are alive.
    go: mpsc::SyncSender<()>,
    atlas: Option<SpriteAtlas>,
    completion: Option<ShpAtlasUpload>,
    added: usize,
    unrenderable: Vec<ShpSpriteKey>,
    texture_limit: u32,
    started: Instant,
}

/// Queue the sprite build and draw it on a worker thread.
///
/// The GPU half stays here: pages are created, texels written and the palette
/// row texture grown on this thread, one chunk at a time. A thread that cannot
/// be created (a console already at its memory ceiling) falls back to drawing
/// the chunks inline, which costs the loading screen its progress but keeps the
/// memory bound and the atlas.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn start_loading_chunks(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    work: ShpRasterWork,
    completion: ShpAtlasUpload,
) -> anyhow::Result<SpriteAtlasLoadingJob> {
    let texture_limit = device.limits().max_texture_dimension_2d;
    let frames = work.pending();
    log::info!(
        "Sprite atlas: drawing {frames} frame(s) {LOAD_CHUNK_KEYS} at a time",
    );
    let (send, messages) = mpsc::sync_channel::<ChunkMessage>(1);
    let (go, go_wait) = mpsc::sync_channel::<()>(1);
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(work)));
    let worker_slot = std::sync::Arc::clone(&slot);
    let spawned = std::thread::Builder::new()
        .name("shp-loading-chunks".into())
        .spawn(move || {
            let Some(mut work) = worker_slot.lock().expect("raster slot").take() else {
                return;
            };
            loop {
                if go_wait.recv().is_err() {
                    return;
                }
                match work.draw_next(LOAD_CHUNK_KEYS) {
                    Ok(Some(drawn)) => {
                        if send.send(ChunkMessage::Chunk(drawn)).is_err() {
                            return;
                        }
                    }
                    Ok(None) => {
                        let _ = send.send(ChunkMessage::Done);
                        return;
                    }
                    Err(failure) => {
                        let _ = send.send(ChunkMessage::Failed(failure));
                        return;
                    }
                }
            }
        })
        .is_ok();
    if spawned {
        // The worker waits for this before its first chunk.
        let _ = go.send(());
        return Ok(SpriteAtlasLoadingJob {
            ready: None,
            upload: None,
            chunks: Some(ChunkedUpload {
                messages,
                go,
                atlas: None,
                completion: Some(completion),
                added: 0,
                unrenderable: Vec::new(),
                texture_limit,
                started: Instant::now(),
            }),
        });
    }
    log::warn!("No thread for the sprite atlas chunks; drawing them here");
    drop(go);
    drop(messages);
    let Some(mut work) = slot.lock().expect("raster slot").take() else {
        anyhow::bail!("sprite atlas chunk slot was lost");
    };
    draw_chunks_inline(device, queue, batch, &mut work, completion)
}

/// The inline fallback: the same chunks, packed and uploaded as they are drawn.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn draw_chunks_inline(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    work: &mut ShpRasterWork,
    completion: ShpAtlasUpload,
) -> anyhow::Result<SpriteAtlasLoadingJob> {
    let mut completion = completion;
    let pictures = completion.take_pictures();
    let mut atlas: Option<SpriteAtlas> = None;
    let mut added = pictures.keys.len();
    let mut unrenderable = Vec::new();
    while let Some((rendered, unresolved, palettes)) = work
        .draw_next(LOAD_CHUNK_KEYS)
        .map_err(sprite_atlas_load_error)?
    {
        added += rendered.len();
        unrenderable.extend(unresolved);
        atlas = Some(pack_into_atlas(device, queue, batch, atlas, rendered, palettes));
    }
    let Some(mut atlas) = atlas else {
        log::warn!("No SHP sprites rendered");
        return Ok(SpriteAtlasLoadingJob::ready(None));
    };
    atlas.append_pictures(device, queue, batch, pictures);
    completion.publish(&mut atlas, added, unrenderable);
    Ok(SpriteAtlasLoadingJob::ready(Some(atlas)))
}

/// The first chunk packs an atlas; every later one appends to it, which keeps
/// the frames already resident.
fn pack_into_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    atlas: Option<SpriteAtlas>,
    rendered: Vec<RenderedShpSprite>,
    palettes: ShpPalettes,
) -> SpriteAtlas {
    match atlas {
        None => pack_sprites(device, queue, batch, rendered, palettes),
        Some(mut atlas) => {
            atlas.append_sprites(device, queue, batch, rendered, palettes);
            atlas
        }
    }
}

/// The whole build in one pass: the wasm path, which has no threads to overlap.
fn start_loading_planned(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    work: ShpRasterWork,
    completion: ShpAtlasUpload,
) -> anyhow::Result<SpriteAtlasLoadingJob> {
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
    atlas.append_pictures(device, queue, batch, pictures);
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
                    .map(move |(origin, size, bytes)| RasterMessage::Band {
                        page,
                        origin,
                        size,
                        bytes,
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
            // The wasm build uploads its picture batches on the browser's own
            // path (`BrowserPictureUpload`); a native build has already
            // appended them to the atlas above and keeps none.
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            pictures: {
                let _ = pictures;
                Some(BrowserPictureUpload {
                    batches: std::mem::take(&mut completion.picture_batches),
                    buffered: BufferedPictureFrames::default(),
                    keys: completion.take_pictures(),
                    worker: None,
                    submitted: None,
                })
            },
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            pictures: None,
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            messages,
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            retired,
            in_flight: None,
            texture_limit,
        }),
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        chunks: None,
    })
}

impl SpriteAtlasLoadingJob {
    fn ready(atlas: Option<SpriteAtlas>) -> Self {
        Self {
            ready: Some(atlas),
            upload: None,
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            chunks: None,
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
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if self.chunks.is_some() {
            return self.poll_chunks(device, queue, batch);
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

    /// One chunk per pass: pack what the worker drew, then let it draw the next.
    ///
    /// The upload stays on this thread, so the device keeps one owner, and the
    /// token releases the worker only after the previous chunk's pixels are
    /// gone. Two chunks' pixels at most are alive whatever the map needs.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn poll_chunks(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
    ) -> anyhow::Result<Poll<Option<SpriteAtlas>>> {
        let Some(mut chunks) = self.chunks.take() else {
            anyhow::bail!("SHP loading job has no chunk owner");
        };
        device.poll(wgpu::PollType::Poll)?;
        match chunks.messages.try_recv() {
            Ok(ChunkMessage::Chunk((rendered, unresolved, palettes))) => {
                chunks.added += rendered.len();
                chunks.unrenderable.extend(unresolved);
                let atlas = chunks.atlas.take();
                chunks.atlas = Some(pack_into_atlas(device, queue, batch, atlas, rendered, palettes));
                let _ = chunks.go.send(());
                self.chunks = Some(chunks);
                Ok(Poll::Pending)
            }
            Ok(ChunkMessage::Done) => {
                let elapsed = chunks.started.elapsed().as_secs_f64();
                let mut atlas = chunks
                    .atlas
                    .ok_or_else(|| anyhow::anyhow!("SHP sprite atlas drew no frames"))?;
                let mut completion = chunks
                    .completion
                    .take()
                    .expect("one completion owner");
                let pictures = completion.take_pictures();
                let added = chunks.added + pictures.keys.len();
                if atlas.page_count() == 0 && added == 0 {
                    log::warn!("No SHP sprites rendered");
                    return Ok(Poll::Ready(None));
                }
                atlas.append_pictures(device, queue, batch, pictures);
                log_shp_atlas_pack(&atlas, chunks.texture_limit);
                completion.publish(&mut atlas, added, chunks.unrenderable);
                log::info!(
                    "Sprite atlas: {added} frame(s) on {} page(s) in {elapsed:.1} s",
                    atlas.page_count(),
                );
                Ok(Poll::Ready(Some(atlas)))
            }
            Ok(ChunkMessage::Failed(failure)) => anyhow::bail!("{failure}"),
            Err(mpsc::TryRecvError::Empty) => {
                self.chunks = Some(chunks);
                Ok(Poll::Pending)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                anyhow::bail!("SHP loading worker disconnected")
            }
        }
    }
}
