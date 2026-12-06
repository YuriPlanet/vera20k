//! WebM (AV1 video + Opus audio) movie replacements.
//!
//! VERA extension, no native counterpart: gamemd plays only Bink (`.bik`). A
//! package can ship `<NAME>.webm` beside or instead of `<NAME>.bik` and the
//! movie players use it in its place (docs/en/webm-movies.md). Retail data
//! holds no `.webm` file, so nothing here runs for a stock game.
//!
//! The container reader is hand-written like every other format in `assets/`:
//! an EBML walk that takes the first `V_AV1` track, the first `A_OPUS` track,
//! and their blocks' bytes and times. Unlaced `SimpleBlock`s and `BlockGroup`
//! blocks are read, as `ffmpeg -f webm` writes them; a laced block is refused.
//! Video is decoded by `assets::av1_decode`, audio by `opus-pure`.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::ops::Range;
use std::sync::Arc;

use opus_pure::{MAX_PACKET_SAMPLES, OpusDecoder};

use crate::assets::error::AssetError;

/// The rate Opus always decodes at here.
pub const OPUS_SAMPLE_RATE: u32 = 48_000;

/// The replacement looked up for the Bink movie `name`: a trailing `.bik`
/// (any case) gives way to `.webm`, any other name gains it.
/// `A00_F00E.BIK` → `A00_F00E.webm`, `A01_P01E` → `A01_P01E.webm`.
pub fn replacement_name(name: &str) -> String {
    let stem = name
        .len()
        .checked_sub(4)
        .filter(|&dot| {
            name.get(dot..)
                .is_some_and(|extension| extension.eq_ignore_ascii_case(".bik"))
        })
        .and_then(|dot| name.get(..dot))
        .unwrap_or(name);
    format!("{stem}.webm")
}

const ID_EBML: u32 = 0x1A45_DFA3;
const ID_SEGMENT: u32 = 0x1853_8067;
const ID_INFO: u32 = 0x1549_A966;
const ID_TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_NUMBER: u32 = 0xD7;
const ID_TRACK_TYPE: u32 = 0x83;
const ID_CODEC_ID: u32 = 0x86;
const ID_CODEC_PRIVATE: u32 = 0x63A2;
const ID_DEFAULT_DURATION: u32 = 0x23_E383;
const ID_VIDEO: u32 = 0xE0;
const ID_PIXEL_WIDTH: u32 = 0xB0;
const ID_PIXEL_HEIGHT: u32 = 0xBA;
const ID_CLUSTER: u32 = 0x1F43_B675;
const ID_CLUSTER_TIMESTAMP: u32 = 0xE7;
const ID_SIMPLE_BLOCK: u32 = 0xA3;
const ID_BLOCK_GROUP: u32 = 0xA0;
const ID_BLOCK: u32 = 0xA1;
/// Segment children: an unknown-size cluster ends where one of these starts.
const SEGMENT_CHILDREN: [u32; 7] = [
    ID_CLUSTER,
    0x114D_9B74, // SeekHead
    ID_INFO,
    ID_TRACKS,
    0x1C53_BB6B, // Cues
    0x1254_C367, // Tags
    0x1043_A770, // Chapters
];

fn invalid(reason: impl Into<String>) -> AssetError {
    AssetError::WebmMovieError {
        reason: reason.into(),
    }
}

/// One EBML element header: its id, where its payload starts, and where it
/// ends (`None` for an unknown size).
struct Element {
    id: u32,
    start: usize,
    end: Option<usize>,
}

/// A variable-length integer at `at`: (value without the length marker,
/// length, all value bits set).
fn vint(data: &[u8], at: usize, max_len: usize) -> Result<(u64, usize, bool), AssetError> {
    let first = *data
        .get(at)
        .ok_or_else(|| invalid("truncated EBML number"))?;
    let len = first.leading_zeros() as usize + 1;
    if len > max_len {
        return Err(invalid("EBML number too long"));
    }
    let bytes = data
        .get(at..at + len)
        .ok_or_else(|| invalid("truncated EBML number"))?;
    let mut value = u64::from(first) & (0xFF >> len);
    for &byte in &bytes[1..] {
        value = value << 8 | u64::from(byte);
    }
    let all_ones = value == (1u64 << (7 * len)) - 1;
    Ok((value, len, all_ones))
}

fn element(data: &[u8], at: usize, limit: usize) -> Result<Element, AssetError> {
    let scoped = data
        .get(..limit)
        .ok_or_else(|| invalid("element limit out of range"))?;
    let (id_value, id_len, _) = vint(scoped, at, 4)?;
    // Element ids keep their length marker.
    let id = (id_value | 1 << (7 * id_len)) as u32;
    let (size, size_len, unknown) = vint(scoped, at + id_len, 8)?;
    let start = at + id_len + size_len;
    let end = if unknown {
        None
    } else {
        let end = usize::try_from(size)
            .ok()
            .and_then(|size| start.checked_add(size))
            .filter(|&end| end <= limit)
            .ok_or_else(|| invalid(format!("element {id:#X} runs past its parent")))?;
        Some(end)
    };
    Ok(Element { id, start, end })
}

fn uint(bytes: &[u8]) -> Result<u64, AssetError> {
    if bytes.len() > 8 {
        return Err(invalid("integer element longer than 8 bytes"));
    }
    Ok(bytes
        .iter()
        .fold(0, |value, &byte| value << 8 | u64::from(byte)))
}

/// The children of `[start, end)`, each with its known end.
fn children(
    data: &[u8],
    start: usize,
    end: usize,
) -> impl Iterator<Item = Result<(u32, Range<usize>), AssetError>> + '_ {
    let mut at = start;
    std::iter::from_fn(move || {
        if at >= end {
            return None;
        }
        let item = element(data, at, end).and_then(|child| {
            let child_end = child
                .end
                .ok_or_else(|| invalid(format!("element {:#X} has no size", child.id)))?;
            at = child_end;
            Ok((child.id, child.start..child_end))
        });
        if item.is_err() {
            at = end;
        }
        Some(item)
    })
}

#[derive(Default)]
struct TrackEntry {
    number: u64,
    kind: u64,
    codec: Vec<u8>,
    private: Range<usize>,
    default_duration: u64,
    width: u64,
    height: u64,
}

fn track_entry(data: &[u8], range: Range<usize>) -> Result<TrackEntry, AssetError> {
    let mut track = TrackEntry::default();
    for child in children(data, range.start, range.end) {
        let (id, body) = child?;
        match id {
            ID_TRACK_NUMBER => track.number = uint(&data[body])?,
            ID_TRACK_TYPE => track.kind = uint(&data[body])?,
            ID_CODEC_ID => track.codec = data[body].to_vec(),
            ID_CODEC_PRIVATE => track.private = body,
            ID_DEFAULT_DURATION => track.default_duration = uint(&data[body])?,
            ID_VIDEO => {
                for video in children(data, body.start, body.end) {
                    let (id, body) = video?;
                    match id {
                        ID_PIXEL_WIDTH => track.width = uint(&data[body])?,
                        ID_PIXEL_HEIGHT => track.height = uint(&data[body])?,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(track)
}

/// One block: its track, its time in timestamp-scale ticks, its frame bytes.
struct RawBlock {
    track: u64,
    time: i64,
    frame: Range<usize>,
}

fn block(data: &[u8], body: Range<usize>, cluster_time: i64) -> Result<RawBlock, AssetError> {
    let (track, len, _) = vint(data, body.start, 8)?;
    let header = body.start + len;
    let fixed = data
        .get(header..header + 3)
        .filter(|_| header + 3 <= body.end)
        .ok_or_else(|| invalid("truncated block header"))?;
    let relative = i16::from_be_bytes([fixed[0], fixed[1]]);
    if fixed[2] & 0x06 != 0 {
        return Err(invalid("laced blocks are not supported"));
    }
    Ok(RawBlock {
        track,
        // Saturating: a damaged timestamp near the limit must not overflow.
        time: cluster_time.saturating_add(i64::from(relative)),
        frame: header + 3..body.end,
    })
}

/// Read one cluster from `start`; returns the position after it.
fn cluster(
    data: &[u8],
    start: usize,
    end: Option<usize>,
    segment_end: usize,
    blocks: &mut Vec<RawBlock>,
) -> Result<usize, AssetError> {
    let limit = end.unwrap_or(segment_end);
    let mut at = start;
    let mut time = 0i64;
    while at < limit {
        let child = element(data, at, limit)?;
        if end.is_none() && SEGMENT_CHILDREN.contains(&child.id) {
            // An unknown-size cluster ends where the next segment child starts.
            return Ok(at);
        }
        let child_end = child
            .end
            .ok_or_else(|| invalid("unknown-size element inside a cluster"))?;
        match child.id {
            ID_CLUSTER_TIMESTAMP => {
                time = i64::try_from(uint(&data[child.start..child_end])?)
                    .map_err(|_| invalid("cluster timestamp out of range"))?;
            }
            ID_SIMPLE_BLOCK => blocks.push(block(data, child.start..child_end, time)?),
            ID_BLOCK_GROUP => {
                for group_child in children(data, child.start, child_end) {
                    let (id, body) = group_child?;
                    if id == ID_BLOCK {
                        blocks.push(block(data, body, time)?);
                    }
                }
            }
            _ => {}
        }
        at = child_end;
    }
    Ok(limit)
}

/// Exact frame rate from a track's frame duration in nanoseconds. Muxers
/// round or truncate `1e9 * den / num` to whole nanoseconds, so the smallest
/// denominator whose rate reproduces the duration within 1 ns a frame is the
/// source's.
fn frame_rate(default_duration_ns: u64) -> Option<(u32, u32)> {
    if default_duration_ns == 0 {
        return None;
    }
    let duration = u128::from(default_duration_ns);
    for den in 1u128..=1001 {
        let num = (1_000_000_000 * den + duration / 2) / duration;
        if num == 0 {
            continue;
        }
        let error = (num * duration).abs_diff(1_000_000_000 * den);
        // Each of the `num` frames in `den` seconds is off by under 1 ns.
        if error < num {
            return Some((u32::try_from(num).ok()?, u32::try_from(den).ok()?));
        }
    }
    Some((1_000_000_000, u32::try_from(default_duration_ns).ok()?))
}

/// The Opus soundtrack of a movie.
pub struct OpusTrack {
    /// 1 or 2.
    pub channels: u16,
    /// Samples per channel the decoder outputs before the stream's first
    /// sample (`OpusHead` pre-skip).
    pub pre_skip: usize,
    /// The header's output gain, Q7.8 dB.
    pub gain_q8: i16,
    /// Packet times (nanoseconds) and bytes, in file order.
    packets: Vec<(i64, Range<usize>)>,
}

impl OpusTrack {
    fn from_head(head: &[u8]) -> Result<Self, AssetError> {
        if head.len() < 19 || &head[..8] != b"OpusHead" {
            return Err(invalid("Opus track without an OpusHead"));
        }
        let channels = u16::from(head[9]);
        let mapping = head[18];
        if !(1..=2).contains(&channels) || mapping != 0 {
            return Err(invalid("only mono and stereo Opus soundtracks are played"));
        }
        let gain_q8 = i16::from_le_bytes([head[16], head[17]]);
        Ok(Self {
            channels,
            pre_skip: usize::from(u16::from_le_bytes([head[10], head[11]])),
            gain_q8,
            packets: Vec::new(),
        })
    }

    pub fn packet_count(&self) -> usize {
        self.packets.len()
    }

    /// Start time of packet `index` in nanoseconds.
    pub fn packet_time_ns(&self, index: usize) -> Option<i64> {
        self.packets.get(index).map(|(time, _)| *time)
    }
}

/// A parsed `.webm` movie: one AV1 video track and an optional Opus track.
pub struct WebmMovie {
    data: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    /// Bytes of each displayed frame's temporal unit, in order.
    video: Vec<Range<usize>>,
    pub audio: Option<OpusTrack>,
}

impl WebmMovie {
    pub fn parse(data: Arc<[u8]>) -> Result<Self, AssetError> {
        let bytes: &[u8] = &data;
        let mut at = 0;
        let mut scale_ns: u64 = 1_000_000;
        let mut tracks = Vec::new();
        let mut blocks = Vec::new();
        let mut saw_ebml = false;
        while at < bytes.len() {
            let top = element(bytes, at, bytes.len())?;
            let top_end = top.end.unwrap_or(bytes.len());
            match top.id {
                ID_EBML => saw_ebml = true,
                ID_SEGMENT if saw_ebml => {
                    let mut child_at = top.start;
                    while child_at < top_end {
                        let child = element(bytes, child_at, top_end)?;
                        if child.id == ID_CLUSTER {
                            child_at =
                                cluster(bytes, child.start, child.end, top_end, &mut blocks)?;
                            continue;
                        }
                        let child_end = child
                            .end
                            .ok_or_else(|| invalid("unknown-size segment child"))?;
                        match child.id {
                            ID_INFO => {
                                for info in children(bytes, child.start, child_end) {
                                    let (id, body) = info?;
                                    if id == ID_TIMESTAMP_SCALE {
                                        scale_ns = uint(&bytes[body])?;
                                    }
                                }
                            }
                            ID_TRACKS => {
                                for entry in children(bytes, child.start, child_end) {
                                    let (id, body) = entry?;
                                    if id == ID_TRACK_ENTRY {
                                        tracks.push(track_entry(bytes, body)?);
                                    }
                                }
                            }
                            _ => {}
                        }
                        child_at = child_end;
                    }
                }
                _ if !saw_ebml => return Err(invalid("not an EBML file")),
                _ => {}
            }
            at = top_end;
        }
        let video_track = tracks
            .iter()
            .find(|track| track.kind == 1 && track.codec == b"V_AV1")
            .ok_or_else(|| invalid("no AV1 video track"))?;
        let (fps_num, fps_den) = frame_rate(video_track.default_duration)
            .ok_or_else(|| invalid("video track has no frame duration"))?;
        let width = u32::try_from(video_track.width).unwrap_or(0);
        let height = u32::try_from(video_track.height).unwrap_or(0);
        if width == 0 || height == 0 || width > 7680 || height > 4800 {
            return Err(invalid(format!("unusable picture size {width}x{height}")));
        }
        if scale_ns == 0 {
            return Err(invalid("zero timestamp scale"));
        }
        let audio_track = tracks
            .iter()
            .find(|track| track.kind == 2 && track.codec == b"A_OPUS");
        let mut audio = match audio_track {
            Some(track) => match OpusTrack::from_head(&bytes[track.private.clone()]) {
                Ok(audio) => Some((track.number, audio)),
                Err(err) => {
                    log::warn!("WebM movie soundtrack ignored: {err}");
                    None
                }
            },
            None => None,
        };
        let scale = i128::from(scale_ns);
        let mut video = Vec::new();
        for block in blocks {
            if block.track == video_track.number {
                video.push(block.frame);
            } else if let Some((number, track)) = audio.as_mut()
                && block.track == *number
            {
                let time = (i128::from(block.time) * scale)
                    .clamp(i128::from(i64::MIN), i128::from(i64::MAX))
                    as i64;
                track.packets.push((time, block.frame));
            }
        }
        if video.is_empty() {
            return Err(invalid("no video frames"));
        }
        Ok(Self {
            data,
            width,
            height,
            fps_num,
            fps_den,
            video,
            audio: audio.map(|(_, track)| track),
        })
    }

    pub fn frame_count(&self) -> usize {
        self.video.len()
    }

    pub fn video_packet(&self, index: usize) -> Result<&[u8], AssetError> {
        self.video
            .get(index)
            .and_then(|range| self.data.get(range.clone()))
            .ok_or_else(|| invalid(format!("video frame {index} out of range")))
    }

    fn audio_packet(&self, index: usize) -> Option<&[u8]> {
        let (_, range) = self.audio.as_ref()?.packets.get(index)?;
        self.data.get(range.clone())
    }
}

/// Decodes a movie's Opus packets in order to interleaved float samples at
/// [`OPUS_SAMPLE_RATE`], with the pre-skip dropped and the output gain applied.
pub struct OpusPacketDecoder {
    decoder: OpusDecoder,
    channels: usize,
    skip: usize,
    block: Vec<f32>,
}

impl OpusPacketDecoder {
    pub fn new(track: &OpusTrack) -> Result<Self, AssetError> {
        let channels = usize::from(track.channels);
        let mut decoder = OpusDecoder::new(OPUS_SAMPLE_RATE as i32, channels)
            .map_err(|err| invalid(format!("Opus decoder: {err}")))?;
        decoder.gain_q8 = i32::from(track.gain_q8);
        Ok(Self {
            decoder,
            channels,
            skip: track.pre_skip,
            block: vec![0.0; MAX_PACKET_SAMPLES * channels],
        })
    }

    pub fn channels(&self) -> u16 {
        self.channels as u16
    }

    /// Decode audio packet `index` of `movie`.
    pub fn decode(&mut self, movie: &WebmMovie, index: usize) -> Result<Vec<f32>, AssetError> {
        let packet = movie
            .audio_packet(index)
            .ok_or_else(|| invalid(format!("audio packet {index} out of range")))?;
        let frames = self
            .decoder
            .decode(packet, MAX_PACKET_SAMPLES, &mut self.block)
            .map_err(|err| invalid(format!("Opus packet {index}: {err}")))?;
        let dropped = self.skip.min(frames);
        self.skip -= dropped;
        let samples = self
            .block
            .get(dropped * self.channels..frames * self.channels)
            .ok_or_else(|| invalid("Opus decoder returned too many samples"))?;
        Ok(samples.to_vec())
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn replacement_names_swap_only_a_bik_extension() {
        assert_eq!(replacement_name("A00_F00E.BIK"), "A00_F00E.webm");
        assert_eq!(replacement_name("a01_p01e.bik"), "a01_p01e.webm");
        assert_eq!(replacement_name("RENEGADE"), "RENEGADE.webm");
        assert_eq!(replacement_name("intro.bk2"), "intro.bk2.webm");
    }

    /// `tests/fixtures/webm/solid_sine.webm`, made with ffmpeg 8 (libsvtav1,
    /// libopus): ten 32x16 frames of RGB (48, 128, 192) at 15 fps and a
    /// 1 kHz stereo sine. ffprobe: 10 video and 34 audio packets of 20 ms,
    /// the first at -7 ms and the next at 14 ms (millisecond times less the
    /// 6.5 ms pre-skip); OpusHead pre-skip 312. ffmpeg's own Opus decoder
    /// measures the sine at RMS -29.93 dBFS (0.0319) from 0.2 s on.
    fn fixture() -> WebmMovie {
        let bytes = crate::test_fixture::bytes("tests/fixtures/webm/solid_sine.webm");
        WebmMovie::parse(Arc::from(bytes)).unwrap()
    }

    #[test]
    fn ffmpeg_webm_tracks_parse_to_their_probed_shape() {
        let movie = fixture();
        assert_eq!((movie.width, movie.height), (32, 16));
        assert_eq!((movie.fps_num, movie.fps_den), (15, 1));
        assert_eq!(movie.frame_count(), 10);
        let audio = movie.audio.as_ref().unwrap();
        assert_eq!((audio.channels, audio.pre_skip, audio.gain_q8), (2, 312, 0));
        assert_eq!(audio.packet_count(), 34);
        // Block times are stored in milliseconds and still include the 6.5 ms
        // Opus codec delay; ffprobe prints them after removing it (-7 / 14 ms).
        assert_eq!(audio.packet_time_ns(0), Some(0));
        assert_eq!(audio.packet_time_ns(1), Some(21_000_000));
    }

    #[test]
    fn every_frame_decodes_to_the_source_colour_in_bt601_limited_range() {
        let movie = fixture();
        let mut decoder = crate::assets::av1_decode::Av1Decoder::new(32, 16).unwrap();
        // BT.601 limited-range Y'CbCr of RGB (48, 128, 192).
        let (r, g, b) = (48.0, 128.0, 192.0);
        let y = 16.0 + (65.481 * r + 128.553 * g + 24.966 * b) / 255.0;
        let u = 128.0 + (-37.797 * r - 74.203 * g + 112.0 * b) / 255.0;
        let v = 128.0 + (112.0 * r - 93.786 * g - 18.214 * b) / 255.0;
        for index in 0..movie.frame_count() {
            let frame = decoder
                .decode_frame(movie.video_packet(index).unwrap())
                .unwrap();
            assert_eq!(
                frame.color_range,
                crate::assets::bink_decode::ColorRange::Mpeg
            );
            let near = |actual: u8, expected: f64| (f64::from(actual) - expected).abs() <= 3.0;
            assert!(near(frame.y[8 * frame.stride_y + 16], y), "frame {index} Y");
            assert!(near(frame.u[4 * frame.stride_uv + 8], u), "frame {index} U");
            assert!(near(frame.v[4 * frame.stride_uv + 8], v), "frame {index} V");
        }
        assert!(movie.video_packet(10).is_err());
    }

    #[test]
    fn opus_track_decodes_the_sine_after_the_pre_skip() {
        let movie = fixture();
        let audio = movie.audio.as_ref().unwrap();
        let mut decoder = OpusPacketDecoder::new(audio).unwrap();
        let mut samples = Vec::new();
        for index in 0..audio.packet_count() {
            samples.extend(decoder.decode(&movie, index).unwrap());
        }
        // 34 packets of 960 samples a channel, less the 312 pre-skipped.
        assert_eq!(samples.len(), (34 * 960 - 312) * 2);
        // ffmpeg's RMS for the same span (0.2 s to 0.5 s, both channels).
        let middle = &samples[19_200..48_000];
        let rms = (middle.iter().map(|s| s * s).sum::<f32>() / middle.len() as f32).sqrt();
        assert!((rms - 0.031_9).abs() < 0.001, "RMS {rms}");
    }

    #[test]
    fn damaged_files_are_refused_without_a_panic() {
        let bytes = crate::test_fixture::bytes("tests/fixtures/webm/solid_sine.webm");
        for cut in [0, 4, 40, 200] {
            assert!(
                WebmMovie::parse(Arc::from(&bytes[..cut])).is_err(),
                "cut {cut}"
            );
        }
        assert!(WebmMovie::parse(Arc::from(&b"BIKi not a webm"[..])).is_err());
        // Any prefix either parses or is refused.
        for cut in (0..bytes.len()).step_by(97) {
            let _ = WebmMovie::parse(Arc::from(&bytes[..cut]));
        }
    }

    #[test]
    fn frame_rate_recovers_the_rational_rate_a_muxer_rounded() {
        // 1e9 / 15 = 66,666,666.67 ns: ffmpeg's WebM muxer writes 66,666,666.
        assert_eq!(frame_rate(66_666_667), Some((15, 1)));
        assert_eq!(frame_rate(66_666_666), Some((15, 1)));
        assert_eq!(frame_rate(33_366_666), Some((30_000, 1001)));
        assert_eq!(frame_rate(40_000_000), Some((25, 1)));
        assert_eq!(frame_rate(33_366_667), Some((30_000, 1001)));
        assert_eq!(frame_rate(0), None);
    }

    #[test]
    fn trailing_padding_obu_and_flush_do_not_stall_av1_decoder() {
        let movie = fixture();
        let mut decoder = crate::assets::av1_decode::Av1Decoder::new(32, 16).unwrap();
        let mut padded = movie.video_packet(0).unwrap().to_vec();
        // OBU_PADDING (type 15, has_size_field = 1, size = 0).
        padded.extend_from_slice(&[0x7A, 0x00]);
        decoder.decode_frame(&padded).unwrap();
        decoder.decode_frame(movie.video_packet(1).unwrap()).unwrap();
        decoder.flush();
        decoder.decode_frame(movie.video_packet(0).unwrap()).unwrap();
    }
}
