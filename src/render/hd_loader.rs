//! Reads HD art pack pictures off the render thread.
//!
//! VERA-only presentation extension, part of HD art (`render::hd_switch`).
//! A pack picture (`<hash>.png`, or its `<hash>.webp` twin) costs a file
//! open, which a virus scanner can make several milliseconds the first
//! time, and a PNG decode. Read on
//! the render thread, a screen of new buildings or ground stalls the frames
//! that meet it; here a few worker threads read and decode them, and the
//! passes (`render::hd_art`, `render::hd_terrain`) take the finished
//! pictures at the start of a frame. A picture not ready yet draws native
//! until it is. Nothing reaches `sim/`.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

/// Reader threads of one pass: file opens wait on the disk and the scanner
/// more than on the processor, so a few overlap them.
const WORKERS: usize = 3;

/// A finished read: the picture's RGBA (or what the request's [`Prepare`]
/// made of it), or `None` when the pack has no picture of the expected size.
pub struct Loaded {
    pub key: u64,
    pub rgba: Option<Vec<u8>>,
}

/// Work a request does on the reader thread with the picture's RGBA once it
/// is read (`None` when the pack has no picture of the expected size), so the
/// render thread only uploads the result.
pub type Prepare = Box<dyn FnOnce(Option<Vec<u8>>) -> Option<Vec<u8>> + Send>;

/// Work a request does on the reader thread with the picture's matched scale
/// factor and RGBA once read (`None` when no allowed scale matched).
pub type PrepareScaled = Box<dyn FnOnce(Option<(u32, Vec<u8>)>) -> Option<Vec<u8>> + Send>;

enum JobWork {
    Fixed {
        size: [u32; 2],
        prepare: Option<Prepare>,
    },
    Scaled {
        native: [u32; 2],
        scales: Vec<u32>,
        prepare: PrepareScaled,
    },
}

struct Job {
    key: u64,
    path: PathBuf,
    work: JobWork,
}

impl Job {
    fn run(self) -> Loaded {
        let rgba = match self.work {
            JobWork::Fixed { size, prepare } => {
                let rgba = read_picture(&self.path, size);
                match prepare {
                    Some(prepare) => prepare(rgba),
                    None => rgba,
                }
            }
            JobWork::Scaled {
                native,
                scales,
                prepare,
            } => {
                let loaded = read_picture_scaled(&self.path, native, &scales);
                prepare(loaded)
            }
        };
        Loaded {
            key: self.key,
            rgba,
        }
    }
}

/// The file of the pack picture named `path` (`<dir>/<stem>.png`): that PNG,
/// else its WebP twin `<stem>.webp` (`picture_file::find_picture`, the rule
/// every picture follows); `None` when neither is there. It looks at the
/// disk, so a frame's many pictures leave it to the readers
/// ([`read_picture`]).
pub fn resolve(path: &Path) -> Option<PathBuf> {
    let dir = path.parent()?;
    let name = path.file_name()?.to_str()?;
    crate::assets::picture_file::find_picture(name, |name| {
        let path = dir.join(name);
        path.is_file().then_some(path)
    })
    .map(|(_, path)| path)
}

/// The largest file a pack's picture may be.
pub(super) const MAX_HD_PICTURE_BYTES: u64 = 64 * 1024 * 1024;

/// Read only the image dimensions (`[width, height]`) from a pack picture's
/// header (`resolve` handles PNG or WebP). Reads only the leading 64 bytes for
/// plain PNG/WebP files and falls back to `content_crypt::read_bounded` for
/// encrypted files. Returns `None` if missing or invalid.
pub fn read_picture_header_size(path: &Path) -> Option<[u32; 2]> {
    let resolved = resolve(path)?;
    if let Ok(mut file) = std::fs::File::open(&resolved) {
        use std::io::Read as _;
        let mut buf = [0u8; 64];
        if let Ok(n) = file.read(&mut buf)
            && let Ok(header) = crate::assets::picture_file::PictureHeader::read(&buf[..n])
        {
            return Some([header.width, header.height]);
        }
    }
    let bytes = crate::util::content_crypt::read_bounded(&resolved, MAX_HD_PICTURE_BYTES).ok()?;
    let header = crate::assets::picture_file::PictureHeader::read(&bytes).ok()?;
    Some([header.width, header.height])
}

/// The picture named `path` (a PNG, or its WebP twin's first frame, as
/// [`resolve`] finds it) as RGBA when it is `size` pixels, else `None`.
pub fn read_picture(path: &Path, size: [u32; 2]) -> Option<Vec<u8>> {
    let bytes =
        crate::util::content_crypt::read_bounded(&resolve(path)?, MAX_HD_PICTURE_BYTES).ok()?;
    let header = crate::assets::picture_file::PictureHeader::read(&bytes).ok()?;
    if [header.width, header.height] != size {
        return None;
    }
    decode_picture(&bytes, size)
}

/// Read `path` as RGBA when its dimensions match `native * scale` for any
/// `scale` in `scales`, returning `(matched_scale, rgba)`. Opens the file once.
pub fn read_picture_scaled(
    path: &Path,
    native: [u32; 2],
    scales: &[u32],
) -> Option<(u32, Vec<u8>)> {
    let bytes =
        crate::util::content_crypt::read_bounded(&resolve(path)?, MAX_HD_PICTURE_BYTES).ok()?;
    let header = crate::assets::picture_file::PictureHeader::read(&bytes).ok()?;
    let actual = [header.width, header.height];
    let &scale = scales
        .iter()
        .find(|&&s| s > 0 && native.map(|side| side.saturating_mul(s)) == actual)?;
    Some((scale, decode_picture(&bytes, actual)?))
}

/// The caller checks the header dimensions before allocating the frame.
pub(super) fn decode_picture(bytes: &[u8], size: [u32; 2]) -> Option<Vec<u8>> {
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        let mut stream = crate::assets::picture_file::FrameStream::new(bytes).ok()?;
        return stream.next_frame()?.ok().map(<[u8]>::to_vec);
    }
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    (image.width() == size[0] && image.height() == size[1]).then(|| image.into_raw())
}

/// One pass's readers. Dropping it ends the threads once their current
/// picture is read.
pub struct HdLoader {
    /// `None` where no thread runs (a browser build, or a failed spawn): the
    /// picture is then read at once.
    jobs: Option<Sender<Job>>,
    finished_tx: Sender<Loaded>,
    finished: Receiver<Loaded>,
    in_flight: usize,
}

impl HdLoader {
    pub fn new(name: &str) -> Self {
        Self::with_readers(name, WORKERS)
    }

    /// [`Self::new`] with `readers` threads, for a pass with much to do at once.
    pub fn with_readers(name: &str, readers: usize) -> Self {
        let (finished_tx, finished) = channel();
        Self {
            jobs: spawn_workers(name, readers, &finished_tx),
            finished_tx,
            finished,
            in_flight: 0,
        }
    }

    /// Pictures asked for and not yet taken.
    pub fn in_flight(&self) -> usize {
        self.in_flight
    }

    /// Read `path` (expected `size` pixels) for `key`.
    pub fn request(&mut self, key: u64, path: PathBuf, size: [u32; 2]) {
        self.send(Job {
            key,
            path,
            work: JobWork::Fixed {
                size,
                prepare: None,
            },
        });
    }

    /// [`Self::request`], handing the picture to `prepare` on the reader.
    pub fn request_prepared(&mut self, key: u64, path: PathBuf, size: [u32; 2], prepare: Prepare) {
        self.send(Job {
            key,
            path,
            work: JobWork::Fixed {
                size,
                prepare: Some(prepare),
            },
        });
    }

    /// Read `path` matching any `scale` in `scales` against `native`, handing
    /// the matched `(scale, rgba)` to `prepare` on the reader thread.
    pub fn request_prepared_scaled(
        &mut self,
        key: u64,
        path: PathBuf,
        native: [u32; 2],
        scales: Vec<u32>,
        prepare: PrepareScaled,
    ) {
        self.send(Job {
            key,
            path,
            work: JobWork::Scaled {
                native,
                scales,
                prepare,
            },
        });
    }

    fn send(&mut self, job: Job) {
        self.in_flight += 1;
        let job = match &self.jobs {
            Some(jobs) => match jobs.send(job) {
                Ok(()) => return,
                Err(failed) => failed.0,
            },
            None => job,
        };
        let _ = self.finished_tx.send(job.run());
    }

    /// A finished picture, if one is ready.
    pub fn take(&mut self) -> Option<Loaded> {
        let loaded = self.finished.try_recv().ok()?;
        self.in_flight = self.in_flight.saturating_sub(1);
        Some(loaded)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_workers(name: &str, readers: usize, finished: &Sender<Loaded>) -> Option<Sender<Job>> {
    use std::sync::{Arc, Mutex};
    let (jobs, queue) = channel::<Job>();
    let queue = Arc::new(Mutex::new(queue));
    let mut spawned = 0;
    for index in 0..readers {
        let queue = Arc::clone(&queue);
        let finished = finished.clone();
        let worker = std::thread::Builder::new()
            .name(format!("{name} {index}"))
            .spawn(move || {
                loop {
                    let job = match queue.lock() {
                        Ok(queue) => queue.recv(),
                        Err(_) => return,
                    };
                    let Ok(job) = job else {
                        return;
                    };
                    if finished.send(job.run()).is_err() {
                        return;
                    }
                }
            });
        spawned += usize::from(worker.is_ok());
    }
    (spawned > 0).then_some(jobs)
}

#[cfg(target_arch = "wasm32")]
fn spawn_workers(_name: &str, _readers: usize, _finished: &Sender<Loaded>) -> Option<Sender<Job>> {
    None
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::HdLoader;

    #[test]
    fn a_missing_picture_comes_back_empty_and_the_count_settles() {
        let mut loader = HdLoader::new("HD test");
        let dir = std::env::temp_dir().join("vera20k-hd-loader-test-missing");
        loader.request(7, dir.join("0000000000000007.png"), [4, 2]);
        assert_eq!(loader.in_flight(), 1);
        let loaded = loop {
            if let Some(loaded) = loader.take() {
                break loaded;
            }
            std::thread::yield_now();
        };
        assert_eq!(loaded.key, 7);
        assert!(loaded.rgba.is_none());
        assert_eq!(loader.in_flight(), 0);
    }

    #[test]
    fn a_picture_of_the_wrong_size_is_refused() {
        let dir = std::env::temp_dir().join("vera20k-hd-loader-test-size");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("picture.png");
        image::RgbaImage::new(4, 2).save(&path).unwrap();
        assert_eq!(
            super::read_picture(&path, [4, 2]).map(|rgba| rgba.len()),
            Some(32)
        );
        assert!(super::read_picture(&path, [2, 4]).is_none());
    }

    #[test]
    fn a_pack_ships_webp_twins_under_png_names() {
        let dir = crate::assets::asset_manager::test_support::TestDirectory::new("hd-webp-twin");
        // A lossless 2x1 WebP (libwebp): a red pixel and a half-transparent
        // blue one.
        let webp: [u8; 40] = [
            82, 73, 70, 70, 32, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 76, 19, 0, 0, 0, 47, 1, 0, 0,
            16, 15, 16, 251, 63, 255, 15, 252, 143, 10, 21, 136, 232, 127, 0, 0,
        ];
        std::fs::write(dir.path().join("00000000000000aa.webp"), webp).unwrap();
        std::fs::write(dir.path().join("00000000000000bb.png"), b"png").unwrap();
        std::fs::write(dir.path().join("00000000000000bb.webp"), webp).unwrap();
        // The readers take the PNG name and find the twin themselves.
        let png = dir.path().join("00000000000000aa.png");
        assert_eq!(
            super::resolve(&png),
            Some(dir.path().join("00000000000000aa.webp"))
        );
        assert_eq!(
            super::read_picture(&png, [2, 1]),
            Some(vec![255, 0, 0, 255, 0, 0, 255, 128])
        );
        assert!(super::read_picture(&png, [1, 2]).is_none());
        // The PNG wins where both are; neither: nothing.
        assert_eq!(
            super::resolve(&dir.path().join("00000000000000bb.png")),
            Some(dir.path().join("00000000000000bb.png"))
        );
        assert!(super::resolve(&dir.path().join("00000000000000cc.png")).is_none());
        assert!(super::read_picture(&dir.path().join("00000000000000cc.png"), [2, 1]).is_none());
    }

    #[test]
    fn a_prepared_request_comes_back_prepared_and_a_missing_one_empty() {
        let dir = std::env::temp_dir().join("vera20k-hd-loader-test-prepared");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("picture.png");
        image::RgbaImage::from_pixel(4, 2, image::Rgba([1, 2, 3, 4]))
            .save(&path)
            .unwrap();
        let mut loader = HdLoader::new("HD test");
        let prepare = || -> super::Prepare {
            Box::new(|rgba| rgba.map(|rgba| vec![rgba[0]; rgba.len() / 2]))
        };
        loader.request_prepared(1, path, [4, 2], prepare());
        loader.request_prepared(2, dir.join("missing.png"), [4, 2], prepare());
        let mut back = Vec::new();
        while back.len() < 2 {
            match loader.take() {
                Some(loaded) => back.push((loaded.key, loaded.rgba)),
                None => std::thread::yield_now(),
            }
        }
        back.sort_by_key(|(key, _)| *key);
        assert_eq!(back, vec![(1, Some(vec![1; 16])), (2, None)]);
        assert_eq!(loader.in_flight(), 0);
    }

    #[test]
    fn scaled_reader_distinguishes_4x_from_2x_and_rejects_other_sizes() {
        let dir = std::env::temp_dir().join("vera20k-hd-loader-test-scaled");
        std::fs::create_dir_all(&dir).unwrap();
        let p4 = dir.join("four.png");
        let p2 = dir.join("two.png");
        let p3 = dir.join("three.png");
        image::RgbaImage::from_pixel(16, 8, image::Rgba([9, 8, 7, 255]))
            .save(&p4)
            .unwrap();
        image::RgbaImage::from_pixel(8, 4, image::Rgba([1, 2, 3, 255]))
            .save(&p2)
            .unwrap();
        image::RgbaImage::from_pixel(12, 6, image::Rgba([4, 5, 6, 255]))
            .save(&p3)
            .unwrap();
        assert_eq!(super::read_picture_header_size(&p4), Some([16, 8]));
        let (s4, b4) = super::read_picture_scaled(&p4, [4, 2], &[4, 2]).unwrap();
        assert_eq!((s4, b4.len()), (4, 16 * 8 * 4));
        let (s2, b2) = super::read_picture_scaled(&p2, [4, 2], &[4, 2]).unwrap();
        assert_eq!((s2, b2.len()), (2, 8 * 4 * 4));
        assert!(super::read_picture_scaled(&p3, [4, 2], &[4, 2]).is_none());
    }
}
