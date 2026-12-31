//! A portable recording holds its map, input journal and minute boundaries.
//! The first boundary is a shared compression dictionary. Other boundaries
//! never depend on one another, so seeking requires no chain of restores.
//! The browser reads recordings but does not write them.

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use super::player::ReplayPlayback;
use super::player::{
    ReplayArchive, ReplayLog, ReplayMetadata, ReplayMinutes, ReplayStartup, ReplayTick,
};
use crate::sim::command_queue::{CHECKSUM_HISTORY_LEN, FrameChecksumState};
use crate::sim::runtime::SimRuntime;
use crate::sim::scenario_session::ScenarioGameMode;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::util::{
    file_system,
    sha256::{sha256_bytes, sha256_hex},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::fs::File;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::io::Write;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SIGNATURE: &[u8; 8] = b"VERAREP\x01";
const PREFIX: usize = 8 + 4 + 32;
const MAX_INDEX: usize = 1 << 20;
const MAX_MAP: usize = 16 << 20;
const MAX_FILE: usize = 512 << 20;
const MAX_JOURNAL: usize = 256 << 20;
const MAX_POINT: usize = Simulation::MAX_CHECKPOINT_BYTES + (8 << 20);
const MAX_MINUTES: usize = 1440;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
const COMPRESSION: i32 = 10;
/// Covers the largest minute together with its dictionary, the first minute.
/// zstd takes less for smaller blocks. A smaller window would leave most of
/// the dictionary out of reach and store a large map's worlds almost whole.
const WINDOW_LOG: u32 = 27;

/// An open recording. The browser holds the whole file the page handed over.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
type Source = File;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
type Source = std::io::Cursor<Arc<[u8]>>;

fn open_source(path: &Path) -> Result<Source> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    return Ok(file_system::regular_file(path)?);
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    Ok(std::io::Cursor::new(file_system::read_shared(path)?))
}

/// The private folder the map of an open recording lies in, removed with it.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug)]
struct Scratch(tempfile::TempDir);
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[derive(Debug)]
struct Scratch(PathBuf);

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl Scratch {
    fn new() -> Result<Self> {
        let folder = tempfile::Builder::new().prefix("vera-replay-").tempdir()?;
        Ok(Self(folder))
    }

    fn path(&self) -> &Path {
        self.0.path()
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl Scratch {
    fn new() -> Result<Self> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = PathBuf::from(format!("/vera-replay-{n}"));
        file_system::create_dir_all(&folder)?;
        Ok(Self(folder))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl Drop for Scratch {
    fn drop(&mut self) {
        file_system::forget_tree(&self.0);
    }
}

impl ReplayLog {
    /// The startup of a recording that can be packed.
    fn packable_startup(&self) -> Result<&ReplayStartup> {
        let startup = self.standalone_startup()?;
        ensure!(
            startup.session().is_battle() && self.minute_records().is_some(),
            "only a whole battle can be packed"
        );
        Ok(startup)
    }

    /// Check that this recording, once it ends, and its `map` go into one
    /// `.vrep` file.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn check_packs(&self, map: &[u8]) -> Result<()> {
        let startup = self.valid_startup()?;
        ensure!(
            startup.session().is_battle() && self.minute_records().is_some(),
            "only a whole battle can be packed"
        );
        check_name(startup.map_name())?;
        ensure!(
            map.len() <= MAX_MAP && sha256_hex(map) == startup.map_sha256(),
            "recording map identity differs"
        );
        Ok(())
    }

    /// The records of one minute.
    fn minute_records(&self) -> Option<usize> {
        (1..=1000)
            .contains(&self.header.tick_hz)
            .then_some(self.header.tick_hz as usize * 60)
    }
}

pub(super) fn matches(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vrep"))
}

#[derive(Debug, Serialize, Deserialize)]
struct Part {
    size: usize,
    raw: usize,
    sha256: String,
    #[serde(skip)]
    offset: u64,
}

/// Feed the journal straight to the compressor. Limit its uncompressed
/// size while serializing, before a large match can allocate a second log.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
struct JournalWriter<W> {
    encoder: W,
    raw: usize,
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl<W: Write> Write for JournalWriter<W> {
    fn write(&mut self, chunk: &[u8]) -> std::io::Result<usize> {
        if chunk.len() > MAX_JOURNAL - self.raw {
            return Err(std::io::Error::other("replay journal too large"));
        }
        let n = self.encoder.write(chunk)?;
        self.raw += n;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.encoder.flush()
    }
}

impl Part {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn append(out: &mut Vec<u8>, raw: &[u8], dictionary: &[u8], cap: usize) -> Result<Self> {
        ensure!(
            !raw.is_empty() && raw.len() <= cap,
            "invalid replay block size"
        );
        let mut writer = zstd::bulk::Compressor::new(COMPRESSION)?;
        writer.window_log(WINDOW_LOG)?;
        // The ordinary match tables forget all but the last few million
        // positions. The long-distance one covers a whole large world.
        writer.long_distance_matching(true)?;
        writer
            .context_mut()
            .ref_prefix(dictionary)
            .map_err(|code| anyhow::anyhow!("zstd error {code:#x}"))?;
        let data = writer.compress(raw)?;
        ensure!(
            out.len().saturating_add(data.len()) <= MAX_FILE,
            "recording too large"
        );
        let result = Self::compressed(&data, raw.len());
        out.extend_from_slice(&data);
        Ok(result)
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn compressed(data: &[u8], raw: usize) -> Self {
        Self {
            size: data.len(),
            raw,
            sha256: sha256_hex(data),
            offset: 0,
        }
    }

    fn locate(&mut self, offset: &mut u64, cap: usize, end: u64) -> Result<()> {
        ensure!(
            self.raw > 0
                && self.raw <= cap
                && self.size > 0
                && self.size <= cap + (1 << 20)
                && self.sha256.len() == 64,
            "invalid replay block"
        );
        self.offset = *offset;
        *offset = offset
            .checked_add(self.size as u64)
            .context("replay offset overflow")?;
        ensure!(*offset <= end, "truncated replay block");
        Ok(())
    }

    fn read(&self, file: &mut Source, dictionary: &[u8]) -> Result<Vec<u8>> {
        file.seek(SeekFrom::Start(self.offset))?;
        let mut input = vec![0; self.size];
        file.read_exact(&mut input)?;
        ensure!(sha256_hex(&input) == self.sha256, "damaged replay block");
        let mut decoder = zstd::bulk::Decompressor::with_dictionary(dictionary)?;
        decoder.window_log_max(WINDOW_LOG)?;
        let bytes = decoder.decompress(&input, self.raw)?;
        ensure!(bytes.len() == self.raw, "bad replay block length");
        Ok(bytes)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Directory {
    map_name: String,
    /// The recording's replay format, as in the journal's header.
    version: u32,
    mode: ScenarioGameMode,
    /// The journal's provenance again, for a program that picks the version to
    /// play it with. Recordings from before it name none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    metadata: Option<ReplayMetadata>,
    layout: u32,
    records: usize,
    interval: usize,
    journal: Part,
    map: Part,
    /// The world after each whole minute; `None` where none could be stored.
    minutes: Vec<Option<Minute>>,
}

/// The world after a frame and any pause or cheat recorded with it.
#[derive(Debug, Serialize, Deserialize)]
struct Minute {
    state_hash: u64,
    world: Part,
}

fn check_name(name: &str) -> Result<()> {
    ensure!(
        crate::map::source::is_logical_name(name)
            && name.len() <= 240
            && !name.contains(['<', '>', '"', '|', '?', '*'])
            && (crate::map::source::is_loose_map_name(Path::new(scratch_name(name)))
                || scratch_name(name).eq_ignore_ascii_case(SPAWN_MAP)),
        "a recording must name a map file"
    );
    Ok(())
}

/// The map a client program puts beside `spawn.ini` for a `-SPAWN` launch.
const SPAWN_MAP: &str = "spawnmap.ini";

/// The file name the map gets while its recording is open. The recorded name
/// can have folders, in either spelling, which the scratch folder does not.
fn scratch_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

impl Directory {
    /// The directory and its digest, which covers every block's digest.
    fn read(file: &mut Source) -> Result<(Self, [u8; 32])> {
        let end = file.seek(SeekFrom::End(0))?;
        file.rewind()?;
        ensure!(end <= MAX_FILE as u64, "recording too large");
        let mut prefix = [0u8; PREFIX];
        file.read_exact(&mut prefix)?;
        ensure!(&prefix[..8] == SIGNATURE, "unknown recording version");
        let len = u32::from_le_bytes(prefix[8..12].try_into()?) as usize;
        ensure!(
            (1..=MAX_INDEX).contains(&len),
            "invalid recording index size"
        );
        let mut data = vec![0; len];
        file.read_exact(&mut data)?;
        let index = sha256_bytes(&data);
        ensure!(index == prefix[12..], "damaged recording index");
        let mut header: Self = serde_json::from_slice(&data)?;
        check_name(&header.map_name)?;
        ensure!(
            (60..=60000).contains(&header.interval)
                && header.interval.is_multiple_of(60)
                && header.records > 0
                && header.minutes.len() <= MAX_MINUTES
                && header.minutes.len() == (header.records - 1) / header.interval,
            "invalid minute table"
        );
        let mut offset = (PREFIX + len) as u64;
        header.journal.locate(&mut offset, MAX_JOURNAL, end)?;
        header.map.locate(&mut offset, MAX_MAP, end)?;
        for minute in header.minutes.iter_mut().flatten() {
            minute.world.locate(&mut offset, MAX_POINT, end)?;
        }
        ensure!(offset == end, "trailing recording data");
        Ok((header, index))
    }
}

/// Read the small directory only. Listing hundreds of recordings must not
/// inflate hundreds of command streams or materialize temporary maps.
pub(super) fn inspect(path: &Path) -> Result<(String, ScenarioGameMode)> {
    let (d, _) = Directory::read(&mut open_source(path)?)?;
    Ok((d.map_name, d.mode))
}

#[derive(Debug)]
struct Container {
    path: PathBuf,
    index: [u8; 32],
    // Normal map loading still validates the physical map identity. Keep
    // only this private scratch file alive for the lifetime of the player.
    _scratch: Scratch,
    map_file: String,
}

/// One viewer's own handle. The first minute is the others' dictionary.
struct Minutes {
    file: Source,
    directory: Directory,
    first: Vec<u8>,
}

pub(super) fn open(path: &Path) -> Result<(ReplayLog, String)> {
    let mut file = open_source(path)?;
    let (directory, index) = Directory::read(&mut file)?;
    let bytes = directory.journal.read(&mut file, &[])?;
    let mut replay = ReplayLog::decode_json(&bytes)?;
    let identity = sha256_hex(&bytes);
    drop(bytes);
    let startup = replay.packable_startup()?;
    ensure!(
        replay.ticks.len() == directory.records
            && replay.minute_records() == Some(directory.interval)
            && startup.map_name() == directory.map_name
            && replay.header.map_name == directory.map_name
            && replay.header.version == directory.version
            && startup.recorded_game_mode() == directory.mode,
        "recording index and journal disagree"
    );
    let map = directory.map.read(&mut file, &[])?;
    ensure!(
        sha256_hex(&map) == startup.map_sha256(),
        "wrong map in recording"
    );
    let scratch = Scratch::new()?;
    let map_path = scratch.path().join(scratch_name(&directory.map_name));
    file_system::write_new(&map_path, &map)?;
    let map_file = map_path
        .to_str()
        .context("non-UTF8 replay scratch path")?
        .to_owned();
    replay.archive = Some(Arc::new(Container {
        path: path.to_owned(),
        index,
        _scratch: scratch,
        map_file,
    }));
    Ok((replay, identity))
}

impl ReplayArchive for Container {
    fn map_file(&self) -> &str {
        &self.map_file
    }

    fn open_minutes(&self) -> Result<Box<dyn ReplayMinutes>> {
        let mut file = open_source(&self.path)?;
        let (directory, index) = Directory::read(&mut file)?;
        ensure!(
            index == self.index,
            "the recording changed while it was open"
        );
        Ok(Box::new(Minutes {
            file,
            directory,
            first: Vec::new(),
        }))
    }
}

impl ReplayMinutes for Minutes {
    fn stored(&self) -> Vec<usize> {
        // Another layout can still replay the input journal normally.
        if self.directory.layout != crate::sim::snapshot::snapshot_layout() {
            return Vec::new();
        }
        let minutes = (1..).zip(&self.directory.minutes);
        minutes
            .filter_map(|(n, minute)| minute.is_some().then_some(n))
            .collect()
    }

    fn restore(
        &mut self,
        current: &SimRuntime,
        record: usize,
        entry: &ReplayTick,
    ) -> Result<(SimRuntime, FrameChecksumState)> {
        let n = record / self.directory.interval;
        ensure!(
            self.stored().contains(&n) && record.is_multiple_of(self.directory.interval),
            "unknown replay boundary"
        );
        // The first stored minute is the others' dictionary.
        let mut stored = self.directory.minutes.iter().flatten();
        let first = stored.next().context("no stored minute")?;
        let minute = self.directory.minutes[n - 1]
            .as_ref()
            .context("unknown replay boundary")?;
        ensure!(
            !entry.scenario_services.is_empty()
                || entry
                    .state_hash
                    .is_none_or(|hash| hash == minute.state_hash),
            "replay boundary and journal disagree"
        );
        if self.first.is_empty() {
            self.first = first.world.read(&mut self.file, &[])?;
        }
        let raw;
        let bytes = if std::ptr::eq(minute, first) {
            &self.first
        } else {
            raw = minute.world.read(&mut self.file, &self.first)?;
            &raw
        };
        let (world, extras, checksum) = split_boundary(bytes)?;
        Ok((
            current.restore_indexed_minute(world, extras, entry.tick, minute.state_hash)?,
            checksum,
        ))
    }
}

fn split_boundary(bytes: &[u8]) -> Result<(&[u8], &[u8], FrameChecksumState)> {
    const RING_END: usize = 4 + CHECKSUM_HISTORY_LEN * 4;
    ensure!(bytes.len() > RING_END + 9, "short replay boundary");
    let world = u32::from_le_bytes(bytes[..4].try_into()?) as usize;
    let values: Vec<_> = bytes[4..RING_END]
        .chunks_exact(4)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
        .collect();
    let gate = &bytes[RING_END..RING_END + 9];
    let timing = match gate[0] {
        0 if gate[1..] == [0; 8] => None,
        1 => Some((
            i32::from_le_bytes(gate[1..5].try_into()?),
            i32::from_le_bytes(gate[5..9].try_into()?),
        )),
        _ => anyhow::bail!("bad replay comparison gate"),
    };
    let checksum =
        FrameChecksumState::from_replay_ring(&values, timing).context("bad checksum ring")?;
    let body = &bytes[RING_END + 9..];
    ensure!(
        world > 0
            && world < body.len()
            && world <= Simulation::MAX_CHECKPOINT_BYTES
            && body.len() - world <= 8 << 20,
        "invalid replay world length"
    );
    Ok((&body[..world], &body[world..], checksum))
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn pack_boundary(world: &[u8], extras: &[u8], checksum: &FrameChecksumState) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(world.len() + extras.len() + 4 * CHECKSUM_HISTORY_LEN + 13);
    bytes.extend_from_slice(&u32::try_from(world.len())?.to_le_bytes());
    let (values, gate) = checksum.replay_ring();
    for &item in values {
        bytes.extend_from_slice(&item.to_le_bytes());
    }
    bytes.push(u8::from(gate.is_some()));
    let (start, left) = gate.unwrap_or_default();
    bytes.extend_from_slice(&start.to_le_bytes());
    bytes.extend_from_slice(&left.to_le_bytes());
    bytes.extend_from_slice(world);
    bytes.extend_from_slice(extras);
    split_boundary(&bytes)?;
    Ok(bytes)
}

/// The minutes of one recording, compressed as they come. The first one is
/// the others' dictionary.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Default)]
struct MinuteStore {
    first: Vec<u8>,
    stored: Vec<(usize, Minute)>,
    // Keep just the dictionary and small directory in memory. The scratch
    // file is private and disappears when the match is closed or abandoned.
    spool: Option<File>,
    bytes: usize,
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl MinuteStore {
    fn add(&mut self, record: usize, state_hash: u64, bytes: Vec<u8>) -> Result<()> {
        let mut data = Vec::new();
        let world = Part::append(&mut data, &bytes, &self.first, MAX_POINT)?;
        ensure!(
            data.len() <= MAX_FILE - self.bytes,
            "replay minute storage full"
        );
        let file = match &mut self.spool {
            Some(file) => file,
            slot => slot.insert(tempfile::tempfile()?),
        };
        file.write_all(&data)?;
        self.bytes += data.len();
        self.stored.push((record, Minute { state_hash, world }));
        if self.first.is_empty() {
            self.first = bytes;
        }
        Ok(())
    }

    /// Keep a whole prefix of the stored blocks, including the dictionary.
    /// Unavailable minutes can be reconstructed from the input journal.
    fn index(&mut self, interval: usize, slots: &mut [Option<Minute>], budget: usize) -> usize {
        let mut size = 0;
        for (record, minute) in self.stored.drain(..) {
            // A boundary at the very end has nothing to play after it.
            let Some(slot) = slots.get_mut(record / interval - 1) else {
                break;
            };
            if minute.world.size > budget - size {
                break;
            }
            size += minute.world.size;
            *slot = Some(minute);
        }
        size
    }
}

/// Takes the restorable minutes of a match while it is played. Only the copy
/// of the world is made between two frames; a thread compresses it.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub struct LiveMinutes {
    sender: Option<std::sync::mpsc::SyncSender<(usize, u64, Vec<u8>)>>,
    worker: Option<std::thread::JoinHandle<MinuteStore>>,
    last: usize,
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl LiveMinutes {
    pub fn start() -> Result<Self> {
        let (sender, jobs) = std::sync::mpsc::sync_channel::<(usize, u64, Vec<u8>)>(1);
        let worker = std::thread::Builder::new()
            .name("replay-minutes".into())
            .spawn(move || {
                let mut store = MinuteStore::default();
                for (record, state_hash, bytes) in jobs {
                    if let Err(error) = store.add(record, state_hash, bytes) {
                        log::warn!("Replay checkpoints stopped at record {record}: {error:#}");
                        break;
                    }
                }
                store
            })?;
        Ok(Self {
            sender: Some(sender),
            worker: Some(worker),
            last: 0,
        })
    }

    /// Call before each frame, when nothing more can join the last record.
    /// A minute that cannot be stored only makes a jump there slower.
    pub fn before_frame(
        &mut self,
        log: &ReplayLog,
        sim: &mut Simulation,
        checksum: &FrameChecksumState,
    ) {
        let record = log.ticks.len();
        let due = log
            .minute_records()
            .is_some_and(|interval| record > 0 && record.is_multiple_of(interval));
        if !due || self.sender.is_none() || record == self.last || !log.carries_actions() {
            return;
        }
        self.last = record;
        let taken = sim.recording_boundary().and_then(|boundary| {
            let bytes = pack_boundary(&boundary.world, &boundary.extras, checksum)?;
            // A slow disk or compressor must never stall the simulation or
            // queue more worlds. A full queue only costs this jump point.
            if let Some(sender) = &self.sender
                && let Err(std::sync::mpsc::TrySendError::Disconnected(_)) =
                    sender.try_send((record, boundary.hash, bytes))
            {
                self.sender = None;
            }
            Ok(())
        });
        if let Err(error) = taken {
            log::warn!("The replay cannot jump to record {record}: {error:#}");
        }
    }

    fn finish(mut self) -> MinuteStore {
        drop(self.sender.take());
        self.worker
            .take()
            .and_then(|worker| worker.join().ok())
            .unwrap_or_default()
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl ReplayLog {
    /// Write a finished recording with its map and the minutes taken while it
    /// was played. The file appears complete or not at all, and never
    /// replaces another.
    pub fn write_match(
        &self,
        map: &[u8],
        minutes: Option<LiveMinutes>,
        output: &Path,
    ) -> Result<()> {
        ensure!(matches(output), "a packed recording is a .vrep file");
        let minutes = minutes.map(LiveMinutes::finish).unwrap_or_default();
        self.write_archive(map, minutes, output, false).map(drop)
    }

    fn write_archive(
        &self,
        map: &[u8],
        mut store: MinuteStore,
        output: &Path,
        require_all: bool,
    ) -> Result<usize> {
        self.check_packs(map)?;
        let startup = self.packable_startup()?;
        let interval = self.minute_records().context("invalid tick rate")?;
        let records = self.ticks.len();
        ensure!(
            records > 0 && (records - 1) / interval <= MAX_MINUTES,
            "recording too long"
        );
        drop(std::mem::take(&mut store.first));
        let mut writer = JournalWriter {
            encoder: zstd::stream::write::Encoder::new(Vec::new(), COMPRESSION)?,
            raw: 0,
        };
        self.write_json(&mut writer)?;
        let mut data = writer.encoder.finish()?;
        let journal = Part::compressed(&data, writer.raw);
        let map = Part::append(&mut data, map, &[], MAX_MAP)?;
        // Live recordings may omit checkpoints to make room for the index.
        // A conversion needs every checkpoint, so use the actual directory
        // length in the final size check before publishing.
        let budget = if require_all {
            MAX_FILE
        } else {
            MAX_FILE.saturating_sub(PREFIX + MAX_INDEX + data.len())
        };
        let mut minutes = Vec::new();
        minutes.resize_with((records - 1) / interval, || None);
        let count = store.stored.len();
        let size = store.index(interval, &mut minutes, budget);
        let stored = minutes.iter().flatten().count();
        ensure!(!require_all || count == stored, "incomplete recording");
        let header = serde_json::to_vec(&Directory {
            map_name: startup.map_name().to_owned(),
            version: self.header.version,
            mode: startup.recorded_game_mode(),
            metadata: self.metadata.clone(),
            layout: crate::sim::snapshot::snapshot_layout(),
            records,
            interval,
            journal,
            map,
            minutes,
        })?;
        ensure!(
            header.len() <= MAX_INDEX && data.len() + size + header.len() + PREFIX <= MAX_FILE,
            "recording too large"
        );
        let dir = output.parent().unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(SIGNATURE)?;
        file.write_all(&u32::try_from(header.len())?.to_le_bytes())?;
        file.write_all(&sha256_bytes(&header))?;
        file.write_all(&header)?;
        file.write_all(&data)?;
        drop(data);
        if size != 0 {
            let mut spool = store.spool.context("missing replay minutes")?;
            spool.rewind()?;
            let copied = std::io::copy(&mut spool.take(size as u64), &mut file)?;
            ensure!(copied == size as u64, "incomplete replay minutes");
        }
        file_system::sync_file(file.as_file())?;
        let stage = file.into_temp_path();
        file_system::persist_noclobber(&stage, output)?;
        Ok(stored)
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl ReplayPlayback {
    /// Play a freshly prepared recording to its end and write it with its map
    /// and one restorable world a minute. The file appears only after every
    /// recorded hash and the final score matched, and never replaces another.
    pub fn write_indexed_replay(
        &mut self,
        runtime: &mut SimRuntime,
        map: &[u8],
        output: &Path,
    ) -> Result<usize> {
        ensure!(
            self.position() == 0 && self.can_advance() && matches(output),
            "packing requires a fresh playback and a .vrep destination"
        );
        let log = self.replay.clone();
        log.packable_startup()?;
        let interval = log.minute_records().context("invalid tick rate")?;
        let mut minutes = MinuteStore::default();
        while self.can_advance() {
            self.advance(runtime, &mut FrameEffects::empty())?
                .context("early end of recording")?;
            let record = self.position();
            if self.is_finished() || !record.is_multiple_of(interval) {
                continue;
            }
            let entry = &log.ticks[record - 1];
            let state_hash = runtime.simulation.state_hash();
            let (world, extras) = runtime.simulation.replay_payload()?;
            let bytes = pack_boundary(&world, &extras, &self.network.checksum)?;
            // A minute that does not restore must not be published.
            let (world, extras, _) = split_boundary(&bytes)?;
            runtime
                .restore_replay_payload(world, extras, entry.tick, state_hash)
                .with_context(|| format!("tick {} cannot be restored", entry.tick))?;
            minutes.add(record, state_hash, bytes)?;
        }
        self.verification(runtime)?;
        log.write_archive(map, minutes, output, true)
    }
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests {
    use super::*;

    #[test]
    fn replay_minutes_spool_only_complete_blocks_and_keep_the_first_dictionary() {
        let mut store = MinuteStore::default();
        let first = vec![5; 1024];
        store.add(60, 1, first.clone()).unwrap();
        store.add(180, 2, vec![6; 1024]).unwrap();
        store.add(240, 3, vec![7; 1024]).unwrap();
        let budget = store.bytes - 1;
        let mut slots = [None, None, None, None];
        let size = store.index(60, &mut slots, budget);
        assert!(size <= budget);
        assert!(slots[1].is_none() && slots[3].is_none());
        let mut file = store.spool.unwrap();
        let mut offset = 0;
        for (i, dictionary, expected) in [(0, &[][..], 5), (2, first.as_slice(), 6)] {
            let part = &mut slots[i].as_mut().unwrap().world;
            part.locate(&mut offset, MAX_POINT, size as u64).unwrap();
            assert_eq!(
                part.read(&mut file, dictionary).unwrap(),
                vec![expected; 1024]
            );
        }
        assert_eq!(offset, size as u64);
    }

    #[test]
    fn journal_refuses_overflow_before_writing_it() {
        let mut writer = JournalWriter {
            encoder: Vec::new(),
            raw: MAX_JOURNAL - 1,
        };
        writer.write_all(b"a").unwrap();
        assert!(writer.write_all(b"b").is_err());
        assert_eq!(writer.encoder, b"a");
    }

    #[test]
    fn replay_directory_rejects_truncation_tampering_and_false_minute_counts() {
        let mut body = Vec::new();
        let mut index = Directory {
            map_name: "islands.map".to_owned(),
            version: 9,
            mode: ScenarioGameMode::Skirmish,
            metadata: None,
            layout: crate::sim::snapshot::snapshot_layout(),
            records: 901,
            interval: 900,
            journal: Part::append(&mut body, b"journal", &[], MAX_JOURNAL).unwrap(),
            map: Part::append(&mut body, b"map", &[], MAX_MAP).unwrap(),
            minutes: vec![Some(Minute {
                state_hash: 7,
                world: Part::append(&mut body, b"point", &[], MAX_POINT).unwrap(),
            })],
        };
        let encode = |header: &[u8]| {
            let mut bytes = SIGNATURE.to_vec();
            bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&sha256_bytes(header));
            bytes.extend_from_slice(header);
            bytes.extend_from_slice(&body);
            bytes
        };
        let valid = |bytes: &[u8]| {
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(bytes).unwrap();
            file.rewind().unwrap();
            Directory::read(&mut file).is_ok()
        };
        let unnamed = serde_json::to_vec(&index).unwrap();
        assert!(!String::from_utf8_lossy(&unnamed).contains("metadata"));
        assert!(valid(&encode(&unnamed)));
        index.metadata = Some(ReplayMetadata::current());
        let mut file = encode(&serde_json::to_vec(&index).unwrap());
        assert!(valid(&file));
        for length in [0, 7, PREFIX - 1, PREFIX, file.len() - 1] {
            assert!(!valid(&file[..length]));
        }
        file[PREFIX] ^= 1;
        assert!(!valid(&file));
        assert!(!valid(&encode(b"{")));
        index.records = 900;
        assert!(!valid(&encode(&serde_json::to_vec(&index).unwrap())));
        index.records = 901;
        index.minutes[0].as_mut().unwrap().world.raw = MAX_POINT + 1;
        assert!(!valid(&encode(&serde_json::to_vec(&index).unwrap())));
    }

    #[test]
    fn map_names_stay_inside_the_scratch_folder() {
        for (name, file) in [
            ("05 群岛.map", "05 群岛.map"),
            ("spawnmap.ini", "spawnmap.ini"),
            (r"Maps\Standard\delta.map", "delta.map"),
            ("maps/custom/delta.yrm", "delta.yrm"),
        ] {
            assert!(check_name(name).is_ok(), "{name}");
            assert_eq!(scratch_name(name), file);
        }
        for name in [
            "../leak.map",
            r"x\..\bad.map",
            r"\\host\share\bad.map",
            "/etc/bad.map",
            "rulesmd.ini",
            "xx:yy.map",
            ".",
            ".map",
            "nul.map",
            "a.dll",
        ] {
            assert!(check_name(name).is_err(), "{name}");
        }
    }

    #[test]
    fn a_large_minute_still_finds_the_first_one() {
        // Two worlds of 20 MB that differ in one byte, with nothing in
        // either that repeats.
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut first = Vec::with_capacity(20 << 20);
        while first.len() < 20 << 20 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            first.extend_from_slice(&state.to_le_bytes());
        }
        let mut second = first.clone();
        second[7] ^= 1;
        let mut out = Vec::new();
        let mut part = Part::append(&mut out, &second, &first, MAX_POINT).unwrap();
        assert!(out.len() < 1 << 20, "{} bytes", out.len());
        part.locate(&mut 0, MAX_POINT, out.len() as u64).unwrap();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&out).unwrap();
        assert!(part.read(&mut file, &first).unwrap() == second);
    }

    #[test]
    fn damaged_block_does_not_change_other_independent_boundaries() {
        let first = vec![5u8; 2048];
        let second = vec![6u8; 1888];
        let mut out = vec![];
        let mut a = Part::append(&mut out, &first, &[], MAX_POINT).unwrap();
        let mut b = Part::append(&mut out, &second, &first, MAX_POINT).unwrap();
        let mut off = 0;
        let end = out.len() as u64;
        a.locate(&mut off, MAX_POINT, end).unwrap();
        b.locate(&mut off, MAX_POINT, end).unwrap();
        assert_eq!(off, end);
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&out).unwrap();
        assert_eq!(b.read(&mut file, &first).unwrap(), second);
        file.seek(SeekFrom::Start(b.offset)).unwrap();
        file.write_all(&[out[b.offset as usize] ^ 1]).unwrap();
        assert!(b.read(&mut file, &first).is_err());
        assert_eq!(a.read(&mut file, &[]).unwrap(), first);
        b.raw = usize::MAX;
        assert!(b.locate(&mut off, MAX_POINT, end).is_err());
    }

    #[test]
    fn reject_malformed_boundary_before_deserializing_the_world() {
        assert!(split_boundary(&[0; 5]).is_err());
        let mut bytes = vec![0u8; CHECKSUM_HISTORY_LEN * 4 + 15];
        assert!(split_boundary(&bytes).is_err());
        bytes[0] = 1;
        assert!(split_boundary(&bytes).is_ok());
        bytes[CHECKSUM_HISTORY_LEN * 4 + 4] = 2;
        assert!(split_boundary(&bytes).is_err());
        assert!(FrameChecksumState::from_replay_ring(&[0; 2], None).is_none());
    }
}
