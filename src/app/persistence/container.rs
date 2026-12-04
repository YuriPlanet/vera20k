//! Optional deflate container in front of a saved game.
//!
//! A snapshot is mostly terrain grids, cell flags and entity records, so
//! deflate removes most of its bytes: the 13–20 MiB saves observed on the
//! console become a few MiB. That matters on Horizon, where every save is an
//! SD-card write, and it keeps the save-data journal (16 MiB) out of reach for
//! the small index the save-data device still holds.
//!
//! Layout: `MAGIC(4) algo(1) reserved(1) flags(2) raw_len(4) zlib stream`.
//! The snapshot inside is byte-identical, so every reader still consumes one
//! snapshot stream. A file written before the container existed starts with
//! the snapshot's own product magic; it is read unchanged, and only payloads
//! that start with [`MAGIC`] are decompressed.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// `V2KC`: VERA20K container.
const MAGIC: [u8; 4] = *b"V2KC";
/// 1: zlib-wrapped deflate, so the stream carries its own checksum.
const ALGO_ZLIB: u8 = 1;
/// magic(4) + algo(1) + reserved(1) + flags(2) + uncompressed length(4).
const HEADER_LEN: usize = 12;
/// A container costs 12 bytes; saving less than this is not worth hiding the
/// snapshot behind it.
const MIN_SAVING: f64 = 0.95;

/// Wrap `bytes` in a container when deflate actually saves space; otherwise
/// return the snapshot unchanged.
pub(crate) fn wrap(bytes: &[u8]) -> io::Result<Vec<u8>> {
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use std::io::Write;

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    let packed = encoder.finish()?;
    if (packed.len() as f64) > (bytes.len() as f64) * MIN_SAVING {
        return Ok(bytes.to_vec());
    }
    let Ok(length) = u32::try_from(bytes.len()) else {
        return Ok(bytes.to_vec());
    };
    let mut out = Vec::with_capacity(HEADER_LEN + packed.len());
    out.extend_from_slice(&MAGIC);
    out.push(ALGO_ZLIB);
    out.push(0);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&packed);
    log::info!(
        "Save container: {} B -> {} B",
        bytes.len(),
        out.len()
    );
    Ok(out)
}

fn is_container(bytes: &[u8]) -> bool {
    bytes.len() >= HEADER_LEN && bytes[..4] == MAGIC && bytes[4] == ALGO_ZLIB
}

/// Decompress a payload that carries the container magic, else return it as is.
pub(crate) fn unwrap(bytes: Vec<u8>) -> io::Result<Vec<u8>> {
    if !is_container(&bytes) {
        return Ok(bytes);
    }
    let mut out = Vec::new();
    zlib_reader(&bytes[HEADER_LEN..])?.read_to_end(&mut out)?;
    Ok(out)
}

fn zlib_reader(payload: &[u8]) -> io::Result<impl Read + '_> {
    Ok(flate2::read::ZlibDecoder::new(io::Cursor::new(payload.to_vec())))
}

/// A reader over the snapshot itself, decompressing when the file is a
/// container. Streaming keeps the save browser's metadata pass cheap.
pub(crate) fn open(path: &Path) -> io::Result<Box<dyn Read>> {
    let mut file = File::open(path)?;
    let mut head = [0u8; HEADER_LEN];
    let mut filled = 0;
    while filled < head.len() {
        match file.read(&mut head[filled..])? {
            0 => break,
            read => filled += read,
        }
    }
    if filled == head.len() && head[..4] == MAGIC && head[4] == ALGO_ZLIB {
        file.seek(SeekFrom::Start(HEADER_LEN as u64))?;
        return Ok(Box::new(flate2::read::ZlibDecoder::new(file)));
    }
    file.seek(SeekFrom::Start(0))?;
    Ok(Box::new(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_compressible_payloads() {
        let raw: Vec<u8> = (0..200_000u32).map(|i| (i % 7) as u8).collect();
        let packed = wrap(&raw).expect("wrap");
        assert!(is_container(&packed), "expected a container");
        assert!(packed.len() < raw.len());
        assert_eq!(unwrap(packed).expect("unwrap"), raw);
    }

    #[test]
    fn leaves_incompressible_payloads_alone() {
        // 256 pseudo-random bytes: zlib cannot shrink them, and its own header
        // would only make the file bigger, so the snapshot must survive intact.
        let mut state = 0x9E37_79B9_u32;
        let raw: Vec<u8> = (0..256)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 24) as u8
            })
            .collect();
        let packed = wrap(&raw).expect("wrap");
        assert_eq!(packed, raw);
        assert_eq!(unwrap(packed).expect("unwrap"), raw);
    }

    #[test]
    fn reads_legacy_files_unchanged() {
        let raw = b"V2KA-snapshot-without-container".to_vec();
        assert_eq!(unwrap(raw.clone()).expect("unwrap"), raw);
    }
}
