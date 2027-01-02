//! Desktop MP4 replacements. The system FFmpeg reads a private, seekable
//! copy of the compressed movie, even for an entry taken from a MIX. Video
//! and audio have separate cursors: the mixer runs ahead of the picture.

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

mod process;

use std::io::{Read, Write};
use std::sync::Mutex;

use crate::util::file_system::NamedTempFile;
use process::{Deadline, Reader, Stream, Tools};

use crate::assets::bink_decode::{BinkFrame, ColorRange};
use crate::assets::error::AssetError;

pub(crate) const MAX_MP4_BYTES: usize = 512 * 1024 * 1024;
pub const AAC_SAMPLE_RATE: u32 = 48_000;
pub const AAC_CHANNELS: u16 = 2;

fn invalid(reason: impl Into<String>) -> AssetError {
    AssetError::Mp4MovieError {
        reason: reason.into(),
    }
}

fn check_size(width: u64, height: u64) -> Result<(), AssetError> {
    if !(2..=4096).contains(&width)
        || !(2..=2160).contains(&height)
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
    {
        return Err(invalid(format!(
            "unsupported picture size {width}x{height}"
        )));
    }
    Ok(())
}

struct Metadata {
    width: u32,
    height: u32,
    fps_num: u32,
    fps_den: u32,
    frame_count: usize,
    has_audio: bool,
}

fn ratio(value: &serde_json::Value) -> Option<(u32, u32)> {
    let (n, d) = value.as_str()?.split_once('/')?;
    let (n, d) = (n.parse().ok()?, d.parse().ok()?);
    (n != 0 && d != 0).then_some((n, d))
}

// The movie clock advances one slot per displayed picture. Keep the exact
// rational rate and require a frame count from the MP4 sample table.
fn metadata(bytes: &[u8]) -> Result<Metadata, AssetError> {
    #[derive(serde::Deserialize)]
    struct Probe {
        streams: Vec<serde_json::Value>,
    }
    let probe: Probe = serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    let mut video = None;
    let mut has_audio = false;
    for stream in &probe.streams {
        if stream["codec_type"] == "video"
            && stream["codec_name"] == "h264"
            && matches!(stream["pix_fmt"].as_str(), Some("yuv420p" | "yuvj420p"))
            && video.is_none()
        {
            video = Some(stream);
        } else if stream["codec_type"] == "audio"
            && stream["codec_name"] == "aac"
            && matches!(stream["channels"].as_u64(), Some(1 | 2))
            && !has_audio
        {
            has_audio = true;
        } else {
            return Err(invalid(
                "expected one H.264 yuv420p track and optional mono or stereo AAC",
            ));
        }
    }
    let video = video.ok_or_else(|| invalid("missing video track"))?;
    let width = video["width"].as_u64().unwrap_or_default();
    let height = video["height"].as_u64().unwrap_or_default();
    check_size(width, height)?;
    let (fps_num, fps_den) =
        ratio(&video["avg_frame_rate"]).ok_or_else(|| invalid("missing frame rate"))?;
    if fps_num < fps_den
        || u64::from(fps_num) > 120 * u64::from(fps_den)
        || video["avg_frame_rate"] != video["r_frame_rate"]
    {
        return Err(invalid(
            "expected a constant frame rate between 1 and 120 fps",
        ));
    }
    let frame_count = video["nb_frames"]
        .as_str()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or_default();
    if frame_count == 0 || u64::from(frame_count) * u64::from(fps_den) > 3600 * u64::from(fps_num) {
        return Err(invalid("missing frame count or movie longer than one hour"));
    }
    // Raw pictures have no timestamps. An edit list can delay the first
    // picture relative to AAC or trim frames still counted by nb_frames.
    if has_audio && video["start_pts"].as_i64() != Some(0) {
        return Err(invalid("video must start at zero when paired with AAC"));
    }
    let (num, den) = ratio(&video["time_base"]).ok_or_else(|| invalid("missing time base"))?;
    let duration = video["duration_ts"]
        .as_u64()
        .ok_or_else(|| invalid("missing video duration"))?;
    // Compare in units of a frame, allowing container timescale rounding.
    let elapsed = u128::from(duration) * u128::from(num) * u128::from(fps_num);
    let period = u128::from(den) * u128::from(fps_den);
    if elapsed.abs_diff(u128::from(frame_count) * period) >= period.div_ceil(2) {
        return Err(invalid("video duration disagrees with its frame count"));
    }
    Ok(Metadata {
        width: width as u32,
        height: height as u32,
        fps_num,
        fps_den,
        frame_count: frame_count as usize,
        has_audio,
    })
}

/// A verified MP4 with the decoder that produced its first picture.
pub struct Mp4Movie {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub frame_count: usize,
    pub has_audio: bool,
    tools: Tools,
    source: NamedTempFile,
    acceleration: &'static str,
    // The menu shares its media across threads. Only the initial transfer
    // of the decoder needs a lock; subsequent frame reads are exclusive.
    prepared: Mutex<Option<Box<H264Decoder>>>,
}

impl Mp4Movie {
    pub fn available() -> bool {
        Tools::find().is_some()
    }

    pub fn open(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.is_empty() || bytes.len() > MAX_MP4_BYTES {
            return Err(invalid("empty MP4 or file larger than 512 MiB"));
        }
        let tools = Tools::find().ok_or_else(|| invalid("ffmpeg and ffprobe unavailable"))?;
        let mut source = NamedTempFile::new()?;
        source.write_all(bytes)?;
        // reopen gives each reader its own file position, also when moov
        // follows mdat and the demuxer needs to seek back to the first frame.
        // Probing, the first picture and any software retry share one wait.
        let deadline = Deadline::new();
        let info = metadata(&tools.probe(source.reopen()?, deadline)?)?;
        let mut movie = Self {
            width: info.width,
            height: info.height,
            fps_num: info.fps_num,
            fps_den: info.fps_den,
            frame_count: info.frame_count,
            has_audio: info.has_audio,
            tools,
            source,
            acceleration: "auto",
            prepared: Mutex::new(None),
        };
        let first = H264Decoder::start(&movie, deadline).or_else(|err| {
            deadline.remaining()?;
            log::debug!("Automatic H.264 decode failed ({err}), retrying in software");
            movie.acceleration = "none";
            H264Decoder::start(&movie, deadline)
        })?;
        movie.prepared = Mutex::new(Some(Box::new(first)));
        Ok(movie)
    }
}

fn frame(width: u32, height: u32) -> BinkFrame {
    let pixels = width as usize * height as usize;
    BinkFrame {
        width,
        height,
        color_range: ColorRange::Mpeg,
        stride_y: width as usize,
        stride_uv: width as usize / 2,
        y: vec![0; pixels].into_boxed_slice(),
        u: vec![0; pixels / 4].into_boxed_slice(),
        v: vec![0; pixels / 4].into_boxed_slice(),
    }
}

fn read_frame(mut output: Reader<'_>, frame: &mut BinkFrame) -> Result<(), AssetError> {
    output.read_exact(&mut frame.y)?;
    output.read_exact(&mut frame.u)?;
    output.read_exact(&mut frame.v)?;
    Ok(())
}

/// FFmpeg supplies complete pictures in display order, including delayed B-frames.
pub struct H264Decoder {
    pub cur: BinkFrame,
    output: Stream,
    next: BinkFrame,
    first: bool,
}

impl H264Decoder {
    pub fn new(movie: &Mp4Movie) -> Result<Self, AssetError> {
        let first = movie
            .prepared
            .lock()
            .map_err(|_| invalid("MP4 decoder unavailable"))?
            .take();
        match first {
            Some(prepared) => Ok(*prepared),
            None => Self::start(movie, Deadline::new()),
        }
    }

    fn start(movie: &Mp4Movie, deadline: Deadline) -> Result<Self, AssetError> {
        deadline.remaining()?;
        check_size(movie.width.into(), movie.height.into())?;
        // Normalize to the movie surface's BT.601 limited-range YUV and a
        // fixed frame size, even if the bitstream changes resolution.
        let scale = format!(
            "scale={}:{}:out_color_matrix=bt601:out_range=tv",
            movie.width, movie.height
        );
        let mut output = movie.tools.decode(
            movie.source.reopen()?,
            &["-xerror", "-hwaccel", movie.acceleration, "-noautorotate"],
            &[
                "-map",
                "0:v:0",
                "-an",
                "-sn",
                "-dn",
                "-fps_mode",
                "passthrough",
                "-vf",
                &scale,
                "-pix_fmt",
                "yuv420p",
                "-f",
                "rawvideo",
                "pipe:1",
            ],
        )?;
        let mut cur = frame(movie.width, movie.height);
        read_frame(output.reader(deadline), &mut cur)?;
        Ok(Self {
            cur,
            output,
            next: frame(movie.width, movie.height),
            first: true,
        })
    }

    /// The first call consumes the picture already checked at open. After
    /// that a short read must leave the last complete picture untouched.
    pub fn next_frame(&mut self) -> Result<&BinkFrame, AssetError> {
        if self.first {
            self.first = false;
        } else {
            read_frame(self.output.reader(Deadline::new()), &mut self.next)?;
            std::mem::swap(&mut self.next, &mut self.cur);
        }
        Ok(&self.cur)
    }
}

/// An optional AAC soundtrack converted to interleaved 48 kHz stereo PCM.
pub struct AacDecoder {
    output: Stream,
}

impl AacDecoder {
    pub fn new(movie: &Mp4Movie) -> Result<Self, AssetError> {
        if !movie.has_audio {
            return Err(invalid("missing AAC soundtrack"));
        }
        let output = movie.tools.decode(
            movie.source.reopen()?,
            &[],
            &[
                "-map",
                "0:a:0",
                "-vn",
                "-ac",
                &AAC_CHANNELS.to_string(),
                "-ar",
                &AAC_SAMPLE_RATE.to_string(),
                "-af",
                "aresample=async=1:first_pts=0",
                "-f",
                "f32le",
                "pipe:1",
            ],
        )?;
        Ok(Self { output })
    }

    /// Start one soundtrack refill. All its sample blocks share a deadline.
    pub fn begin_feed(&mut self) -> AacFeed<'_> {
        AacFeed {
            output: self.output.reader(Deadline::new()),
        }
    }
}

pub struct AacFeed<'a> {
    output: Reader<'a>,
}

impl AacFeed<'_> {
    /// Return the number of individual samples read, always whole stereo
    /// pairs. A short last block is followed by zero at end of stream.
    pub fn read_samples(&mut self, samples: &mut [f32]) -> Result<usize, AssetError> {
        if !samples.len().is_multiple_of(2) {
            return Err(invalid("expected a stereo sample buffer"));
        }
        let mut bytes = [0_u8; 8192];
        let limit = samples.len().min(bytes.len() / 4) * 4;
        let mut used = 0;
        while used < limit {
            let n = self.output.read(&mut bytes[used..limit])?;
            if n == 0 {
                break;
            }
            used += n;
        }
        if !used.is_multiple_of(8) {
            return Err(invalid("partial stereo sample"));
        }
        for (sample, value) in samples.iter_mut().zip(bytes[..used].as_chunks::<4>().0) {
            *sample = f32::from_le_bytes(*value);
        }
        Ok(used / 4)
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;
    use serde_json::json;

    fn video() -> serde_json::Value {
        json!({"codec_type":"video", "codec_name":"h264", "width":640, "height":480,
               "pix_fmt":"yuv420p", "avg_frame_rate":"30000/1001",
               "r_frame_rate":"30000/1001", "nb_frames":"300",
               "time_base":"1/30000", "duration_ts":300300, "start_pts":0})
    }

    fn result(streams: serde_json::Value) -> Result<Metadata, AssetError> {
        metadata(&serde_json::to_vec(&json!({"streams":streams})).unwrap())
    }

    #[test]
    fn fractional_frame_clock_and_optional_audio() {
        let info = result(json!([video()])).unwrap();
        assert_eq!((info.fps_num, info.fps_den), (30000, 1001));
        assert!(!info.has_audio);
        let audio = json!({"codec_type":"audio", "codec_name":"aac", "channels":1});
        assert!(result(json!([audio, video()])).unwrap().has_audio);
        assert!(result(json!([video(), audio, audio])).is_err());
        assert!(result(json!([audio])).is_err());
        assert!(result(json!([video(), video()])).is_err());
    }

    #[test]
    fn reject_edits_that_shift_video_or_trim_counted_frames() {
        let mut track = video();
        let audio = json!({"codec_type":"audio", "codec_name":"aac", "channels":2});
        track["start_pts"] = json!(15000);
        assert!(result(json!([track, audio])).is_err());
        track["start_pts"] = json!(0);
        track["duration_ts"] = json!(300299);
        assert!(result(json!([track, audio])).is_ok());
        track["duration_ts"] = json!(299299);
        assert!(result(json!([track])).is_err());
    }

    #[test]
    fn reject_unsupported_tracks_and_unbounded_metadata() {
        assert!(metadata(b"not JSON").is_err());
        for (field, value) in [
            ("codec_name", json!("hevc")),
            ("pix_fmt", json!("yuv420p10le")),
            ("width", json!(4098)),
            ("height", json!(417)),
            ("width", json!(u64::MAX)),
            ("nb_frames", json!("0")),
            ("nb_frames", json!("4294967295")),
            ("nb_frames", json!(null)),
            ("duration_ts", json!(null)),
            ("time_base", json!("1/0")),
            ("r_frame_rate", json!("25/1")),
        ] {
            let mut track = video();
            track[field] = value;
            assert!(result(json!([track])).is_err(), "{field}");
        }
        for rate in ["0/0", "25/0", "1/2", "121/1", "1/4294967295", "bad"] {
            let mut track = video();
            track["avg_frame_rate"] = json!(rate);
            track["r_frame_rate"] = json!(rate);
            assert!(result(json!([track])).is_err(), "{rate}");
        }
    }

    // ffmpeg -f lavfi -i 'color=s=64x48:r=15,geq=lum=26+20*N:cb=96:cr=160' \
    //   -f lavfi -i 'sine=frequency=440:sample_rate=48000' -t 0.666667 \
    //   -c:v libx264 -qp 12 -bf 2 -x264-params b-adapt=0:scenecut=0 \
    //   -pix_fmt yuv420p -c:a aac -ac 2 -b:a 64k solid_sine.mp4
    fn fixture() -> &'static [u8] {
        crate::test_fixture::bytes("tests/fixtures/h264/solid_sine.mp4")
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe with the fd protocol"]
    fn b_frames_are_presented_in_order_and_audio_uses_its_own_cursor() {
        let movie = Mp4Movie::open(fixture()).unwrap();
        assert_eq!((movie.width, movie.height, movie.frame_count), (64, 48, 10));
        assert_eq!((movie.fps_num, movie.fps_den), (15, 1));
        let mut video = H264Decoder::new(&movie).unwrap();
        let mut audio = AacDecoder::new(&movie).unwrap();
        for index in 0..10 {
            let frame = video.next_frame().unwrap();
            assert_eq!(frame.color_range, ColorRange::Mpeg);
            assert!(frame.y[0].abs_diff(26 + index * 20) <= 2);
            assert!(frame.u[0].abs_diff(96) <= 2);
            assert!(frame.v[0].abs_diff(160) <= 2);
        }
        assert!(video.next_frame().is_err());
        assert!(video.cur.y[0].abs_diff(206) <= 2);
        let mut samples = [0.0; 958];
        let mut total = 0;
        let mut feed = audio.begin_feed();
        loop {
            let n = feed.read_samples(&mut samples).unwrap();
            if n == 0 {
                break;
            }
            assert_eq!(n % 2, 0);
            total += n / 2;
        }
        // Some FFmpeg versions keep the padding of the last AAC packet.
        assert!((32_000..33_024).contains(&total));
        assert_eq!(audio.begin_feed().read_samples(&mut samples).unwrap(), 0);
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe with the fd protocol"]
    fn a_damaged_first_access_unit_fails_at_open() {
        let mut bytes = fixture().to_vec();
        // The first video packet follows mdat. Leave the trailing moov intact.
        assert_eq!(&bytes[44..48], b"mdat");
        bytes[48..728].fill(0xff);
        assert!(Mp4Movie::open(&bytes).is_err());
    }
}
