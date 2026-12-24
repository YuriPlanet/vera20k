//! Mirrored tail log under the current run's crash directory.
//!
//! The log writer offers every formatted line here. It buffers a few KiB and
//! appends to `<run>/ra2-tail.log` (or `<name>-tail.log`), so a native crash
//! has the most recent lines even when the main rolling file's buffer was
//! lost. The file is capped at 1 MB and trimmed to the most recent 256 KB.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Trim the tail once it grows past this size.
pub const MAX_TAIL_BYTES: u64 = 1024 * 1024;
/// Bytes retained when trimming.
pub const KEEP_TAIL_BYTES: usize = 256 * 1024;
const FLUSH_THRESHOLD_BYTES: usize = 32 * 1024;

pub struct TailMirror {
    file: Option<File>,
    path: PathBuf,
    len: u64,
    buffer: Vec<u8>,
}

impl TailMirror {
    /// Create/truncate the current run's tail file.
    pub fn open(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)?;
        drop(file);
        let file = OpenOptions::new().append(true).open(path)?;
        Ok(Self {
            file: Some(file),
            path: path.to_path_buf(),
            len: 0,
            buffer: Vec::with_capacity(FLUSH_THRESHOLD_BYTES * 2),
        })
    }

    /// Queue one complete log line; large batches flush when the buffer fills.
    pub fn write_line(&mut self, line: &[u8]) {
        self.buffer.extend_from_slice(line);
        if self.buffer.len() >= FLUSH_THRESHOLD_BYTES {
            let _ = self.flush();
        }
    }

    /// Append buffered lines and trim the file if it exceeds [`MAX_TAIL_BYTES`].
    pub fn flush(&mut self) -> io::Result<()> {
        if self.file.is_none() {
            self.reopen()?;
        }
        let Some(file) = self.file.as_mut() else {
            return Ok(());
        };
        if !self.buffer.is_empty() {
            file.write_all(&self.buffer)?;
            self.len = self.len.saturating_add(self.buffer.len() as u64);
            self.buffer.clear();
        }
        file.flush()?;
        if self.len > MAX_TAIL_BYTES {
            self.trim()?;
        }
        Ok(())
    }

    fn reopen(&mut self) -> io::Result<()> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        self.len = file.metadata().map_or(0, |meta| meta.len());
        self.file = Some(file);
        Ok(())
    }

    fn trim(&mut self) -> io::Result<()> {
        // Rust opens files with read/write sharing, so the contents can be read
        // while the append handle is still open; a failed read leaves it usable.
        let contents = fs::read(&self.path)?;
        let raw_start = contents.len().saturating_sub(KEEP_TAIL_BYTES);
        let start = if raw_start == 0 {
            0
        } else {
            contents[raw_start..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(contents.len(), |offset| raw_start + offset + 1)
        };
        let kept = &contents[start..];
        // Close first: Windows refuses to truncate a file with an open handle.
        self.file = None;
        let rewritten = (|| -> io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&self.path)?;
            file.write_all(kept)?;
            file.flush()?;
            self.len = kept.len() as u64;
            Ok(())
        })();
        if let Err(error) = rewritten {
            // Keep the mirror alive so later lines still reach the crash
            // directory; a later flush retries the reopen if this one fails.
            let _ = self.reopen();
            return Err(error);
        }
        self.reopen()
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "vera20k-tail-{tag}-{}-{stamp}.log",
            std::process::id()
        ))
    }

    #[test]
    fn tail_mirror_appends_and_trims_to_recent_lines() {
        let path = temp_file("trim");
        let mut tail = TailMirror::open(&path).unwrap();
        for index in 0..20_000 {
            tail.write_line(format!("line {index:05} {}\n", "x".repeat(80)).as_bytes());
        }
        tail.flush().unwrap();
        let len = fs::metadata(&path).unwrap().len();
        assert!(len <= MAX_TAIL_BYTES);
        assert!(len > KEEP_TAIL_BYTES as u64);
        assert!(len <= KEEP_TAIL_BYTES as u64 + 4096);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.ends_with("x\n"));
        assert!(text.starts_with("line "));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn tail_mirror_keeps_buffered_lines_until_flush() {
        let path = temp_file("buffer");
        let mut tail = TailMirror::open(&path).unwrap();
        tail.write_line(b"one\n");
        tail.write_line(b"two\n");
        assert_eq!(fs::read(&path).unwrap().len(), 0);
        tail.flush().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntwo\n");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn tail_mirror_reopens_after_its_handle_is_lost() {
        let path = temp_file("reopen");
        let mut tail = TailMirror::open(&path).unwrap();
        tail.write_line(b"before\n");
        tail.flush().unwrap();
        // A failed trim or external close can leave the mirror without a
        // handle; later lines must still be buffered and flushed after reopen.
        tail.file = None;
        tail.len = 0;
        tail.write_line(b"after\n");
        tail.flush().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "before\nafter\n");
        fs::remove_file(path).unwrap();
    }
}
