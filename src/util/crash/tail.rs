//! Mirrored tail log under the current run's crash directory.
//!
//! The log writer offers every formatted line here. It buffers a few KiB and
//! appends to `<run>/ra2-tail.log` (or `<name>-tail.log`), so a native crash
//! has the most recent lines even when the main rolling file's buffer was
//! lost. The file is capped at 1 MB and trimmed to the most recent 256 KB.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Trim the tail once it grows past this size.
pub const MAX_TAIL_BYTES: u64 = 1024 * 1024;
/// Bytes retained when trimming.
pub const KEEP_TAIL_BYTES: usize = 256 * 1024;
const FLUSH_THRESHOLD_BYTES: usize = 32 * 1024;
/// Hard cap for lines kept in memory when the tail file cannot be written.
const MAX_PENDING_TAIL_BYTES: usize = FLUSH_THRESHOLD_BYTES * 2;

/// Start of the retained suffix when at least `raw_start` bytes are dropped.
/// Prefer a complete line boundary, but a newline near the end of an oversized
/// single line must not discard that line's bytes.
fn line_start_after(bytes: &[u8], raw_start: usize) -> usize {
    if raw_start == 0 {
        return 0;
    }
    let search_end = bytes.len().saturating_sub(1).max(raw_start);
    let start = bytes[raw_start..search_end]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(raw_start, |offset| raw_start + offset + 1);
    if bytes[start..]
        .iter()
        .all(|byte| matches!(byte, b'\n' | b'\r'))
    {
        raw_start
    } else {
        start
    }
}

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
        super::open_truncate_plain_file(path)?;
        let file = super::open_append_plain_file(path, true)?;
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
            self.trim_pending();
        }
    }

    /// Keep the pending buffer bounded when the tail file stays unwritable.
    fn trim_pending(&mut self) {
        if self.buffer.len() <= MAX_PENDING_TAIL_BYTES {
            return;
        }
        let raw_start = self.buffer.len() - MAX_PENDING_TAIL_BYTES;
        let start = line_start_after(&self.buffer, raw_start);
        self.buffer.drain(..start);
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
        let file = super::open_append_plain_file(&self.path, true)?;
        self.len = file.metadata().map_or(0, |meta| meta.len());
        self.file = Some(file);
        Ok(())
    }

    fn trim(&mut self) -> io::Result<()> {
        // Rust opens files with read/write sharing, so the contents can be read
        // while the append handle is still open; a failed read leaves it usable.
        let (contents, truncated) = super::read_regular_tail(&self.path, KEEP_TAIL_BYTES as u64)?;
        let start = if truncated {
            // Equivalent to line_start_after on the whole file with
            // raw_start = file_len - KEEP_TAIL_BYTES.
            let search_end = contents.len().saturating_sub(1);
            let start = contents[..search_end]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(0, |offset| offset + 1);
            if contents[start..]
                .iter()
                .all(|byte| matches!(byte, b'\n' | b'\r'))
            {
                0
            } else {
                start
            }
        } else {
            0
        };
        let kept = &contents[start..];
        // Close first: Windows refuses to truncate a file with an open handle.
        self.file = None;
        let rewritten = (|| -> io::Result<()> {
            let mut file = super::open_truncate_plain_file(&self.path)?;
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

    #[test]
    fn tail_mirror_trims_a_single_oversized_line_to_its_newest_bytes() {
        let path = temp_file("long-line");
        let mut tail = TailMirror::open(&path).unwrap();
        let mut line = vec![b'a'; MAX_TAIL_BYTES as usize + 4096];
        line.push(b'\n');
        tail.write_line(&line);
        tail.flush().unwrap();
        let kept = fs::read(&path).unwrap();
        assert_eq!(kept.len(), KEEP_TAIL_BYTES);
        assert!(kept[..KEEP_TAIL_BYTES - 1].iter().all(|byte| *byte == b'a'));
        assert_eq!(kept[KEEP_TAIL_BYTES - 1], b'\n');
        assert_eq!(
            kept.as_slice(),
            &line[line.len() - KEEP_TAIL_BYTES..],
            "trim keeps the newest bytes when the window has no line break"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn line_start_after_keeps_an_oversized_line_before_blank_ending() {
        let mut bytes = vec![b'a'; KEEP_TAIL_BYTES + 128];
        bytes.extend_from_slice(b"\n\n");
        let raw_start = bytes.len() - KEEP_TAIL_BYTES;
        assert_eq!(line_start_after(&bytes, raw_start), raw_start);
    }

    #[test]
    fn tail_mirror_keeps_oversized_line_before_trailing_blank_line() {
        let path = temp_file("long-line-blank");
        let mut tail = TailMirror::open(&path).unwrap();
        let mut line = vec![b'a'; MAX_TAIL_BYTES as usize + 4096];
        line.extend_from_slice(b"\n\n");
        tail.write_line(&line);
        tail.flush().unwrap();
        let kept = fs::read(&path).unwrap();
        assert_eq!(kept.len(), KEEP_TAIL_BYTES);
        assert!(kept[..KEEP_TAIL_BYTES - 2].iter().all(|byte| *byte == b'a'));
        assert_eq!(&kept[KEEP_TAIL_BYTES - 2..], b"\n\n");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn tail_mirror_pending_buffer_stays_bounded_when_flush_keeps_failing() {
        let path = temp_file("bounded");
        let mut tail = TailMirror::open(&path).unwrap();
        tail.file = None;
        tail.path = temp_file("missing-parent").join("nested").join("tail.log");
        for index in 0..200 {
            tail.write_line(format!("line-{index:04} {}\n", "x".repeat(8 * 1024)).as_bytes());
            assert!(
                tail.buffer.len() <= MAX_PENDING_TAIL_BYTES,
                "pending tail buffer grew to {} bytes",
                tail.buffer.len()
            );
        }
        let pending = String::from_utf8_lossy(&tail.buffer);
        assert!(
            pending.contains("line-0199"),
            "the newest pending line should be kept"
        );
        fs::remove_file(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn tail_mirror_refuses_to_truncate_or_append_a_symlink_target() {
        use std::os::unix::fs::symlink;

        let outside = temp_file("symlink-target");
        fs::write(&outside, b"keep me\n").unwrap();
        let link = temp_file("symlink-link");
        symlink(&outside, &link).unwrap();
        assert!(TailMirror::open(&link).is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"keep me\n");
        fs::remove_file(link).unwrap();
        fs::remove_file(outside).unwrap();
    }
}
