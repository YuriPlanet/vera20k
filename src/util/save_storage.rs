//! Storage form of a player save: plain bincode bytes, or a save whose body
//! is deflated behind a still-readable plaintext header.
//!
//! The load list reads a growing prefix of every file and decodes only
//! `GameSnapshotHeader` (`SaveRepository::read_browser_metadata`), so a
//! compressed save keeps that header in clear. Only the bytes after the
//! header — the simulation and the presentation tail — are compressed. Decoding
//! recognises the marker and restores the original bincode stream, so both
//! storage forms feed the same `GameSnapshot::load_with_resources` path.

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

use crate::sim::snapshot::GameSnapshotHeader;
use crate::util::save_codec;

/// Placed right after the plaintext header of a compressed save. A save whose
/// remaining bytes do not start with it is plain (or foreign) and is passed
/// through untouched.
const COMPRESSED_MARKER: &[u8; 8] = b"VERAZL1\0";

/// Level 1 keeps save/load cheap on a large battle: the deflate ratio on the
/// sparse bincode body is already close to the best level, while level 9 costs
/// an order of magnitude more time for roughly one percent more space.
const COMPRESSION_LEVEL: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageMode {
    /// The exact bytes `GameSnapshot::serialize` produced; the original path.
    Plain,
    /// Plaintext header plus a zlib-compressed body.
    Zlib,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("save header does not decode: {0}")]
    Header(#[from] save_codec::Error),
    #[error("compressed save body: {0}")]
    Body(#[from] std::io::Error),
    #[error("compressed save has no body length")]
    MissingLength,
    #[error("compressed save body length: declared {declared}, decoded {decoded}")]
    LengthMismatch { declared: u64, decoded: usize },
}

/// Encode a freshly serialized snapshot for storage. `Plain` is byte-for-byte
/// the current on-disk form. `Zlib` splits off the header prefix the browser
/// needs, then deflates the rest.
pub fn encode(bytes: &[u8], mode: StorageMode) -> Result<Vec<u8>, Error> {
    match mode {
        StorageMode::Plain => Ok(bytes.to_vec()),
        StorageMode::Zlib => {
            let (_, body) = save_codec::deserialize_with_remainder::<GameSnapshotHeader>(bytes)?;
            let header_len = bytes.len() - body.len();
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(COMPRESSION_LEVEL));
            encoder.write_all(body)?;
            let compressed = encoder.finish()?;
            let mut out = Vec::with_capacity(
                header_len + COMPRESSED_MARKER.len() + size_of::<u64>() + compressed.len(),
            );
            out.extend_from_slice(&bytes[..header_len]);
            out.extend_from_slice(COMPRESSED_MARKER);
            out.extend_from_slice(&(body.len() as u64).to_le_bytes());
            out.extend_from_slice(&compressed);
            Ok(out)
        }
    }
}

/// Restore a stored save to the bincode stream the loader expects. Plain saves,
/// older layouts and foreign files have no marker and are returned byte-for-byte.
pub fn decode(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let Ok((_, rest)) = save_codec::deserialize_with_remainder::<GameSnapshotHeader>(bytes) else {
        return Ok(bytes.to_vec());
    };
    if !rest.starts_with(COMPRESSED_MARKER) {
        return Ok(bytes.to_vec());
    }
    let header_len = bytes.len() - rest.len();
    let mut cursor = &rest[COMPRESSED_MARKER.len()..];
    let length: [u8; 8] = cursor
        .get(..size_of::<u64>())
        .and_then(|head| head.try_into().ok())
        .ok_or(Error::MissingLength)?;
    cursor = &cursor[size_of::<u64>()..];
    let declared = u64::from_le_bytes(length);
    let mut decoder = ZlibDecoder::new(cursor);
    let mut body = Vec::new();
    decoder.read_to_end(&mut body)?;
    if body.len() as u64 != declared {
        return Err(Error::LengthMismatch {
            declared,
            decoded: body.len(),
        });
    }
    let mut out = Vec::with_capacity(header_len + body.len());
    out.extend_from_slice(&bytes[..header_len]);
    out.extend_from_slice(&body);
    Ok(out)
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::{StorageMode, decode, encode};
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::Simulation;

    fn snapshot() -> Vec<u8> {
        GameSnapshot::save_validated(&Simulation::new(), 11, 22, "storage round trip", 7)
    }

    #[test]
    fn plain_storage_is_byte_identical() {
        let bytes = snapshot();
        assert_eq!(encode(&bytes, StorageMode::Plain).unwrap(), bytes);
        assert_eq!(decode(&bytes).unwrap(), bytes);
    }

    #[test]
    fn compression_round_trips_every_byte() {
        let bytes = snapshot();
        let stored = encode(&bytes, StorageMode::Zlib).unwrap();
        assert_ne!(stored, bytes);
        assert_eq!(decode(&stored).unwrap(), bytes);
    }

    #[test]
    fn both_storage_forms_decode_to_the_same_snapshot() {
        let bytes = snapshot();
        let plain = encode(&bytes, StorageMode::Plain).unwrap();
        let compressed = encode(&bytes, StorageMode::Zlib).unwrap();
        assert_eq!(decode(&plain).unwrap(), decode(&compressed).unwrap());
        let header = GameSnapshot::read_header(&bytes).unwrap();
        assert_eq!(
            GameSnapshot::read_header(&plain).unwrap().description,
            header.description
        );
        assert_eq!(
            GameSnapshot::read_header(&compressed).unwrap().description,
            header.description
        );
    }

    #[test]
    fn compressed_save_keeps_its_header_readable_without_decoding() {
        let bytes = snapshot();
        let stored = encode(&bytes, StorageMode::Zlib).unwrap();
        // The browser's growing-prefix reader must succeed on the stored bytes.
        let mut prefix = Vec::new();
        let mut next = 64;
        loop {
            prefix
                .extend_from_slice(&stored[prefix.len()..(prefix.len() + next).min(stored.len())]);
            match GameSnapshot::read_metadata(&prefix) {
                Ok(header) => {
                    let original = GameSnapshot::read_metadata(&bytes).unwrap();
                    assert_eq!(header.description, original.description);
                    assert_eq!(header.tick, original.tick);
                    assert_eq!(header.map_hash, original.map_hash);
                    break;
                }
                Err(crate::sim::snapshot::SnapshotError::DeserializeFailed(
                    crate::util::save_codec::Error::UnexpectedEnd,
                )) if prefix.len() < stored.len() => next = prefix.len(),
                Err(error) => panic!("stored header must stay readable: {error}"),
            }
        }
    }

    #[test]
    fn compression_shrinks_a_repeated_body() {
        // A fresh Simulation is already tiny; repeat the body through a real
        // snapshot description to give deflate enough redundancy to remove.
        let bytes = GameSnapshot::save_validated(
            &Simulation::new(),
            11,
            22,
            &"storage compression test ".repeat(40),
            7,
        );
        let stored = encode(&bytes, StorageMode::Zlib).unwrap();
        assert!(stored.len() < bytes.len() / 2);
    }

    #[test]
    fn foreign_bytes_pass_through() {
        for bytes in [b"not a save".as_slice(), b"", &[0xFF; 64]] {
            assert_eq!(decode(bytes).unwrap(), bytes);
        }
    }

    #[test]
    fn corrupt_compressed_body_is_refused() {
        let bytes = snapshot();
        let mut stored = encode(&bytes, StorageMode::Zlib).unwrap();
        // Find the marker in the stored bytes; the declared body length sits
        // right after it. Corrupt it so inflate succeeds but length fails.
        let marker_at = stored
            .windows(8)
            .position(|window| window == b"VERAZL1\0")
            .unwrap();
        let length_at = marker_at + 8;
        stored[length_at] ^= 0xFF;
        assert!(decode(&stored).is_err());
    }
}
