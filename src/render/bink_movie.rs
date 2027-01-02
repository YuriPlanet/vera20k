//! Movie surface for shell playback: Bink, AV1/WebM and H.264/MP4
//! (docs/en/webm-movies.md) share one clock and texture.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use crate::assets::av1_decode::Av1Decoder;
use crate::assets::bink_decode::{BinkDecoder, BinkFrame, ColorRange};
use crate::assets::bink_file::BinkFile;
use crate::assets::error::AssetError;
use crate::assets::movie_media::MovieMedia;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
use crate::assets::movie_media::h264::H264Decoder;
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::gpu::GpuContext;
use crate::render::movie_backdrop::MovieBackdrop;

pub enum BinkMovieStep {
    Unchanged,
    FrameUploaded,
    Ended,
}

/// The video decoder for the surface's media.
enum VideoDecoder {
    Bink(BinkDecoder),
    Av1(Av1Decoder),
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    H264(H264Decoder),
}

impl VideoDecoder {
    fn new(media: &MovieMedia) -> Result<Self, AssetError> {
        Ok(match media {
            MovieMedia::Bink(file) => Self::Bink(BinkDecoder::new(&file.header)?),
            MovieMedia::Webm(movie) => Self::Av1(Av1Decoder::new(movie.width, movie.height)?),
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            MovieMedia::Mp4(movie) => Self::H264(H264Decoder::new(movie)?),
        })
    }

    /// Decode the next picture in display order. False keeps the previous
    /// picture in this slot when a single packet was rejected.
    fn decode(&mut self, media: &MovieMedia, index: usize) -> Result<bool, AssetError> {
        let decoded = match (self, media) {
            (Self::Bink(decoder), MovieMedia::Bink(file)) => {
                decoder.decode_frame(file.video_packet(index)?)
            }
            (Self::Av1(decoder), MovieMedia::Webm(movie)) => {
                decoder.decode_frame(movie.video_packet(index)?)
            }
            // FFmpeg reorders B-frames. A broken stream has no next packet
            // we can independently resume at.
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            (Self::H264(decoder), MovieMedia::Mp4(_)) => return decoder.next_frame().map(|_| true),
            _ => {
                return Err(AssetError::ParseError {
                    format: "movie".to_owned(),
                    detail: "video decoder does not match the movie".to_owned(),
                });
            }
        };
        match decoded {
            Ok(_) => Ok(true),
            Err(err) if index == 0 => Err(err),
            // Two retail clips contain a single rejected picture. Keep
            // their last good reference and advance audio and subtitles.
            Err(err) => {
                log::warn!("Skipping movie video frame {index}: {err}");
                Ok(false)
            }
        }
    }

    /// The last decoded picture.
    fn current(&self) -> &BinkFrame {
        match self {
            Self::Bink(decoder) => &decoder.cur,
            Self::Av1(decoder) => &decoder.cur,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::H264(decoder) => &decoder.cur,
        }
    }

    fn flush(&mut self, _media: &MovieMedia) -> Result<(), AssetError> {
        match self {
            Self::Bink(decoder) => decoder.flush(),
            Self::Av1(decoder) => decoder.flush(),
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::H264(_) => *self = Self::new(_media)?,
        }
        Ok(())
    }
}

/// A picture [`PicturesAhead`] decoded, and how many pictures of the movie are
/// decoded with it.
struct Picture {
    decoded: usize,
    rgba: Vec<u8>,
}

/// The pictures of a looping movie from its second on, decoded on a thread of
/// their own: VERA's HD menu movie takes longer to decode than the menu has
/// for a frame. Dropping it ends the thread.
struct PicturesAhead {
    ready: Receiver<Picture>,
    /// Shown pictures' pixels, for the thread to write the next ones to.
    spent: Sender<Vec<u8>>,
}

/// Pictures decoded and waiting, at most.
const PICTURES_AHEAD: usize = 3;

impl PicturesAhead {
    fn start(media: Arc<MovieMedia>, mut decoder: VideoDecoder) -> std::io::Result<Self> {
        let (send, ready) = std::sync::mpsc::sync_channel(PICTURES_AHEAD);
        let (spent, pixels) = std::sync::mpsc::channel::<Vec<u8>>();
        let run = move || {
            let mut next = 1;
            loop {
                if next >= media.frame_count() {
                    if let Err(err) = decoder.flush(&media) {
                        log::warn!("Cannot restart menu movie: {err}");
                        return;
                    }
                    next = 0;
                }
                if let Err(err) = decoder.decode(&media, next) {
                    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                    if matches!(decoder, VideoDecoder::H264(_)) {
                        log::warn!("Stopping menu movie at frame {next}: {err}");
                        return;
                    }
                    log::warn!("Skipping movie video frame {next}: {err}");
                }
                next += 1;
                let mut rgba = pixels.try_recv().unwrap_or_else(|_| {
                    vec![0; media.width() as usize * media.height() as usize * 4]
                });
                write_frame_rgba(decoder.current(), &mut rgba);
                let picture = Picture {
                    decoded: next,
                    rgba,
                };
                if send.send(picture).is_err() {
                    return;
                }
            }
        };
        std::thread::Builder::new()
            .name("Movie decoder".to_owned())
            .spawn(run)?;
        Ok(Self { ready, spent })
    }

    /// The last of the next `due` pictures that are ready.
    fn take(&self, due: usize) -> Option<Picture> {
        let mut last: Option<Picture> = None;
        for picture in self.ready.try_iter().take(due) {
            if let Some(skipped) = last.replace(picture) {
                let _ = self.spent.send(skipped.rgba);
            }
        }
        last
    }
}

/// Where a surface's pictures come from.
enum Pictures {
    Here(VideoDecoder),
    Ahead(PicturesAhead),
}

pub struct BinkMovieSurface {
    media: Arc<MovieMedia>,
    pictures: Pictures,
    current_frame: usize,
    clock: BinkFrameClock,
    texture: wgpu::Texture,
    batch_texture: BatchTexture,
    rgba: Vec<u8>,
    /// VERA's blurred copy of the frame, while a page shows it.
    backdrop: Option<MovieBackdrop>,
    looping: bool,
    source_archive: String,
}

impl BinkMovieSurface {
    /// `filter` samples the frame texture when a draw scales it.
    pub fn from_bytes(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        bytes: Arc<[u8]>,
        source_archive: String,
        looping: bool,
        filter: wgpu::FilterMode,
    ) -> Result<Self, AssetError> {
        let media = MovieMedia::Bink(BinkFile::parse(bytes)?);
        Self::from_media(gpu, batch, media, source_archive, looping, filter)
    }

    /// Play already parsed media (`assets::movie_media::open_movie`).
    pub fn from_media(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        media: MovieMedia,
        source_archive: String,
        looping: bool,
        filter: wgpu::FilterMode,
    ) -> Result<Self, AssetError> {
        if !crate::render::gpu::texture_fits(gpu.device(), [media.width(), media.height()]) {
            return Err(AssetError::ParseError {
                format: "movie".to_owned(),
                detail: format!(
                    "movie {}x{} exceeds GPU texture limit",
                    media.width(),
                    media.height()
                ),
            });
        }
        let mut decoder = VideoDecoder::new(&media)?;
        decoder.decode(&media, 0)?;
        let rgba = frame_to_rgba(decoder.current());
        let (texture, batch_texture) = batch.create_updatable_texture(
            gpu.device(),
            gpu.queue(),
            &rgba,
            media.width(),
            media.height(),
            filter,
        );
        Ok(Self {
            media: Arc::new(media),
            pictures: Pictures::Here(decoder),
            current_frame: 1,
            clock: BinkFrameClock::default(),
            texture,
            batch_texture,
            rgba,
            backdrop: None,
            looping,
            source_archive,
        })
    }

    /// Decode this looping, silent movie ahead on a thread of its own from
    /// now on ([`PicturesAhead`]). A build without threads keeps decoding here.
    pub fn decode_ahead(mut self) -> std::io::Result<Self> {
        if cfg!(target_arch = "wasm32") {
            return Ok(self);
        }
        if let Pictures::Here(decoder) = self.pictures {
            let ahead = PicturesAhead::start(self.media.clone(), decoder)?;
            self.pictures = Pictures::Ahead(ahead);
        }
        Ok(self)
    }

    pub fn batch_texture(&self) -> &BatchTexture {
        &self.batch_texture
    }

    /// Keep a blurred copy of each frame from now on, or drop it.
    pub fn show_backdrop(&mut self, gpu: &GpuContext, batch: &BatchRenderer, shown: bool) {
        if !shown {
            self.backdrop = None;
        } else if self.backdrop.is_none() {
            let size = (self.width(), self.height());
            self.backdrop = Some(MovieBackdrop::movie(gpu, batch, &self.rgba, size));
        }
    }

    pub fn backdrop(&self) -> Option<&MovieBackdrop> {
        self.backdrop.as_ref()
    }

    pub fn width(&self) -> u32 {
        self.media.width()
    }

    pub fn height(&self) -> u32 {
        self.media.height()
    }

    pub fn fps(&self) -> f64 {
        f64::from(self.media.fps_num()) / f64::from(self.media.fps_den().max(1))
    }

    pub fn fps_num(&self) -> u32 {
        self.media.fps_num()
    }

    pub fn fps_den(&self) -> u32 {
        self.media.fps_den()
    }

    pub fn frame_count(&self) -> usize {
        self.media.frame_count()
    }

    pub fn source_archive(&self) -> &str {
        &self.source_archive
    }

    /// Index of the next frame `step` will decode (frame 0 is decoded on
    /// construction).
    pub fn next_frame(&self) -> usize {
        self.current_frame
    }

    pub fn media(&self) -> &MovieMedia {
        &self.media
    }

    /// BinkPause(0) at 0x1000A5C5 invalidates the clock; the next BinkWait
    /// starts timing from the frame already on screen.
    pub fn resume_clock(&mut self) {
        self.clock.reanchor(self.current_frame);
    }

    pub fn step(
        &mut self,
        gpu: &GpuContext,
        elapsed_secs: f64,
    ) -> Result<BinkMovieStep, AssetError> {
        self.step_with_sound(gpu, elapsed_secs, MovieSoundTiming::Silent)
    }

    pub fn step_with_sound(
        &mut self,
        gpu: &GpuContext,
        elapsed_secs: f64,
        sound: MovieSoundTiming,
    ) -> Result<BinkMovieStep, AssetError> {
        let elapsed = Duration::try_from_secs_f64(elapsed_secs).unwrap_or_default();
        let due = self.clock.frames_due(
            elapsed,
            self.current_frame,
            self.media.fps_num(),
            self.media.fps_den(),
            sound,
        );
        self.advance_frames(gpu, due)
    }

    /// Decode in order and upload the last of the requested frames.
    pub fn advance_frames(
        &mut self,
        gpu: &GpuContext,
        due: usize,
    ) -> Result<BinkMovieStep, AssetError> {
        let decoder = match &mut self.pictures {
            Pictures::Here(decoder) => decoder,
            Pictures::Ahead(ahead) => {
                let Some(picture) = ahead.take(due) else {
                    return Ok(BinkMovieStep::Unchanged);
                };
                if picture.decoded <= self.current_frame {
                    // The movie began again, and its clock with it.
                    self.clock = BinkFrameClock::default();
                }
                self.current_frame = picture.decoded;
                let shown = std::mem::replace(&mut self.rgba, picture.rgba);
                let _ = ahead.spent.send(shown);
                self.upload_picture(gpu);
                return Ok(BinkMovieStep::FrameUploaded);
            }
        };
        let mut changed = false;
        for i in 0..due {
            if self.current_frame >= self.media.frame_count() {
                if self.looping {
                    decoder.flush(&self.media)?;
                    decoder.decode(&self.media, 0)?;
                    self.current_frame = 1;
                    self.clock = BinkFrameClock::default();
                    changed = true;
                    break;
                }
                // Upload the final decoded frame before reporting completion
                // on a later step. Catch-up must not discard its last store.
                if i == 0 {
                    return Ok(BinkMovieStep::Ended);
                }
                break;
            }
            changed |= decoder.decode(&self.media, self.current_frame)?;
            self.current_frame += 1;
        }
        if changed {
            // Intervening frames supply prediction data. Only the displayed frame
            // needs RGB pixels, even when several frames were due on this redraw.
            write_frame_rgba(decoder.current(), &mut self.rgba);
            self.upload_picture(gpu);
            Ok(BinkMovieStep::FrameUploaded)
        } else {
            Ok(BinkMovieStep::Unchanged)
        }
    }

    fn upload_picture(&self, gpu: &GpuContext) {
        gpu.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &self.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.width() * 4),
                rows_per_image: Some(self.height()),
            },
            wgpu::Extent3d {
                width: self.width(),
                height: self.height(),
                depth_or_array_layers: 1,
            },
        );
        if let Some(backdrop) = &self.backdrop {
            backdrop.update(gpu, &self.rgba);
        }
    }
}

pub fn frame_to_rgba(frame: &BinkFrame) -> Vec<u8> {
    let mut out = vec![0u8; frame.width as usize * frame.height as usize * 4];
    write_frame_rgba(frame, &mut out);
    out
}

fn write_frame_rgba(frame: &BinkFrame, out: &mut [u8]) {
    let w = frame.width as usize;
    let h = frame.height as usize;

    for y in 0..h {
        for x in 0..w {
            let yv = frame.y[y * frame.stride_y + x] as i32;
            let uv_off = (y / 2) * frame.stride_uv + (x / 2);
            let u = frame.u[uv_off] as i32;
            let v = frame.v[uv_off] as i32;
            let (r, g, b) = match frame.color_range {
                ColorRange::Mpeg => yuv_to_rgb_mpeg(yv, u, v),
                ColorRange::Jpeg => yuv_to_rgb_jpeg(yv, u, v),
            };
            let base = (y * w + x) * 4;
            out[base] = r;
            out[base + 1] = g;
            out[base + 2] = b;
            out[base + 3] = 255;
        }
    }
}

pub enum MovieSoundTiming {
    Silent,
    Playing,
    /// Real PCM delivered before the mixer started inserting silence.
    Underrun(Duration),
}

/// BINKW32 BinkWait (0x1000A3C0) compares integer millisecond deadlines
/// measured from one clock origin. Frame zero was decoded when the movie opened.
#[derive(Default)]
pub struct BinkFrameClock {
    elapsed: Duration,
    baseline_frame: usize,
}

impl BinkFrameClock {
    fn reanchor(&mut self, decoded_frames: usize) {
        self.elapsed = Duration::ZERO;
        self.baseline_frame = decoded_frames - 1;
    }

    pub fn frames_due(
        &mut self,
        elapsed: Duration,
        decoded_frames: usize,
        fps_num: u32,
        fps_den: u32,
        sound: MovieSoundTiming,
    ) -> usize {
        if let MovieSoundTiming::Underrun(position) = sound {
            self.elapsed = position;
            self.baseline_frame = 0;
            return self.ready_frames(decoded_frames, fps_num, fps_den);
        }
        self.elapsed = self.elapsed.saturating_add(elapsed);
        let frame = decoded_frames - self.baseline_frame;
        let period_numerator = 1000 * u128::from(fps_den);
        let deadline = |n: usize| n as u128 * period_numerator / u128::from(fps_num);
        if matches!(sound, MovieSoundTiming::Silent)
            && self.elapsed.as_millis().saturating_sub(deadline(frame)) > deadline(2)
        {
            // BinkWait 0x1000A4B5..0x1000A4DD: if a silent movie is over two
            // frames late, show the next frame and reanchor at decoded_count - 1.
            self.reanchor(decoded_frames);
            return 1;
        }
        self.ready_frames(decoded_frames, fps_num, fps_den).min(4)
    }

    fn ready_frames(&self, decoded_frames: usize, fps_num: u32, fps_den: u32) -> usize {
        // BinkWait rounds each deadline down to whole milliseconds. The first
        // frame with a deadline after now is ceil((now_ms + 1) * fps / 1000).
        let next = ((self.elapsed.as_millis() + 1) * u128::from(fps_num))
            .div_ceil(1000 * u128::from(fps_den));
        let ready = next.saturating_sub((decoded_frames - self.baseline_frame) as u128);
        usize::try_from(ready).unwrap_or(usize::MAX)
    }
}

#[inline]
fn clip(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

#[inline]
fn yuv_to_rgb_mpeg(y: i32, u: i32, v: i32) -> (u8, u8, u8) {
    let c = (y - 16) * 298;
    let d = u - 128;
    let e = v - 128;
    (
        clip((c + 409 * e + 128) >> 8),
        clip((c - 100 * d - 208 * e + 128) >> 8),
        clip((c + 516 * d + 128) >> 8),
    )
}

#[inline]
fn yuv_to_rgb_jpeg(y: i32, u: i32, v: i32) -> (u8, u8, u8) {
    let d = u - 128;
    let e = v - 128;
    (
        clip(y + ((359 * e + 128) >> 8)),
        clip(y + ((-88 * d - 183 * e + 128) >> 8)),
        clip(y + ((454 * d + 128) >> 8)),
    )
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn a_decoder_can_move_to_the_menu_thread_and_share_its_media() {
        fn send<T: Send>() {}
        fn shared<T: Send + Sync>() {}
        send::<VideoDecoder>();
        shared::<MovieMedia>();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn check_menu_loop(media: MovieMedia) {
        let mut decoder = VideoDecoder::new(&media).unwrap();
        assert!(decoder.decode(&media, 0).unwrap());
        let first = frame_to_rgba(decoder.current());
        let count = media.frame_count();
        let ahead = PicturesAhead::start(Arc::new(media), decoder).unwrap();
        let picture = || ahead.ready.recv_timeout(Duration::from_secs(10)).unwrap();
        for decoded in 2..=count {
            assert_eq!(picture().decoded, decoded);
        }
        let restart = picture();
        assert_eq!(restart.decoded, 1);
        assert_eq!(restart.rgba, first);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn webm_menu_loop_restarts_after_the_last_picture() {
        let bytes = crate::test_fixture::bytes("tests/fixtures/webm/solid_sine.webm");
        let movie = crate::assets::webm_file::WebmMovie::parse(Arc::from(bytes)).unwrap();
        check_menu_loop(MovieMedia::Webm(movie));
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    #[ignore = "requires ffmpeg and ffprobe with the fd protocol"]
    fn mp4_menu_loop_restarts_after_the_last_picture() {
        let bytes = crate::test_fixture::bytes("tests/fixtures/h264/solid_sine.mp4");
        check_menu_loop(MovieMedia::Mp4(
            crate::assets::movie_media::h264::Mp4Movie::open(bytes).unwrap(),
        ));
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    #[ignore = "requires ffmpeg and ffprobe with the fd protocol"]
    fn a_short_mp4_stops_the_background_decoder() {
        let bytes = crate::test_fixture::bytes("tests/fixtures/h264/solid_sine.mp4");
        let mut movie = crate::assets::movie_media::h264::Mp4Movie::open(bytes).unwrap();
        let count = movie.frame_count;
        // The stream ends one picture earlier than the container claims.
        movie.frame_count += 1;
        let media = MovieMedia::Mp4(movie);
        let mut decoder = VideoDecoder::new(&media).unwrap();
        assert!(decoder.decode(&media, 0).unwrap());
        let ahead = PicturesAhead::start(Arc::new(media), decoder).unwrap();
        let picture = || ahead.ready.recv_timeout(Duration::from_secs(10));
        for decoded in 2..=count {
            assert_eq!(picture().unwrap().decoded, decoded);
        }
        assert!(matches!(
            picture(),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn mpeg_black_and_white() {
        assert_eq!(yuv_to_rgb_mpeg(16, 128, 128), (0, 0, 0));
        assert_eq!(yuv_to_rgb_mpeg(235, 128, 128), (255, 255, 255));
    }

    #[test]
    fn jpeg_black_and_white() {
        assert_eq!(yuv_to_rgb_jpeg(0, 128, 128), (0, 0, 0));
        assert_eq!(yuv_to_rgb_jpeg(255, 128, 128), (255, 255, 255));
    }

    #[test]
    fn frame_clock_uses_bink_wait_millisecond_deadlines() {
        let mut clock = BinkFrameClock::default();
        let ms = Duration::from_millis;
        assert_eq!(
            clock.frames_due(ms(65), 1, 15, 1, MovieSoundTiming::Silent),
            0
        );
        assert_eq!(
            clock.frames_due(ms(1), 1, 15, 1, MovieSoundTiming::Silent),
            1
        );
    }

    #[test]
    fn silent_movie_reanchors_only_beyond_bink_wait_lateness_allowance() {
        // BINKW32 BinkWait at 15 fps: the first deadline is 66 ms, and
        // 133 ms of lateness is still allowed. The next millisecond rebases.
        let ms = Duration::from_millis;
        let mut clock = BinkFrameClock::default();
        assert_eq!(
            clock.frames_due(ms(199), 1, 15, 1, MovieSoundTiming::Silent),
            2
        );
        let mut late = BinkFrameClock::default();
        assert_eq!(
            late.frames_due(ms(200), 1, 15, 1, MovieSoundTiming::Silent),
            1
        );
        assert_eq!(
            late.frames_due(ms(132), 2, 15, 1, MovieSoundTiming::Silent),
            0
        );
        assert_eq!(
            late.frames_due(ms(1), 2, 15, 1, MovieSoundTiming::Silent),
            1
        );
        let mut voiced = BinkFrameClock::default();
        assert_eq!(
            voiced.frames_due(ms(200), 1, 15, 1, MovieSoundTiming::Playing),
            3
        );
    }
}
