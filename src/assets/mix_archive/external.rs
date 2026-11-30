//! The browser build's MIX archives in files the page keeps outside wasm
//! memory ([`ExternalFile`], the retail files in its origin private file
//! system). The desktop maps an archive and the system reads the pages a game
//! touches; here the archive's header and index are read when it opens, and
//! each entry the first time it is asked for, then kept for the archive's
//! life so borrowed `&[u8]` lookups stay valid. A nested archive is a range
//! of the same file and opens the same way.
//!
//! Kept entries are what this design costs in wasm memory, which never
//! shrinks, so [`read_stats`] counts them (and the entries read for one
//! caller alone) for the memory stage log (`util::memory_stage`), and
//! [`take_kept_since`] tells which ones each stage kept.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::{
    FLAG_ENCRYPTED, INDEX_ENTRY_SIZE, INDEX_HEADER_SIZE, MixArchive, MixBytes, MixData, MixEntry,
    NEW_FORMAT_HEADER_SIZE, SharedBytes,
};
use crate::assets::error::AssetError;
use crate::assets::mix_crypto::{self, BLOWFISH_BLOCK_SIZE, RSA_KEY_BLOCK_SIZE};
use crate::util::file_system::memory::ExternalFile;
use crate::util::read_helpers::read_u16_le;

pub(super) struct ExternalMix {
    file: ExternalFile,
    /// Each index entry's bytes, in the index's sorted order. `None` once a
    /// read failed: logged once, it then reads as a missing entry.
    entries: Box<[OnceLock<Option<Arc<[u8]>>>]>,
}

/// Entries kept now by every open external archive, and their bytes.
static KEPT_ENTRIES: AtomicUsize = AtomicUsize::new(0);
static KEPT_BYTES: AtomicUsize = AtomicUsize::new(0);
/// Entries read for one caller alone (shares not kept) so far, and their
/// bytes: these leave memory with their caller.
static SHARED_READS: AtomicUsize = AtomicUsize::new(0);
static SHARED_BYTES: AtomicUsize = AtomicUsize::new(0);

/// What the external archives have read, for the memory stage log.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReadStats {
    /// Entries kept for borrowed lookups by the archives open now.
    pub kept_entries: usize,
    pub kept_bytes: usize,
    /// Entries read for a share alone since the page opened.
    pub shared_reads: usize,
    pub shared_bytes: usize,
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn read_stats() -> ReadStats {
    ReadStats {
        kept_entries: KEPT_ENTRIES.load(Ordering::Relaxed),
        kept_bytes: KEPT_BYTES.load(Ordering::Relaxed),
        shared_reads: SHARED_READS.load(Ordering::Relaxed),
        shared_bytes: SHARED_BYTES.load(Ordering::Relaxed),
    }
}

/// Each entry kept since the memory stage log last took them
/// ([`take_kept_since`]): its name as [`note_lookup`] gave it (else its id
/// and file) and its bytes.
static KEPT_SINCE: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());

/// A kept entry this large is logged as it is read: one file that size kept
/// for the page's life is worth naming on its own.
const LARGE_KEPT_ENTRY: usize = 1 << 20;

std::thread_local! {
    /// The asset name this thread looked up last (`AssetManager`'s lookups),
    /// to name the entry a borrowed read of it then keeps. An entry whose id
    /// is not that name's hash was read some other way and goes by its id.
    static LAST_LOOKUP: std::cell::RefCell<String> = const {
        std::cell::RefCell::new(String::new())
    };
}

/// Remember `name` as the asset this thread looks up now, for naming what
/// the read that follows keeps. Reuses one buffer: lookups are many.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn note_lookup(name: &str) {
    LAST_LOOKUP.with_borrow_mut(|last| {
        last.clear();
        last.push_str(name);
    });
}

/// The entries kept since the last call, for one memory stage.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeptSince {
    pub entries: usize,
    pub bytes: usize,
    /// The largest, largest first: name and bytes.
    pub largest: Vec<(String, usize)>,
    /// By file extension (lower case; `?` for an entry known by its id
    /// alone), most bytes first: extension, entries and bytes.
    pub by_extension: Vec<(String, usize, usize)>,
}

/// What the archives kept since the last call, its `largest` the `top`
/// largest entries, and forget them.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn take_kept_since(top: usize) -> KeptSince {
    let mut kept = std::mem::take(&mut *KEPT_SINCE.lock().unwrap_or_else(|p| p.into_inner()));
    let mut since = KeptSince {
        entries: kept.len(),
        bytes: kept.iter().map(|(_, bytes)| bytes).sum(),
        ..KeptSince::default()
    };
    let mut by_extension = std::collections::HashMap::<String, (usize, usize)>::new();
    for (name, bytes) in &kept {
        let extension = match name.rsplit_once('.') {
            Some((_, extension)) if !name.starts_with("entry ") => extension.to_ascii_lowercase(),
            _ => "?".to_owned(),
        };
        let total = by_extension.entry(extension).or_default();
        total.0 += 1;
        total.1 += bytes;
    }
    since.by_extension = by_extension
        .into_iter()
        .map(|(extension, (entries, bytes))| (extension, entries, bytes))
        .collect();
    since
        .by_extension
        .sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    kept.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    kept.truncate(top);
    since.largest = kept;
    since
}

/// Note `bytes` of `entry` of `archive` as kept now, by the name the last
/// lookup gave when it is that entry's, and log it when it is large.
fn note_kept(archive: &MixArchive, entry: &MixEntry, bytes: usize) {
    let name = LAST_LOOKUP
        .with_borrow(|last| {
            (!last.is_empty() && crate::assets::mix_hash::mix_hash(last) == entry.id)
                .then(|| last.clone())
        })
        .unwrap_or_else(|| {
            format!(
                "entry {:08X} of {}",
                entry.id as u32,
                archive
                    .container_path
                    .as_deref()
                    .and_then(|path| path.file_name())
                    .map_or_else(|| "an archive".into(), |file| file.to_string_lossy())
            )
        });
    if bytes >= LARGE_KEPT_ENTRY {
        log::info!(
            "Archive keeps {name} ({:.1} MiB) for borrowed lookups",
            bytes as f64 / f64::from(1 << 20)
        );
    }
    KEPT_SINCE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push((name, bytes));
}

impl Drop for ExternalMix {
    /// The kept entries leave memory with the archive (a theater's archives
    /// when the next match plays another theater).
    fn drop(&mut self) {
        let (count, bytes) = self
            .entries
            .iter()
            .filter_map(|slot| slot.get()?.as_ref())
            .fold((0, 0), |(count, bytes), kept| {
                (count + 1, bytes + kept.len())
            });
        KEPT_ENTRIES.fetch_sub(count, Ordering::Relaxed);
        KEPT_BYTES.fetch_sub(bytes, Ordering::Relaxed);
    }
}

impl MixArchive {
    /// Open the archive `len` bytes long at `start` of `file`, reading its
    /// header and index only. The same parsers as for bytes in memory read
    /// that prefix, so both find the same entries.
    pub(super) fn from_external(
        file: ExternalFile,
        start: usize,
        len: usize,
    ) -> Result<Self, AssetError> {
        let header = read(file, start, index_end(file, start, len)?)?;
        let parsed = Self::from_data(MixData::from_owned(header))?;
        let entries = parsed.entries.iter().map(|_| OnceLock::new()).collect();
        Ok(Self {
            data: MixData {
                bytes: MixBytes::External(Arc::new(ExternalMix { file, entries })),
                start,
                len,
            },
            ..parsed
        })
    }

    /// [`Self::get_by_id`]'s bytes, read the first time and kept.
    pub(super) fn external_entry<'a>(
        &self,
        external: &'a ExternalMix,
        entry: &MixEntry,
    ) -> Option<&'a [u8]> {
        let slot = external.entries.get(self.entries.element_offset(entry)?)?;
        slot.get_or_init(|| {
            let bytes = self.read_external_entry(external, entry);
            if let Some(kept) = &bytes {
                KEPT_ENTRIES.fetch_add(1, Ordering::Relaxed);
                KEPT_BYTES.fetch_add(kept.len(), Ordering::Relaxed);
                note_kept(self, entry, kept.len());
            }
            bytes
        })
        .as_deref()
    }

    /// [`Self::get_shared_by_id`]'s bytes: the kept ones when read already,
    /// else read for this caller alone, so a theme song or a movie, which a
    /// player streams from its own share, leaves memory once it has played.
    pub(super) fn external_shared(
        &self,
        external: &ExternalMix,
        entry: &MixEntry,
    ) -> Option<Arc<[u8]>> {
        let slot = external.entries.get(self.entries.element_offset(entry)?)?;
        if let Some(kept) = slot.get() {
            return kept.clone();
        }
        let bytes = self.read_external_entry(external, entry);
        match &bytes {
            Some(read) => {
                SHARED_READS.fetch_add(1, Ordering::Relaxed);
                SHARED_BYTES.fetch_add(read.len(), Ordering::Relaxed);
            }
            // A failure is logged once, as for a borrowed lookup.
            None => {
                let _ = slot.set(None);
            }
        }
        bytes
    }

    /// The nested archive at `view`, a range of the same file.
    pub(super) fn external_nested(
        external: &ExternalMix,
        view: &MixData,
    ) -> Result<Self, AssetError> {
        Self::from_external(external.file, view.start, view.len)
    }

    fn read_external_entry(&self, external: &ExternalMix, entry: &MixEntry) -> Option<Arc<[u8]>> {
        // The same bounds as the bytes in memory have: past the archive's
        // end is no entry.
        let view = self.entry_view(entry)?;
        match external.file.read_shared(view.start as u64, view.len) {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                log::warn!(
                    "Cannot read entry {:08X} of {}: {error}",
                    entry.id as u32,
                    self.container_path
                        .as_deref()
                        .map_or_else(|| "an archive".into(), |path| path.display().to_string())
                );
                None
            }
        }
    }
}

/// A file to read again each time a reader asks, keeping nothing between:
/// where an entry an external archive has not kept lies in its file, else a
/// share of the storage that already holds the bytes (a kept entry, an
/// archive in memory, a loose file's snapshot). A declared model decoded
/// only when first drawn reads its file through one
/// (`rules::voxel_asset_catalog::lazy_model`).
#[derive(Clone)]
pub struct Reread(MixData);

impl From<Arc<[u8]>> for Reread {
    fn from(bytes: Arc<[u8]>) -> Self {
        Self(SharedBytes::from(bytes).0)
    }
}

impl Reread {
    /// The file's bytes: the share, or read from the page's file for this
    /// caller alone, as a share of an unread entry is. None when that read
    /// fails (logged).
    pub fn read(&self) -> Option<SharedBytes> {
        let MixBytes::External(external) = &self.0.bytes else {
            return Some(SharedBytes(self.0.clone()));
        };
        match external.file.read_shared(self.0.start as u64, self.0.len) {
            Ok(bytes) => {
                SHARED_READS.fetch_add(1, Ordering::Relaxed);
                SHARED_BYTES.fetch_add(bytes.len(), Ordering::Relaxed);
                Some(SharedBytes::from(bytes))
            }
            Err(error) => {
                log::warn!(
                    "Cannot read {} bytes at {} of an archive again: {error}",
                    self.0.len,
                    self.0.start
                );
                None
            }
        }
    }
}

impl Reread {
    /// The file's length in bytes.
    pub fn len(&self) -> usize {
        self.0.len
    }

    /// Whether the file is empty.
    pub fn is_empty(&self) -> bool {
        self.0.len == 0
    }

    /// `len` bytes of the file from `start`, read for this caller alone as
    /// [`Self::read`] reads the whole file (one sample of an audio bag),
    /// else a share of the storage that holds them. None past the file's
    /// end, or when the read fails (logged).
    pub fn read_range(&self, start: usize, len: usize) -> Option<SharedBytes> {
        let end = start.checked_add(len).filter(|&end| end <= self.0.len)?;
        let MixBytes::External(external) = &self.0.bytes else {
            return self.0.subrange(start, end).map(SharedBytes);
        };
        let at = self.0.start.checked_add(start)?;
        match external.file.read_shared(at as u64, len) {
            Ok(bytes) => {
                SHARED_READS.fetch_add(1, Ordering::Relaxed);
                SHARED_BYTES.fetch_add(bytes.len(), Ordering::Relaxed);
                Some(SharedBytes::from(bytes))
            }
            Err(error) => {
                log::warn!("Cannot read {len} bytes at {at} of an archive: {error}");
                None
            }
        }
    }

    /// Hand the whole file to `each` a piece at a time, without holding it
    /// whole when it is not in memory (a digest of an audio bag). False when
    /// a read fails (logged); `each` has then seen only a part.
    pub fn read_chunks(&self, mut each: impl FnMut(&[u8])) -> bool {
        const PIECE: usize = 1 << 20;
        let MixBytes::External(external) = &self.0.bytes else {
            each(self.0.as_slice());
            return true;
        };
        let mut piece = vec![0; PIECE.min(self.0.len)];
        let mut offset = 0;
        while offset < self.0.len {
            let piece = &mut piece[..PIECE.min(self.0.len - offset)];
            let at = self.0.start + offset;
            if let Err(error) = external.file.read_at(at as u64, piece) {
                log::warn!(
                    "Cannot read {} bytes at {at} of an archive: {error}",
                    piece.len()
                );
                return false;
            }
            each(piece);
            offset += piece.len();
        }
        true
    }
}

impl MixArchive {
    /// [`Self::get_shared_by_id`]'s file as a [`Reread`], reading nothing
    /// now: the kept bytes of an entry read already, else where it lies.
    /// None for no entry, or one whose read failed before.
    pub fn get_reread_by_id(&self, id: i32) -> Option<Reread> {
        let entry = self.entry_by_id(id)?;
        if let MixBytes::External(external) = &self.data.bytes {
            match external
                .entries
                .get(self.entries.element_offset(entry)?)?
                .get()
            {
                Some(Some(kept)) => return Some(Reread::from(kept.clone())),
                Some(None) => return None,
                None => {}
            }
        }
        self.entry_view(entry).map(Reread)
    }
}

fn read(file: ExternalFile, start: usize, len: usize) -> Result<Vec<u8>, AssetError> {
    let mut bytes = vec![0; len];
    file.read_at(start as u64, &mut bytes)?;
    Ok(bytes)
}

/// How many bytes from the archive's start its header and index take, as
/// the parsers read them: the whole archive when it is shorter, so they
/// refuse it as they refuse the same bytes in memory.
fn index_end(file: ExternalFile, start: usize, len: usize) -> Result<usize, AssetError> {
    const ENCRYPTED_START: usize = NEW_FORMAT_HEADER_SIZE + RSA_KEY_BLOCK_SIZE;
    let peek = read(
        file,
        start,
        (ENCRYPTED_START + BLOWFISH_BLOCK_SIZE).min(len),
    )?;
    let (Some(first_word), Some(flags)) = (read_u16_le(&peek, 0), read_u16_le(&peek, 2)) else {
        return Ok(peek.len());
    };
    let end = if first_word != 0 {
        // Old-header layout: the first word is the file count.
        INDEX_HEADER_SIZE + usize::from(first_word) * INDEX_ENTRY_SIZE
    } else if flags & FLAG_ENCRYPTED == 0 {
        let Some(count) = read_u16_le(&peek, NEW_FORMAT_HEADER_SIZE) else {
            return Ok(peek.len());
        };
        NEW_FORMAT_HEADER_SIZE + INDEX_HEADER_SIZE + usize::from(count) * INDEX_ENTRY_SIZE
    } else {
        // The count is in the first encrypted block; the index fills whole
        // blocks after the RSA key block.
        let (Some(key_block), Some(first_block)) = (
            peek.get(NEW_FORMAT_HEADER_SIZE..ENCRYPTED_START),
            peek.get(ENCRYPTED_START..)
                .and_then(|rest| rest.first_chunk::<BLOWFISH_BLOCK_SIZE>()),
        ) else {
            return Ok(peek.len());
        };
        let key = mix_crypto::extract_blowfish_key(key_block)?;
        let mut block = *first_block;
        mix_crypto::blowfish_decrypt_ecb(&key, &mut block)?;
        let count = usize::from(u16::from_le_bytes([block[0], block[1]]));
        ENCRYPTED_START
            + (INDEX_HEADER_SIZE + count * INDEX_ENTRY_SIZE).next_multiple_of(BLOWFISH_BLOCK_SIZE)
    };
    Ok(end.min(len))
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;
    use crate::util::file_system::memory::fake;

    /// An unencrypted new-format archive of `files`, in order.
    fn archive(files: &[(i32, &[u8])]) -> Vec<u8> {
        let body: Vec<u8> = files
            .iter()
            .flat_map(|(_, bytes)| bytes.iter().copied())
            .collect();
        let mut out = vec![0, 0, 0, 0];
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        let mut offset = 0u32;
        for (id, bytes) in files {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            offset += bytes.len() as u32;
        }
        out.extend_from_slice(&body);
        out
    }

    fn open(bytes: Vec<u8>) -> (ExternalFile, MixArchive) {
        let len = bytes.len();
        let file = fake::file(bytes);
        (file, MixArchive::from_external(file, 0, len).unwrap())
    }

    #[test]
    fn an_external_archive_reads_its_index_then_each_entry_once() {
        let big = vec![5u8; 4096];
        let bytes = archive(&[(9, b"rules"), (3, &big), (-4, b"x")]);
        let in_memory = MixArchive::from_bytes(bytes.clone()).unwrap();
        let (file, external) = open(bytes);
        // `index_end`'s peek (wide enough for an encrypted header), then the
        // 4-byte marker, the index header and three entries.
        let peek = NEW_FORMAT_HEADER_SIZE + RSA_KEY_BLOCK_SIZE + BLOWFISH_BLOCK_SIZE;
        let header = peek + 4 + 6 + 3 * 12;
        assert_eq!(fake::bytes_read(file), header);
        assert_eq!(external.entry_count(), 3);
        assert_eq!(external.byte_len(), in_memory.byte_len());
        for id in [9, 3, -4, 7] {
            assert_eq!(external.get_by_id(id), in_memory.get_by_id(id));
        }
        let read = fake::bytes_read(file);
        assert_eq!(read, header + 5 + 4096 + 1);
        // Kept: a second lookup and a share of a kept entry read nothing.
        assert_eq!(external.get_by_id(3), Some(big.as_slice()));
        assert_eq!(
            external.get_shared_by_id(9).as_deref(),
            Some(b"rules".as_slice())
        );
        // Clones share what was read.
        assert_eq!(external.clone().get_by_id(-4), Some(b"x".as_slice()));
        assert_eq!(fake::bytes_read(file), read);
    }

    #[test]
    fn a_share_of_an_unread_entry_is_not_kept() {
        let (file, external) = open(archive(&[(1, b"theme song")]));
        let header = fake::bytes_read(file);
        for _ in 0..2 {
            assert_eq!(
                external.get_shared_by_id(1).as_deref(),
                Some(b"theme song".as_slice())
            );
        }
        assert_eq!(fake::bytes_read(file), header + 2 * 10);
    }

    #[test]
    fn a_nested_archive_of_an_external_one_is_read_where_it_lies() {
        let inner = archive(&[(11, b"inner")]);
        let outer = archive(&[(1, b"before"), (2, &inner)]);
        let (file, external) = open(outer.clone());
        let nested = external.nested_archive_by_id(2).unwrap().unwrap();
        let header = fake::bytes_read(file);
        assert_eq!(nested.get_by_id(11), Some(b"inner".as_slice()));
        assert_eq!(fake::bytes_read(file), header + 5);
        let in_memory = MixArchive::from_bytes(outer).unwrap();
        let in_memory = in_memory.nested_archive_by_id(2).unwrap().unwrap();
        assert_eq!(nested.byte_len(), in_memory.byte_len());
        assert!(external.nested_archive_by_id(3).unwrap().is_none());
    }

    #[test]
    fn an_encrypted_external_index_opens_as_in_memory() {
        // The one-entry archive of `encrypted_index_discards_each_rsa_blocks_high_byte`.
        let mut bytes = vec![0, 0, 2, 0];
        let mut key_block = [0; 80];
        key_block[0] = 2;
        key_block[40] = 1;
        bytes.extend_from_slice(&key_block);
        bytes.extend_from_slice(&[
            0x21, 0x20, 0xf1, 0x93, 0x17, 0x54, 0x51, 0xba, 0x43, 0x5f, 0xd8, 0x94, 0xf8, 0xc5,
            0x33, 0xbc, 0xbe, 0x16, 0x3b, 0x8b, 0x09, 0x96, 0x1f, 0x21,
        ]);
        bytes.extend_from_slice(b"ok");
        let (_, external) = open(bytes);
        assert_eq!(external.get_by_id(42), Some(b"ok".as_slice()));
    }

    #[test]
    fn an_old_header_or_short_external_archive_parses_as_in_memory() {
        // Old-header layout: count 1, body 2, one entry.
        let mut old = vec![1, 0, 2, 0, 0, 0];
        old.extend_from_slice(&5i32.to_le_bytes());
        old.extend_from_slice(&0u32.to_le_bytes());
        old.extend_from_slice(&2u32.to_le_bytes());
        old.extend_from_slice(b"hi");
        let (_, external) = open(old);
        assert_eq!(external.get_by_id(5), Some(b"hi".as_slice()));
        // An index that runs past the file is refused, as in memory.
        let short = vec![0, 0, 0, 0, 9, 0, 0, 0, 0, 0];
        assert!(MixArchive::from_bytes(short.clone()).is_err());
        let file = fake::file(short);
        assert!(MixArchive::from_external(file, 0, 10).is_err());
    }

    #[test]
    fn kept_entries_are_counted_until_their_archive_goes() {
        // Other tests run beside this one and count their own few bytes, so
        // a 1 MiB entry is told apart by a margin.
        const BIG: usize = 1 << 20;
        const MARGIN: usize = 64 << 10;
        let near = |value: usize, expected: usize| value.abs_diff(expected) < MARGIN;
        let before = read_stats();
        let (_, external) = open(archive(&[(1, &vec![7u8; BIG]), (2, &vec![8u8; BIG])]));
        assert_eq!(external.get_by_id(1).map(<[u8]>::len), Some(BIG));
        let kept = read_stats();
        assert!(near(kept.kept_bytes, before.kept_bytes + BIG));
        // A share of an unread entry is counted as read, not kept.
        assert_eq!(
            external.get_shared_by_id(2).map(|bytes| bytes.len()),
            Some(BIG)
        );
        let shared = read_stats();
        assert!(near(shared.kept_bytes, before.kept_bytes + BIG));
        assert!(shared.shared_bytes >= before.shared_bytes + BIG);
        drop(external);
        assert!(near(read_stats().kept_bytes, before.kept_bytes));
    }

    #[test]
    fn kept_entries_are_named_by_the_lookup_that_read_them() {
        // The only test that takes the list: others only add to it.
        let named = crate::assets::mix_hash::mix_hash("KEPT_NAMED.SHP");
        // The index is sorted by signed id, as the lookup searches it.
        let mut files = [(named, &b"named"[..]), (7, &b"by its id"[..])];
        files.sort_by_key(|&(id, _)| id);
        let (_, external) = open(archive(&files));
        note_lookup("KEPT_NAMED.SHP");
        assert!(external.get_by_id(named).is_some());
        // The last lookup named another file: this one goes by its id.
        assert!(external.get_by_id(7).is_some());
        // A share is not kept, so it is not listed.
        note_lookup("KEPT_NAMED.SHP");
        assert!(external.get_shared_by_id(named).is_some());
        let since = take_kept_since(usize::MAX);
        assert!(since.largest.contains(&("KEPT_NAMED.SHP".to_owned(), 5)));
        assert!(
            since
                .largest
                .contains(&("entry 00000007 of an archive".to_owned(), 9))
        );
        assert!(
            since
                .by_extension
                .iter()
                .any(|(extension, ..)| extension == "shp")
        );
        assert!(
            since
                .by_extension
                .iter()
                .any(|(extension, ..)| extension == "?")
        );
        assert!(since.entries >= 2 && since.bytes >= 14);
        // Taken once: the next stage starts empty of these.
        let next = take_kept_since(usize::MAX);
        assert!(
            !next
                .largest
                .iter()
                .any(|(name, _)| name == "KEPT_NAMED.SHP")
        );
    }

    #[test]
    fn a_share_read_alone_becomes_one_arc_without_a_copy() {
        let (_, external) = open(archive(&[(1, b"alone"), (2, b"kept")]));
        let shared = external.get_shared_by_id(1).unwrap();
        let pointer = shared.as_ptr();
        let arc = shared.into_arc();
        assert_eq!(&arc[..], b"alone");
        assert_eq!(arc.as_ptr(), pointer);
        // A kept entry's share is the kept allocation itself.
        let kept = external.get_by_id(2).unwrap().as_ptr();
        assert_eq!(
            external.get_shared_by_id(2).unwrap().into_arc().as_ptr(),
            kept
        );
        // A view into an archive in memory is copied out.
        let in_memory = MixArchive::from_bytes(archive(&[(3, b"view")])).unwrap();
        assert_eq!(
            &in_memory.get_shared_by_id(3).unwrap().into_arc()[..],
            b"view"
        );
    }

    #[test]
    fn a_reread_of_an_unread_entry_keeps_nothing_and_reads_it_each_time() {
        let (file, external) = open(archive(&[(1, b"model"), (2, b"kept")]));
        let header = fake::bytes_read(file);
        let reread = external.get_reread_by_id(1).unwrap();
        assert_eq!(fake::bytes_read(file), header, "nothing read when made");
        for _ in 0..2 {
            assert_eq!(reread.read().as_deref(), Some(b"model".as_slice()));
        }
        assert_eq!(fake::bytes_read(file), header + 2 * 5);
        // A kept entry's reread shares the kept bytes and reads nothing.
        let kept = external.get_by_id(2).unwrap().as_ptr();
        let read = fake::bytes_read(file);
        assert_eq!(
            external
                .get_reread_by_id(2)
                .unwrap()
                .read()
                .unwrap()
                .as_ptr(),
            kept
        );
        assert_eq!(fake::bytes_read(file), read);
        assert!(external.get_reread_by_id(3).is_none());
    }

    #[test]
    fn a_reread_reads_a_range_or_its_pieces_without_keeping_them() {
        let big: Vec<u8> = (0..(3 << 20) / 2).map(|i| (i % 251) as u8).collect();
        let (file, external) = open(archive(&[(1, b"before"), (2, &big), (3, b"kept")]));
        let reread = external.get_reread_by_id(2).unwrap();
        assert_eq!(reread.len(), big.len());
        let header = fake::bytes_read(file);
        // A range reads those bytes alone, each time it is asked for.
        for _ in 0..2 {
            assert_eq!(reread.read_range(7, 5).as_deref(), Some(&big[7..12]));
        }
        assert_eq!(fake::bytes_read(file), header + 2 * 5);
        assert_eq!(
            reread.read_range(big.len() - 1, 1).as_deref(),
            Some(&big[big.len() - 1..])
        );
        assert!(reread.read_range(big.len() - 1, 2).is_none());
        assert!(reread.read_range(usize::MAX, 2).is_none());
        // The pieces make up the whole file, read once, with nothing kept.
        let before = fake::bytes_read(file);
        let mut pieces = Vec::new();
        let mut whole = Vec::new();
        assert!(reread.read_chunks(|piece| {
            pieces.push(piece.len());
            whole.extend_from_slice(piece);
        }));
        assert_eq!(whole, big);
        assert_eq!(pieces, [1 << 20, big.len() - (1 << 20)]);
        assert_eq!(fake::bytes_read(file), before + big.len());
        // A kept entry's reread ranges over the kept bytes, reading nothing.
        let kept = external.get_by_id(3).unwrap().as_ptr();
        let read = fake::bytes_read(file);
        let reread = external.get_reread_by_id(3).unwrap();
        assert_eq!(
            reread.read_range(1, 2).unwrap().as_ptr(),
            kept.wrapping_add(1)
        );
        let mut whole = Vec::new();
        assert!(reread.read_chunks(|piece| whole.extend_from_slice(piece)));
        assert_eq!(whole, b"kept");
        assert_eq!(fake::bytes_read(file), read);
        // Bytes in memory share their storage.
        let in_memory = Reread::from(Arc::<[u8]>::from(&b"in memory"[..]));
        assert_eq!(
            in_memory.read_range(3, 6).as_deref(),
            Some(b"memory".as_slice())
        );
        // A failed read is no range and an unfinished walk.
        let reread = external.get_reread_by_id(1).unwrap();
        fake::break_file(file);
        assert!(reread.read_range(0, 2).is_none());
        assert!(!reread.read_chunks(|_| {}));
    }

    #[test]
    fn a_failed_entry_read_is_a_missing_entry() {
        let (file, external) = open(archive(&[(1, b"one"), (2, b"two")]));
        fake::break_file(file);
        assert_eq!(external.get_by_id(1), None);
        assert!(external.get_shared_by_id(2).is_none());
        assert!(external.contains_id(1));
    }
}
