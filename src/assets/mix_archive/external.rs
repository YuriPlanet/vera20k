//! The browser build's MIX archives in files the page keeps outside wasm
//! memory ([`ExternalFile`], the retail files in its origin private file
//! system). The desktop maps an archive and the system reads the pages a game
//! touches; here the archive's header and index are read when it opens, and
//! each entry the first time it is asked for, then kept for the archive's
//! life so borrowed `&[u8]` lookups stay valid. A nested archive is a range
//! of the same file and opens the same way.

use std::sync::{Arc, OnceLock};

use super::{
    FLAG_ENCRYPTED, INDEX_ENTRY_SIZE, INDEX_HEADER_SIZE, MixArchive, MixBytes, MixData, MixEntry,
    NEW_FORMAT_HEADER_SIZE,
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
        if bytes.is_none() {
            // A failure is logged once, as for a borrowed lookup.
            let _ = slot.set(None);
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
    fn a_failed_entry_read_is_a_missing_entry() {
        let (file, external) = open(archive(&[(1, b"one"), (2, b"two")]));
        fake::break_file(file);
        assert_eq!(external.get_by_id(1), None);
        assert!(external.get_shared_by_id(2).is_none());
        assert!(external.contains_id(1));
    }
}
