//! Desktop movie tools. The only input is an already open regular file on
//! stdin. FFmpeg's fd protocol can seek to a movie index after the pictures.

use std::env;
use std::fs::File;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

const MAX_PROBE_BYTES: u64 = 64 * 1024;
const CHUNK_BYTES: usize = 64 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(5);

/// A single operation may need many pipe reads or more than one process.
/// Keep the clock off the stream itself so pausing between frames is free.
#[derive(Clone, Copy)]
pub(super) struct Deadline(Instant);

impl Deadline {
    pub(super) fn new() -> Self {
        Self(Instant::now() + READ_TIMEOUT)
    }

    pub(super) fn remaining(self) -> io::Result<Duration> {
        self.0
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

pub(super) struct Tools {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl Tools {
    /// Resolve both programs from one absolute PATH entry. Never let the
    /// OS search a game folder or interpret a mod's filename as a command.
    pub(super) fn find() -> Option<Self> {
        let cwd = env::current_dir().ok()?.canonicalize().ok()?;
        env::split_paths(&env::var_os("PATH")?).find_map(|dir| {
            if !dir.is_absolute() {
                return None;
            }
            let dir = dir.canonicalize().ok()?;
            if dir == cwd {
                return None;
            }
            let program = |name: &str| {
                let path = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
                let path = path.canonicalize().ok()?;
                if !path.is_file() || path.parent()? == cwd {
                    return None;
                }
                #[cfg(windows)]
                if !path.extension()?.to_str()?.eq_ignore_ascii_case("exe") {
                    return None;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if path.metadata().ok()?.permissions().mode() & 0o111 == 0 {
                        return None;
                    }
                }
                Some(path)
            };
            Some(Self {
                ffmpeg: program("ffmpeg")?,
                ffprobe: program("ffprobe")?,
            })
        })
    }

    fn command(program: &Path, input: File) -> Command {
        let mut cmd = Command::new(program);
        if let Some(dir) = program.parent() {
            cmd.current_dir(dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        // No other demuxer, network or file protocols, or external tracks.
        cmd.stdin(input)
            .args(["-v", "error", "-f", "mov", "-protocol_whitelist", "fd"])
            .args(["-enable_drefs", "0", "-use_absolute_path", "0"])
            .args(["-codec_whitelist", "h264,aac", "-max_streams", "2"])
            .args(["-max_alloc", "67108864", "-max_pixels", "8847360"]);
        cmd
    }

    pub(super) fn probe(&self, input: File, deadline: Deadline) -> io::Result<Vec<u8>> {
        let mut cmd = Self::command(&self.ffprobe, input);
        cmd.args([
            "-show_entries",
            "stream=codec_type,codec_name,width,height,pix_fmt,avg_frame_rate,r_frame_rate,nb_frames,channels,time_base,duration_ts,start_pts",
            "-of", "json", "-i", "fd:",
        ]);
        Stream::start(cmd)?.probe_output(deadline)
    }

    pub(super) fn decode(
        &self,
        input: File,
        before: &[&str],
        after: &[&str],
    ) -> io::Result<Stream> {
        let mut cmd = Self::command(&self.ffmpeg, input);
        cmd.arg("-nostdin")
            .args(before)
            .args(["-i", "fd:"])
            .args(after);
        Stream::start(cmd)
    }
}

/// One bounded pipe per decoder.
pub(super) struct Stream {
    child: Child,
    chunks: Option<Receiver<io::Result<Vec<u8>>>>,
    pending: Cursor<Vec<u8>>,
}

pub(super) struct Reader<'a> {
    stream: &'a mut Stream,
    deadline: Deadline,
}

impl Stream {
    fn start(mut command: Command) -> io::Result<Self> {
        let (send, chunks) = mpsc::sync_channel(1);
        let mut stream = Self {
            child: command
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?,
            chunks: Some(chunks),
            pending: Cursor::default(),
        };
        let mut pipe = stream
            .child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("movie tool has no output pipe"))?;
        // The reader owns only the pipe. Closing the receiver wakes a
        // blocked send, and killing the child wakes a blocked read.
        let _ = thread::Builder::new()
            .name("Movie pipe".into())
            .spawn(move || {
                loop {
                    let mut bytes = Vec::with_capacity(CHUNK_BYTES);
                    let read = pipe
                        .by_ref()
                        .take(CHUNK_BYTES as u64)
                        .read_to_end(&mut bytes);
                    let done = !matches!(read, Ok(CHUNK_BYTES));
                    if send.send(read.map(|_| bytes)).is_err() || done {
                        break;
                    }
                }
            })?;
        Ok(stream)
    }

    pub(super) fn reader(&mut self, deadline: Deadline) -> Reader<'_> {
        Reader {
            stream: self,
            deadline,
        }
    }

    fn probe_output(mut self, deadline: Deadline) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.reader(deadline)
            .take(MAX_PROBE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_PROBE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "oversized ffprobe reply",
            ));
        }
        Ok(bytes)
    }

    /// EOF alone is insufficient. A failed decoder may emit a partial
    /// result, and a process may close stdout before it exits.
    fn finish(&mut self, deadline: Deadline) -> io::Result<usize> {
        for _ in 0..250 {
            let remaining = deadline.remaining()?;
            if let Some(status) = self.child.try_wait()? {
                return if status.success() {
                    Ok(0)
                } else {
                    Err(io::Error::other(format!("movie tool exited with {status}")))
                };
            }
            thread::sleep(remaining.min(Duration::from_millis(2)));
        }
        Err(io::ErrorKind::TimedOut.into())
    }

    fn stop(&mut self) {
        if self.chunks.take().is_some() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn read_chunk(&mut self, buf: &mut [u8], deadline: Deadline) -> io::Result<usize> {
        let Some(chunks) = &self.chunks else {
            return Ok(0);
        };
        let remaining = deadline.remaining()?;
        let ready = self.pending.read(buf)?;
        if ready != 0 {
            return Ok(ready);
        }
        match chunks.recv_timeout(remaining) {
            Ok(Ok(bytes)) if !bytes.is_empty() => {
                deadline.remaining()?;
                self.pending = Cursor::new(bytes);
                self.pending.read(buf)
            }
            Ok(Err(err)) => Err(err),
            Err(RecvTimeoutError::Timeout) => Err(io::ErrorKind::TimedOut.into()),
            Ok(Ok(_)) | Err(RecvTimeoutError::Disconnected) => self.finish(deadline),
        }
    }
}

impl Read for Reader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let result = self.stream.read_chunk(buf, self.deadline);
        if !matches!(result, Ok(1..)) {
            self.stream.stop();
        }
        result
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;
    use std::io::Write;

    const CHILD_MODE: &str = "VERA20K_TEST_MOVIE_PIPE";

    // Exercise the real OS pipes on each desktop without requiring FFmpeg.
    #[test]
    fn movie_pipe_child() {
        match env::var(CHILD_MODE).as_deref() {
            Ok("stall") => thread::sleep(Duration::from_secs(30)),
            Ok("large") => {
                let _ = io::stdout().write_all(&vec![b'a'; 8 * CHUNK_BYTES]);
            }
            Ok("slow") => {
                let mut pipe = io::stdout().lock();
                let block = vec![b'a'; CHUNK_BYTES];
                for _ in 0..16 {
                    if pipe.write_all(&block).and_then(|_| pipe.flush()).is_err() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(30));
                }
            }
            Ok("short") => println!("short output"),
            Ok("failed") => {
                println!("partial output");
                std::process::exit(1);
            }
            _ => {}
        }
    }

    fn child(mode: &str) -> Stream {
        let mut cmd = Command::new(env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "assets::movie_media::h264::process::tests::movie_pipe_child",
            "--nocapture",
        ])
        .env(CHILD_MODE, mode);
        Stream::start(cmd).unwrap()
    }

    #[test]
    fn eof_preserves_short_reads_and_checks_exit_status() {
        let mut stream = child("short");
        let mut output = String::new();
        let mut reader = stream.reader(Deadline::new());
        reader.read_to_string(&mut output).unwrap();
        assert!(output.contains("short output"));
        assert_eq!(reader.read(&mut [0]).unwrap(), 0);
        assert!(child("failed").probe_output(Deadline::new()).is_err());
    }

    #[test]
    fn oversized_probe_stops_the_writer_with_a_full_pipe() {
        let err = child("large").probe_output(Deadline::new()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_stalled_reader_stops_and_reaps_the_child() {
        let mut stream = child("stall");
        let deadline = Deadline(Instant::now() + Duration::from_millis(100));
        let err = stream.reader(deadline).read(&mut [0]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(stream.child.try_wait().unwrap().is_some());
    }

    #[test]
    fn slow_progress_cannot_extend_a_picture_deadline() {
        let mut stream = child("slow");
        // Exclude process startup. Each subsequent block arrives well
        // within the timeout, but the entire picture takes much longer.
        let mut picture = vec![0; 12 * CHUNK_BYTES];
        stream
            .reader(Deadline::new())
            .read_exact(&mut picture[..CHUNK_BYTES])
            .unwrap();
        let deadline = Deadline(Instant::now() + Duration::from_millis(150));
        let err = stream
            .reader(deadline)
            .read_exact(&mut picture)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(stream.child.try_wait().unwrap().is_some());
    }
}
