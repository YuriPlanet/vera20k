//! State and background encoder for the dashboard whole-map picture stream.
//!
//! `MapViewSession` owns the saved camera snapshot, readback queue, rate cap,
//! crop rectangle and encoder worker thread; `app::telemetry_map_view` drives
//! transitions against the live match and renderer.

use std::collections::VecDeque;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::{Duration, Instant};

use crate::app::telemetry_server::{PictureSink, TelemetryServer};
use crate::render::frame_readback::{AsyncTextureReadback, PendingTextureReadback};

/// "VMAP" + full size + tile rectangle, all little-endian u32, then RGBA.
/// A whole-map frame is simply the tile rectangle covering the entire picture.
const MAGIC: &[u8; 4] = b"VMAP";
const HEADER_BYTES: usize = 28;
/// Fixed 1080p output canvas. The whole map is fitted into it without
/// distorting the isometric projection; any leftover band is centred and shows
/// the empty world beyond the map edge.
pub(crate) const OUTPUT_WIDTH: u32 = 1920;
pub(crate) const OUTPUT_HEIGHT: u32 = 1080;
/// Must match `telemetry_server::MAX_SCREEN_FRAME`. 1920x1080 RGBA plus the
/// header is 8,294,428 bytes, just inside this 8 MiB ceiling.
const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
/// Submitted copies whose buffers are being mapped, oldest first. Two is
/// enough for a picture per frame and bounds staging memory (~17 MiB); a third
/// measured no faster (the loop, not the readback, is the limit).
const MAX_IN_FLIGHT: usize = 2;
/// Ceiling on the picture stream, in whole pictures per rolling second.
const CAPTURE_WINDOW: Duration = Duration::from_secs(1);
const DEFAULT_CAPTURES_PER_WINDOW: u32 = 90;
/// Two queued pictures absorb a scheduling hiccup without letting a stalled
/// worker retain more than ~17 MB of stale frames.
const WORKER_QUEUE_DEPTH: usize = 2;

fn capture_limit() -> u32 {
    use std::sync::OnceLock;
    static LIMIT: OnceLock<u32> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        std::env::var("VERA_SPECTATOR_FPS")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .map(|value| value.clamp(1, 240))
            .unwrap_or(DEFAULT_CAPTURES_PER_WINDOW)
    })
}

/// The map's visible area in one rendered frame, in picture pixels.
#[derive(Clone, Copy)]
pub(crate) struct Crop {
    pub(crate) left: u32,
    pub(crate) top: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Crop {
    pub(crate) fn whole(width: u32, height: u32) -> Self {
        Self {
            left: 0,
            top: 0,
            width,
            height,
        }
    }
}

/// Player camera/visibility state saved when spectator mode starts.
#[derive(Clone, Copy)]
pub(crate) struct SavedView {
    pub(crate) camera_x: f32,
    pub(crate) camera_y: f32,
    pub(crate) zoom_level: f32,
    pub(crate) zoom_target: f32,
    pub(crate) full_visibility: bool,
}

/// Fitted whole-map view geometry.
#[derive(Clone, Copy)]
pub(crate) struct MapViewFraming {
    pub(crate) size: (u32, u32),
    pub(crate) camera: (f32, f32),
    pub(crate) zoom: f32,
    pub(crate) crop: Crop,
}

#[derive(Default)]
pub(crate) struct MapViewSession {
    active: bool,
    saved: Option<SavedView>,
    camera: (f32, f32),
    zoom: f32,
    staged: Option<PendingTextureReadback>,
    mapping: VecDeque<AsyncTextureReadback>,
    capture_window: Option<(Instant, u32)>,
    crop: Option<Crop>,
    worker: Option<PictureWorker>,
}

impl MapViewSession {
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    pub(crate) fn camera_and_zoom(&self) -> ((f32, f32), f32) {
        (self.camera, self.zoom)
    }

    pub(crate) fn start(
        &mut self,
        saved: SavedView,
        framing: Option<MapViewFraming>,
        sink: Option<PictureSink>,
    ) {
        self.saved = Some(saved);
        self.active = true;
        if let Some(view) = framing {
            self.camera = view.camera;
            self.zoom = view.zoom;
            self.crop = Some(view.crop);
        } else {
            self.crop = None;
        }
        self.staged = None;
        self.mapping.clear();
        self.capture_window = None;
        self.worker = sink.map(PictureWorker::spawn);
    }

    pub(crate) fn stop(&mut self) -> Option<SavedView> {
        let saved = self.saved.take();
        self.active = false;
        self.staged = None;
        self.mapping.clear();
        self.capture_window = None;
        self.crop = None;
        self.worker = None;
        saved
    }

    pub(crate) fn capture_from_texture(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        texture: &wgpu::Texture,
        size: Option<(u32, u32)>,
        encoder: &mut wgpu::CommandEncoder,
    ) -> anyhow::Result<bool> {
        let Some((width, height)) = size else {
            return Ok(self.active);
        };
        if !self.active {
            return Ok(false);
        }
        let now = Instant::now();
        let (window_start, captures) = match self.capture_window {
            Some((start, count)) if now.duration_since(start) < CAPTURE_WINDOW => (start, count),
            _ => (now, 0),
        };
        if captures >= capture_limit()
            || self.staged.is_some()
            || self.mapping.len() >= MAX_IN_FLIGHT
        {
            self.capture_window = Some((window_start, captures));
            return Ok(true);
        }
        let (copy_w, copy_h) = (width.min(texture.width()), height.min(texture.height()));
        if copy_w != width || copy_h != height {
            return Ok(true);
        }
        let readback =
            match PendingTextureReadback::encode(device, encoder, texture, format, copy_w, copy_h)
            {
                Ok(readback) => readback,
                Err(error) => {
                    log::warn!("Whole-map stream readback unavailable: {error}");
                    return Ok(true);
                }
            };
        self.staged = Some(readback);
        self.capture_window = Some((window_start, captures + 1));
        Ok(true)
    }

    pub(crate) fn poll_and_publish(
        &mut self,
        device: &wgpu::Device,
        spectator_view_size: Option<(u32, u32)>,
        server: Option<&TelemetryServer>,
    ) {
        if let Some(readback) = self.staged.take() {
            self.mapping.push_back(readback.begin());
        }
        let _ = device.poll(wgpu::PollType::Poll);
        let mut finished = Vec::new();
        {
            let queue = &mut self.mapping;
            let mut remaining = VecDeque::with_capacity(queue.len());
            while let Some(mut mapping) = queue.pop_front() {
                match mapping.try_finish() {
                    Some(result) => finished.push(result),
                    None => remaining.push_back(mapping),
                }
            }
            *queue = remaining;
        }
        let Some((width, height)) = spectator_view_size else {
            return;
        };
        let crop = self.crop.unwrap_or_else(|| Crop::whole(width, height));
        for result in finished {
            let bgra = match result {
                Ok(pixels) => pixels,
                Err(error) => {
                    log::warn!("Whole-map stream picture dropped: {error}");
                    continue;
                }
            };
            if let Some(worker) = self.worker.as_ref() {
                worker.submit(crop, width, bgra);
                continue;
            }
            let Some(server) = server else {
                continue;
            };
            let frame = encode_frame(width, crop, &bgra);
            if frame.len() > MAX_FRAME_BYTES {
                continue;
            }
            server.publish_binary(&frame);
        }
    }
}

/// Encodes and publishes finished readbacks on its own thread.
struct PictureWorker {
    sender: Option<SyncSender<(Crop, u32, Vec<u8>)>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl PictureWorker {
    fn spawn(sink: PictureSink) -> Self {
        let (sender, receiver) =
            std::sync::mpsc::sync_channel::<(Crop, u32, Vec<u8>)>(WORKER_QUEUE_DEPTH);
        let handle = std::thread::Builder::new()
            .name("vera-map-picture".to_owned())
            .spawn(move || {
                while let Ok((crop, source_width, bgra)) = receiver.recv() {
                    let frame = encode_frame(source_width, crop, &bgra);
                    if frame.len() <= MAX_FRAME_BYTES {
                        sink.publish_binary(&frame);
                    }
                }
            })
            .ok();
        Self {
            sender: Some(sender),
            handle,
        }
    }

    fn submit(&self, crop: Crop, source_width: u32, bgra: Vec<u8>) {
        let Some(sender) = self.sender.as_ref() else {
            return;
        };
        match sender.try_send((crop, source_width, bgra)) {
            Ok(()) | Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {}
        }
    }
}

impl Drop for PictureWorker {
    fn drop(&mut self) {
        self.sender = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Convert the map part of the tight BGRA readback into one RGBA VMAP frame
/// whose tile rectangle is the entire picture.
fn encode_frame(source_width: u32, crop: Crop, bgra: &[u8]) -> Vec<u8> {
    let pixels = crop.width as usize * crop.height as usize;
    let row_bytes = crop.width as usize * 4;
    let mut frame = vec![0_u8; HEADER_BYTES + pixels * 4];
    frame[..4].copy_from_slice(MAGIC);
    frame[4..8].copy_from_slice(&crop.width.to_le_bytes());
    frame[8..12].copy_from_slice(&crop.height.to_le_bytes());
    frame[12..16].copy_from_slice(&0_u32.to_le_bytes());
    frame[16..20].copy_from_slice(&0_u32.to_le_bytes());
    frame[20..24].copy_from_slice(&crop.width.to_le_bytes());
    frame[24..28].copy_from_slice(&crop.height.to_le_bytes());
    let out = &mut frame[HEADER_BYTES..];
    for row in 0..crop.height as usize {
        let from = ((crop.top as usize + row) * source_width as usize + crop.left as usize) * 4;
        let Some(source) = bgra.get(from..from + row_bytes) else {
            break;
        };
        let to = row * row_bytes;
        for (pixel, target) in source
            .chunks_exact(4)
            .zip(out[to..to + row_bytes].chunks_exact_mut(4))
        {
            target[0] = pixel[2];
            target[1] = pixel[1];
            target[2] = pixel[0];
            target[3] = 255;
        }
    }
    frame
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn whole_picture_frame_header_covers_the_entire_canvas() {
        let bgra = [0, 0, 255, 255, 255, 0, 0, 255, 0, 0, 0, 255, 0, 255, 0, 255];
        let frame = encode_frame(2, Crop::whole(2, 2), &bgra);
        assert_eq!(&frame[..4], MAGIC);
        assert_eq!(&frame[4..8], &2_u32.to_le_bytes());
        assert_eq!(&frame[8..12], &2_u32.to_le_bytes());
        assert_eq!(&frame[12..16], &0_u32.to_le_bytes());
        assert_eq!(&frame[16..20], &0_u32.to_le_bytes());
        assert_eq!(&frame[20..24], &2_u32.to_le_bytes());
        assert_eq!(&frame[24..28], &2_u32.to_le_bytes());
        assert_eq!(frame.len(), HEADER_BYTES + 2 * 2 * 4);
        assert_eq!(&frame[HEADER_BYTES..HEADER_BYTES + 4], &[255, 0, 0, 255]);
        assert_eq!(
            &frame[HEADER_BYTES + 4..HEADER_BYTES + 8],
            &[0, 0, 255, 255]
        );
        assert_eq!(
            &frame[HEADER_BYTES + 12..HEADER_BYTES + 16],
            &[0, 255, 0, 255]
        );
    }

    #[test]
    fn frame_carries_only_the_visible_area_of_a_bigger_render() {
        let mut bgra = Vec::new();
        for y in 0..3_u32 {
            for x in 0..3_u32 {
                let value = (y * 3 + x) as u8 + 1;
                bgra.extend_from_slice(&[value, value, value, 255]);
            }
        }
        let crop = Crop {
            left: 1,
            top: 0,
            width: 2,
            height: 2,
        };
        let frame = encode_frame(3, crop, &bgra);
        assert_eq!(&frame[4..8], &2_u32.to_le_bytes());
        assert_eq!(&frame[8..12], &2_u32.to_le_bytes());
        assert_eq!(frame.len(), HEADER_BYTES + 2 * 2 * 4);
        let reds: Vec<u8> = frame[HEADER_BYTES..]
            .chunks_exact(4)
            .map(|p| p[0])
            .collect();
        assert_eq!(reds, vec![2, 3, 5, 6]);
    }
}
