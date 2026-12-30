//! Reader for the CnCNet client's match recordings (`.yrrp`).
//!
//! A recording holds the launch settings, the whole map and every player's
//! orders, but no game state: playing it means running the match again. This
//! module only reads the file. It never touches a simulation.
//!
//! Layout, all little-endian: a fixed header, the deflated `spawn.ini`, the
//! deflated `spawnmap.ini`, the deflated frame stream ([`frames`]) and, for a
//! recording that was closed normally, a deflated statistics section
//! ([`client`]). The header locates each part.
//!
//! The settings also hold the players' network addresses and session tokens.
//! Nothing here returns or prints them.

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

use std::io::Read;
use std::path::Path;

use crate::rules::cncnet_client::CncnetClient;
use crate::rules::ini_parser::IniFile;
use crate::util::read_helpers::{read_i32_le, read_u32_le};

pub mod archives;
mod client;
mod frames;
mod settings;

pub use frames::{DroppedHouse, RecordedEvent, RecordedFrame};
pub use settings::{RecordedPlayer, RecordedSettings};

/// `YRRP` in file order.
const MAGIC: u32 = 0x5052_5259;
/// The only layout this reader knows. Additions that older readers can skip
/// keep the number; anything else raises it.
const FORMAT: u32 = 1;
const HEADER_LEN: usize = 1096;
/// The header number of a match over the Internet.
const INTERNET: u32 = 4;
/// Header flag bit 0: the recorder closed the file itself.
const CLOSED: u32 = 1;
const RNG_WORDS: usize = 250;

const MAX_FILE: usize = 256 << 20;
/// The settings are parsed, and tiny sections grow a thousandfold in memory.
/// Those seen so far stay under 5 KiB.
const MAX_SETTINGS: usize = 256 << 10;
/// The map is parsed too. A map from another player may be as large.
const MAX_MAP: usize = crate::map::source::MAX_TRANSFER_MAP_BYTES;
const MAX_STREAM: usize = 160 << 20;
const MAX_STATISTICS: usize = 8 << 20;

#[derive(Debug, thiserror::Error)]
pub enum RecordingError {
    #[error("the recording could not be read: {0}")]
    Io(#[from] std::io::Error),
    #[error("this is not a CnCNet recording")]
    NotARecording,
    #[error("recording format {0} is not supported")]
    UnsupportedFormat(u32),
    #[error("the recording is of {0}, which is not supported yet")]
    UnsupportedMatch(String),
    #[error("the recording ends inside its {0}")]
    Truncated(&'static str),
    #[error("the recording's {part} is larger than {limit}")]
    TooLarge { part: &'static str, limit: usize },
    #[error("the recording's {0} is damaged")]
    Damaged(&'static str),
    #[error("frame {frame} of the recording is damaged: {what}")]
    DamagedFrame { frame: u32, what: &'static str },
    #[error("frame {frame} holds an order this version does not know (0x{opcode:02X})")]
    UnknownOrder { frame: u32, opcode: u8 },
    #[error("the recording comes from a CnCNet client this version does not know ({0})")]
    UnknownClient(String),
    #[error("the recording does not say which CnCNet client made it")]
    MissingClient,
    #[error("the recording names two different CnCNet clients")]
    ConflictingClient,
    /// The file is whole, but playback lacks something the match needs.
    #[error("{0}")]
    NotPlayable(String),
}

pub type Result<T> = std::result::Result<T, RecordingError>;

/// The scenario's random state when recording began.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedRng {
    pub indices: [u32; 2],
    pub words: Vec<u32>,
}

/// One whole recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    pub client: CncnetClient,
    pub seed: i32,
    pub rng: RecordedRng,
    /// The next object ID the game would have given out.
    pub next_object_id: i32,
    /// The original's speed setting, 0 (fastest) to 6.
    pub game_speed: u32,
    /// Seconds since 1970 when recording began.
    pub started_unix: u64,
    pub settings: RecordedSettings,
    /// The client's files by name, each with the SHA-1 it had in hex.
    pub client_files: Vec<(String, String)>,
    /// `spawnmap.ini`: the map with the lobby's rule options merged in.
    pub map: Vec<u8>,
    pub frames: Vec<RecordedFrame>,
    /// False for a recording cut off by a crash. [`Self::frames`] then ends
    /// with the last whole frame.
    pub complete: bool,
}

/// What a list of recordings shows of one. It names no player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingSummary {
    /// The map's name in the client's lobby, or empty.
    pub map_name: String,
    /// Seconds since 1970 when recording began.
    pub started_unix: u64,
}

/// Whether a file is a CnCNet client's recording, by its name.
pub fn is_recording(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("yrrp"))
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_FILE as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl Recording {
    pub fn read(path: &Path) -> Result<Self> {
        Self::decode(&read_file(path)?)
    }

    /// Reads only the header and the settings. The rest of the file may still
    /// turn out to be damaged or not supported.
    pub fn inspect(path: &Path) -> Result<RecordingSummary> {
        let mut file = std::fs::File::open(path)?;
        let mut start = Vec::new();
        file.by_ref()
            .take(HEADER_LEN as u64)
            .read_to_end(&mut start)?;
        let size = |at| u64::from(word(&start, at).unwrap_or_default());
        let end = (size(8) + size(1032)).min((HEADER_LEN + MAX_SETTINGS) as u64);
        file.take(end.saturating_sub(HEADER_LEN as u64))
            .read_to_end(&mut start)?;
        Self::summarize(&start)
    }

    /// `start` holds at least the file's settings.
    fn summarize(start: &[u8]) -> Result<RecordingSummary> {
        let (settings, _) = opening(start)?;
        Ok(RecordingSummary {
            map_name: RecordedSettings::read(&settings_ini(settings)?)?.map_name,
            started_unix: wide(start, 1044)?,
        })
    }

    /// How fast the match was played. Its speed setting means a frame rate,
    /// as in every match of several people, also at the fastest one.
    pub fn frames_per_second(&self) -> u16 {
        crate::sim::game_options::frame_rate_for_game_speed(self.game_speed as i32)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let file = Container::open(bytes)?;
        let ini = file.settings()?;
        let settings = RecordedSettings::read(&ini)?;
        let client = client::identify(file.statistics()?.as_deref(), &ini)?;
        let (frames, complete) = file.frames()?;
        Ok(Self {
            client,
            seed: file.seed,
            rng: file.rng()?,
            next_object_id: file.next_object_id,
            game_speed: file.game_speed,
            started_unix: file.started_unix,
            settings,
            client_files: client::files(&ini).collect(),
            map: file.map()?,
            frames,
            complete,
        })
    }
}

/// A little-endian word of the header.
fn word(bytes: &[u8], at: usize) -> Result<u32> {
    read_u32_le(bytes, at).ok_or(RecordingError::Truncated("header"))
}

fn wide(bytes: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from(word(bytes, at)?) | u64::from(word(bytes, at + 4)?) << 32)
}

fn part<'a>(bytes: &'a [u8], name: &'static str, start: usize, len: usize) -> Result<&'a [u8]> {
    start
        .checked_add(len)
        .and_then(|end| bytes.get(start..end))
        .ok_or(RecordingError::Truncated(name))
}

/// Checks what kind of file this is. Returns its settings and where they end.
fn opening(bytes: &[u8]) -> Result<(Packed<'_>, usize)> {
    if read_u32_le(bytes, 0) != Some(MAGIC) {
        return Err(RecordingError::NotARecording);
    }
    let word = |at| word(bytes, at);
    let format = word(4)?;
    if format != FORMAT {
        return Err(RecordingError::UnsupportedFormat(format));
    }
    let header_len = word(8)? as usize;
    if header_len < HEADER_LEN || word(1040)? > 6 {
        return Err(RecordingError::Damaged("header"));
    }
    let kind = match word(12)? {
        INTERNET => None,
        0 => Some("a campaign mission".to_owned()),
        3 => Some("a LAN game".to_owned()),
        5 => Some("a skirmish game".to_owned()),
        other => Some(format!("an unknown kind of game ({other})")),
    };
    if let Some(kind) = kind {
        return Err(RecordingError::UnsupportedMatch(kind));
    }
    let packed = part(bytes, "settings", header_len, word(1032)? as usize)?;
    let settings = Packed {
        bytes: packed,
        raw: word(1084)? as usize,
    };
    Ok((settings, header_len + packed.len()))
}

fn settings_ini(settings: Packed<'_>) -> Result<IniFile> {
    let bytes = settings.unpack("settings", MAX_SETTINGS)?;
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    Ok(IniFile::from_str(&String::from_utf8_lossy(text)))
}

/// The checked header and the compressed parts it locates.
struct Container<'a> {
    bytes: &'a [u8],
    seed: i32,
    next_object_id: i32,
    game_speed: u32,
    started_unix: u64,
    last_frame: u32,
    closed: bool,
    settings: Packed<'a>,
    map: Packed<'a>,
    stream: &'a [u8],
    statistics: Option<Packed<'a>>,
}

/// A deflated part and the size the header says it inflates to.
#[derive(Clone, Copy)]
struct Packed<'a> {
    bytes: &'a [u8],
    raw: usize,
}

impl<'a> Container<'a> {
    fn open(bytes: &'a [u8]) -> Result<Self> {
        if bytes.len() > MAX_FILE {
            return Err(RecordingError::TooLarge {
                part: "file",
                limit: MAX_FILE,
            });
        }
        let (settings, map_start) = opening(bytes)?;
        let word = |at| word(bytes, at);
        let signed = |at| read_i32_le(bytes, at).ok_or(RecordingError::Truncated("header"));
        let size = |at| Ok::<_, RecordingError>(word(at)? as usize);
        let part = |name, start, len| part(bytes, name, start, len);
        let map = Packed {
            bytes: part("map", map_start, size(1036)?)?,
            raw: size(1088)?,
        };
        let stream_start = map_start + map.bytes.len();
        // Two optional parts follow the stream. Each is stamped into the
        // header only once it is whole, so an interrupted file has neither.
        let trailing = |name, at: usize, len: usize| {
            let (start, len) = (wide(bytes, at)?, size(len)?);
            if start == 0 && len == 0 {
                return Ok(None);
            }
            let start = usize::try_from(start).map_err(|_| RecordingError::Truncated(name))?;
            if start < stream_start {
                return Err(RecordingError::Damaged("header"));
            }
            part(name, start, len).map(|bytes| Some((start, bytes)))
        };
        let saves = trailing("saved positions", 1060, 1068)?;
        let statistics = trailing("statistics", 1072, 1080)?;
        let stream_end = [saves, statistics]
            .into_iter()
            .flatten()
            .map(|(start, _)| start)
            .min()
            .unwrap_or(bytes.len());
        Ok(Self {
            bytes,
            seed: signed(20)?,
            next_object_id: signed(16)?,
            game_speed: word(1040)?,
            started_unix: wide(bytes, 1044)?,
            last_frame: word(1052)?,
            closed: word(1056)? & CLOSED != 0,
            settings,
            map,
            stream: part("frames", stream_start, stream_end - stream_start)?,
            statistics: match statistics {
                Some((_, bytes)) => Some(Packed {
                    bytes,
                    raw: size(1092)?,
                }),
                None => None,
            },
        })
    }

    fn rng(&self) -> Result<RecordedRng> {
        let word = |at| read_u32_le(self.bytes, at).ok_or(RecordingError::Truncated("header"));
        let indices = [word(24)?, word(28)?];
        if indices.iter().any(|&index| index as usize >= RNG_WORDS) {
            return Err(RecordingError::Damaged("random state"));
        }
        let words = (0..RNG_WORDS)
            .map(|index| word(32 + 4 * index))
            .collect::<Result<_>>()?;
        Ok(RecordedRng { indices, words })
    }

    fn settings(&self) -> Result<IniFile> {
        settings_ini(self.settings)
    }

    fn map(&self) -> Result<Vec<u8>> {
        self.map.unpack("map", MAX_MAP)
    }

    fn statistics(&self) -> Result<Option<Vec<u8>>> {
        self.statistics
            .map(|part| part.unpack("statistics", MAX_STATISTICS))
            .transpose()
    }

    /// The frames, and whether the recording was closed normally.
    fn frames(&self) -> Result<(Vec<RecordedFrame>, bool)> {
        let (stream, packed_end) = inflate(self.stream, "frames", MAX_STREAM)?;
        let (frames, end) = frames::read(&stream)?;
        // An interrupted file may hold more bytes after its compressed stream.
        if !self.closed {
            return Ok((frames, false));
        }
        match (packed_end, end) {
            (End::Exact, End::Exact) => {}
            (End::Missing, _) | (_, End::Missing) => {
                return Err(RecordingError::Truncated("frames"));
            }
            _ => return Err(RecordingError::Damaged("end of frames")),
        }
        if frames
            .last()
            .is_none_or(|last| last.frame != self.last_frame)
        {
            return Err(RecordingError::Damaged("frame count"));
        }
        Ok((frames, true))
    }
}

impl Packed<'_> {
    fn unpack(self, part: &'static str, limit: usize) -> Result<Vec<u8>> {
        if self.raw > limit {
            return Err(RecordingError::TooLarge { part, limit });
        }
        if self.raw == 0 || self.bytes.is_empty() {
            return Err(RecordingError::Damaged(part));
        }
        // One byte past the stated size is enough to prove it wrong.
        match inflate(self.bytes, part, self.raw) {
            Ok((out, End::Exact)) if out.len() == self.raw => Ok(out),
            Ok((_, End::Missing)) => Err(RecordingError::Truncated(part)),
            Ok(_) | Err(RecordingError::TooLarge { .. }) => Err(RecordingError::Damaged(part)),
            Err(error) => Err(error),
        }
    }
}

/// Where data that marks its own end stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// The bytes ran out before the mark.
    Missing,
    /// The mark is the last thing in the bytes.
    Exact,
    /// More bytes follow the mark.
    Early,
}

/// Raw deflate. It never writes more than one byte past `limit`.
fn inflate(input: &[u8], part: &'static str, limit: usize) -> Result<(Vec<u8>, End)> {
    const STEP: usize = 64 << 10;
    let mut decoder = flate2::Decompress::new(false);
    let mut out = Vec::new();
    loop {
        // Grow with the data that really arrives, never by a stated size.
        if out.len() == out.capacity() {
            out.reserve_exact(out.len().max(STEP).min(limit + 1 - out.len()));
        }
        let (read, written) = (decoder.total_in(), out.len());
        let rest = usize::try_from(read)
            .ok()
            .and_then(|read| input.get(read..))
            .unwrap_or_default();
        let status = decoder
            .decompress_vec(rest, &mut out, flate2::FlushDecompress::None)
            .map_err(|_| RecordingError::Damaged(part))?;
        if out.len() > limit {
            return Err(RecordingError::TooLarge { part, limit });
        }
        if status == flate2::Status::StreamEnd {
            let end = if decoder.total_in() == input.len() as u64 {
                End::Exact
            } else {
                End::Early
            };
            return Ok((out, end));
        }
        if decoder.total_in() == read && out.len() == written {
            return Ok((out, End::Missing));
        }
    }
}

/// The first bytes of a recording, as far as [`Recording::inspect`] reads one.
#[cfg(any(test, feature = "test-support"))]
pub fn start_of_file_for_test(settings: &str, started_unix: u32) -> Vec<u8> {
    use std::io::Write;

    let mut packed = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
    packed.write_all(settings.as_bytes()).unwrap();
    let packed = packed.finish().unwrap();
    let mut out = vec![0; HEADER_LEN];
    for (at, value) in [
        (0, MAGIC),
        (4, FORMAT),
        (8, HEADER_LEN as u32),
        (12, 4),
        (1032, packed.len() as u32),
        (1044, started_unix),
        (1084, settings.len() as u32),
    ] {
        out[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    out.extend(packed);
    out
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests;
