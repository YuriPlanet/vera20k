//! MIX archives read an entry at a time from a file that is not in memory as
//! it stands: an encrypted archive ([`EncryptedFile`], decrypted as read, on
//! every platform), and in the browser build a file the page keeps outside
//! wasm memory ([`ExternalFile`], the retail files in its origin private file
//! system). The desktop maps a plain archive and the system reads the pages a
//! game touches; here the archive's header and index are read when it opens,
//! and each entry the first time it is asked for, then kept for the archive's
//! life so borrowed `&[u8]` lookups stay valid. A nested archive is a range of
//! the same file and opens the same way.

use std::io;
use std::sync::{Arc, OnceLock};

#[cfg(any(
    all(any(test, feature = "test-support"), feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
use super::SharedBytes;
use super::{
    FLAG_ENCRYPTED, INDEX_ENTRY_SIZE, INDEX_HEADER_SIZE, MixArchive, MixBytes, MixData, MixEntry,
    NEW_FORMAT_HEADER_SIZE,
};
use crate::assets::error::AssetError;
use crate::assets::mix_crypto::{self, BLOWFISH_BLOCK_SIZE, RSA_KEY_BLOCK_SIZE};
use crate::util::content_crypt::EncryptedFile;
#[cfg(any(
    all(any(test, feature = "test-support"), feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
use crate::util::file_system::memory::ExternalFile;
use crate::util::read_helpers::read_u16_le;

/// Where an archive read an entry at a time lies.
#[derive(Clone)]
pub(super) enum RangeFile {
    /// A file the browser page keeps (the retail archives).
    #[cfg(any(
        all(any(test, feature = "test-support"), feature = "wasm"),
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    Page(ExternalFile),
    /// An encrypted archive, decrypted as read.
    Decrypted(Arc<EncryptedFile>),
    /// A plain archive on Horizon (Switch), where `memmap2` is unavailable and
    /// eager `fs::read` would pull >1 GB of retail MIX archives into RAM at
    /// startup. Reads the header/index at open and each entry on first use.
    #[cfg(target_os = "horizon")]
    File(Arc<std::sync::Mutex<std::fs::File>>),
}

impl RangeFile {
    #[cfg_attr(
        not(any(
            all(any(test, feature = "test-support"), feature = "wasm"),
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
            target_os = "horizon"
        )),
        allow(dead_code, reason = "only the browser's Reread and Horizon RangeFile::File read into a caller's buffer")
    )]
    fn read_at(&self, offset: u64, into: &mut [u8]) -> io::Result<()> {
        match self {
            #[cfg(any(
                all(any(test, feature = "test-support"), feature = "wasm"),
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            ))]
            Self::Page(file) => file.read_at(offset, into),
            Self::Decrypted(file) => file.read_at(offset, into),
            #[cfg(target_os = "horizon")]
            Self::File(file) => {
                use std::io::{Read, Seek, SeekFrom};
                let mut guard = file
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.seek(SeekFrom::Start(offset))?;
                guard.read_exact(into)
            }
        }
    }

    fn read_vec(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        match self {
            #[cfg(any(
                all(any(test, feature = "test-support"), feature = "wasm"),
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            ))]
            Self::Page(file) => file.read_vec(offset, len),
            Self::Decrypted(file) => file.read_vec(offset, len),
            #[cfg(target_os = "horizon")]
            Self::File(_) => {
                let mut buf = vec![0u8; len];
                self.read_at(offset, &mut buf)?;
                Ok(buf)
            }
        }
    }

    /// `len` bytes from `offset` in storage of their own.
    fn read_shared(&self, offset: u64, len: usize) -> io::Result<Arc<[u8]>> {
        match self {
            #[cfg(any(
                all(any(test, feature = "test-support"), feature = "wasm"),
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            ))]
            Self::Page(file) => file.read_shared(offset, len),
            Self::Decrypted(file) => file.read_vec(offset, len).map(Arc::from),
            #[cfg(target_os = "horizon")]
            Self::File(_) => self.read_vec(offset, len).map(Arc::from),
        }
    }
}

impl ExternalMix {
    /// Whether this archive is decrypted as read.
    pub(super) fn is_decrypted(&self) -> bool {
        matches!(self.file, RangeFile::Decrypted(_))
    }
}

pub(super) struct ExternalMix {
    file: RangeFile,
    /// Each index entry's bytes, in the index's sorted order. `None` once a
    /// read failed: logged once, it then reads as a missing entry.
    entries: Box<[OnceLock<Option<Arc<[u8]>>>]>,
}

impl MixArchive {
    /// Open the archive `len` bytes long at `start` of `file`, reading its
    /// header and index only. The same parsers as for bytes in memory read
    /// that prefix, so both find the same entries.
    pub(super) fn from_external(
        file: RangeFile,
        start: usize,
        len: usize,
    ) -> Result<Self, AssetError> {
        let header = file.read_vec(start as u64, index_end(&file, start, len)?)?;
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
        slot.get_or_init(|| self.read_external_entry(external, entry))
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
        // A failure is logged once, as for a borrowed lookup.
        if bytes.is_none() {
            let _ = slot.set(None);
        }
        bytes
    }

    /// The nested archive at `view`, a range of the same file.
    pub(super) fn external_nested(
        external: &ExternalMix,
        view: &MixData,
    ) -> Result<Self, AssetError> {
        Self::from_external(external.file.clone(), view.start, view.len)
    }

    fn read_external_entry(&self, external: &ExternalMix, entry: &MixEntry) -> Option<Arc<[u8]>> {
        // The same bounds as the bytes in memory have: past the archive's
        // end is no entry.
        let view = self.entry_view(entry)?;
        external
            .file
            .read_shared(view.start as u64, view.len)
            .map_err(|error| {
                log::warn!(
                    "Cannot read entry {:08X} of {}: {error}",
                    entry.id as u32,
                    self.container_path
                        .as_deref()
                        .map_or_else(|| "an archive".into(), |path| path.display().to_string())
                )
            })
            .ok()
    }
}

#[cfg(any(
    all(any(test, feature = "test-support"), feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
/// A file to read again each time a reader asks, keeping nothing between:
/// where an entry an external archive has not kept lies in its file, else a
/// share of the storage that already holds the bytes (a kept entry, an
/// archive in memory, a loose file's snapshot). A declared model decoded
/// only when first drawn reads its file through one
/// (`rules::voxel_asset_catalog::lazy_model`).
#[derive(Clone)]
pub struct Reread(MixData);

#[cfg(any(
    all(any(test, feature = "test-support"), feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
impl From<Arc<[u8]>> for Reread {
    fn from(bytes: Arc<[u8]>) -> Self {
        Self(SharedBytes::from(bytes).0)
    }
}

#[cfg(any(
    all(any(test, feature = "test-support"), feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
impl Reread {
    /// The file's bytes, as [`Self::read_range`] reads a part: the share, or
    /// read from the page's file for this caller alone, as a share of an
    /// unread entry is. None when that read fails (logged).
    pub fn read(&self) -> Option<SharedBytes> {
        self.read_range(0, self.0.len)
    }

    /// The file's length in bytes.
    pub fn len(&self) -> usize {
        self.0.len
    }

    /// Whether the file is empty.
    pub fn is_empty(&self) -> bool {
        self.0.len == 0
    }

    /// `len` bytes of the file from `start` (one sample of an audio bag),
    /// read for this caller alone, else a share of the storage that holds
    /// them. None past the file's end, or when the read fails (logged).
    pub fn read_range(&self, start: usize, len: usize) -> Option<SharedBytes> {
        let end = start.checked_add(len).filter(|&end| end <= self.0.len)?;
        let MixBytes::External(external) = &self.0.bytes else {
            return self.0.subrange(start, end).map(SharedBytes);
        };
        let at = self.0.start.checked_add(start)?;
        external
            .file
            .read_shared(at as u64, len)
            .map(SharedBytes::from)
            .map_err(|error| log::warn!("Cannot read {len} bytes at {at} of an archive: {error}"))
            .ok()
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

#[cfg(any(
    all(any(test, feature = "test-support"), feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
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

/// How many bytes from the archive's start its header and index take, as
/// the parsers read them: the whole archive when it is shorter, so they
/// refuse it as they refuse the same bytes in memory.
fn index_end(file: &RangeFile, start: usize, len: usize) -> Result<usize, AssetError> {
    const ENCRYPTED_START: usize = NEW_FORMAT_HEADER_SIZE + RSA_KEY_BLOCK_SIZE;
    let peek = file.read_vec(
        start as u64,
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

#[cfg(all(test, tests_assets, feature = "wasm"))]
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
        (file, MixArchive::from_external(RangeFile::Page(file), 0, len).unwrap())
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
        assert!(MixArchive::from_external(RangeFile::Page(file), 0, 10).is_err());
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
