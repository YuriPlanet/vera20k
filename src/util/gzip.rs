//! Gzip a single file next to itself, for archived logs and replay segments.
//!
//! The source is removed only after the archived copy has been written and
//! flushed, so a failed compression leaves the original readable. A name that
//! is already archived is left alone.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::GzEncoder;

/// Small, in-memory cache entries. Only this process constructs them.
/// Keep the original length so a decode cannot grow without a bound.
pub struct CompressedBuffer {
    gzip: Vec<u8>,
    len: usize,
}

impl CompressedBuffer {
    pub fn new(data: &[u8]) -> io::Result<Self> {
        let mut writer = GzEncoder::new(Vec::new(), Compression::fast());
        writer.write_all(data)?;
        Ok(Self {
            gzip: writer.finish()?,
            len: data.len(),
        })
    }

    pub fn storage(&self) -> usize {
        self.gzip.capacity()
    }

    pub fn decode(&self) -> io::Result<Vec<u8>> {
        use std::io::Read;
        let mut result = Vec::with_capacity(self.len);
        flate2::read::GzDecoder::new(self.gzip.as_slice())
            .take((self.len as u64).saturating_add(1))
            .read_to_end(&mut result)?;
        if result.len() != self.len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cache length differs",
            ));
        }
        Ok(result)
    }
}

/// `data` as one gzip member.
pub fn pack(data: &[u8]) -> io::Result<Vec<u8>> {
    let mut writer = GzEncoder::new(Vec::new(), Compression::default());
    writer.write_all(data)?;
    writer.finish()
}

/// The bytes [`pack`] was given. Refuses more than `limit` of them.
pub fn unpack(packed: &[u8], limit: usize) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(packed)
        .take(limit as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the packed data is too large",
        ));
    }
    Ok(data)
}

/// The gzip sibling of `path`: `ra2-...log` -> `ra2-...log.gz`.
pub fn archive_path(path: &Path) -> PathBuf {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("");
    path.with_extension(format!("{extension}.gz"))
}

/// Write `path` as gzip beside it and remove the source. Returns the archive
/// path. An already archived source, or an archive that exists, is a no-op.
pub fn gzip_file(path: &Path) -> io::Result<Option<PathBuf>> {
    if path.extension().is_some_and(|extension| extension == "gz") {
        return Ok(None);
    }
    let archive = archive_path(path);
    if archive.exists() {
        return Ok(None);
    }

    gzip_copy(path, &archive)?;
    std::fs::remove_file(path)?;
    Ok(Some(archive))
}

/// Write a gzip copy to a newly created file, keeping the source.
pub fn gzip_copy(source: &Path, archive: &Path) -> io::Result<()> {
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(archive)?;
    let result = (|| {
        let mut input = File::open(source)?;
        {
            let mut encoder = GzEncoder::new(&mut output, Compression::fast());
            io::copy(&mut input, &mut encoder)?;
            encoder.finish()?;
        }
        output.flush()?;
        crate::util::file_system::sync_file(&output)
    })();
    drop(output);
    if result.is_err() {
        let _ = std::fs::remove_file(archive);
    }
    result
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::{archive_path, gzip_file};

    #[test]
    fn packed_bytes_come_back_within_their_limit() {
        let packed = super::pack(b"four").unwrap();
        assert_eq!(super::unpack(&packed, 4).unwrap(), b"four");
        assert!(super::unpack(&packed, 3).is_err());
        assert!(super::unpack(&packed[..packed.len() - 9], 4).is_err());
    }

    #[test]
    fn gzip_round_trips_the_source_bytes_and_removes_the_original() {
        let dir = std::env::temp_dir().join(format!("vera20k-gzip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("vera20k-20260101T000000Z.log");
        let bytes = b"2026-01-01T00:00:00Z INFO  vera20k::app a repeated line\n".repeat(64);
        std::fs::write(&source, &bytes).unwrap();

        let archive = gzip_file(&source).unwrap().unwrap();
        assert_eq!(archive, archive_path(&source));
        assert!(!source.exists());

        use std::io::Read;
        let mut decoder = flate2::read::GzDecoder::new(std::fs::File::open(&archive).unwrap());
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, bytes);
        assert_eq!(gzip_file(&archive).unwrap(), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
