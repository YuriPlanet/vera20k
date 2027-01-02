//! Movie replacements (docs/en/webm-movies.md) share the Bink movie's
//! lookup in loose files and mounted MIX archives. Try WebM, then MP4 on
//! desktop, then the original Bink. The browser plays only the original.

use std::sync::Arc;

use crate::assets::asset_manager::{AssetStore, RoomIniSources};
use crate::assets::av1_decode::Av1Decoder;
use crate::assets::bink_file::BinkFile;
use crate::assets::error::AssetError;
use crate::assets::webm_file::WebmMovie;

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub mod h264;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
use h264::{MAX_MP4_BYTES, Mp4Movie};

/// A movie ready for the playback surface.
pub enum MovieMedia {
    Bink(BinkFile),
    Webm(WebmMovie),
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    Mp4(Mp4Movie),
}

impl MovieMedia {
    /// The file actually selected after trying the available replacements.
    pub fn extension(&self) -> &'static str {
        match self {
            Self::Bink(_) => "bik",
            Self::Webm(_) => Replacement::Webm.extension(),
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::Mp4(_) => Replacement::Mp4.extension(),
        }
    }

    pub fn width(&self) -> u32 {
        match self {
            Self::Bink(file) => file.header.width,
            Self::Webm(movie) => movie.width,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::Mp4(movie) => movie.width,
        }
    }

    pub fn height(&self) -> u32 {
        match self {
            Self::Bink(file) => file.header.height,
            Self::Webm(movie) => movie.height,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::Mp4(movie) => movie.height,
        }
    }

    pub fn fps_num(&self) -> u32 {
        match self {
            Self::Bink(file) => file.header.fps_num,
            Self::Webm(movie) => movie.fps_num,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::Mp4(movie) => movie.fps_num,
        }
    }

    pub fn fps_den(&self) -> u32 {
        match self {
            Self::Bink(file) => file.header.fps_den,
            Self::Webm(movie) => movie.fps_den,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::Mp4(movie) => movie.fps_den,
        }
    }

    pub fn frame_count(&self) -> usize {
        match self {
            Self::Bink(file) => file.frame_index.len(),
            Self::Webm(movie) => movie.frame_count(),
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::Mp4(movie) => movie.frame_count,
        }
    }
}

/// The same preference order applies to named movies and HD copies of
/// the menu movie, whose names are hashes of the original Bink file.
pub const REPLACEMENTS: &[Replacement] = &[
    #[cfg(not(target_arch = "wasm32"))]
    Replacement::Webm,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    Replacement::Mp4,
];

#[derive(Clone, Copy)]
pub enum Replacement {
    Webm,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    Mp4,
}

impl Replacement {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Webm => "webm",
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::Mp4 => "mp4",
        }
    }

    /// Replace only a trailing .bik, preserving a bare name or other suffix.
    pub(super) fn name(self, file_name: &str) -> String {
        let stem = file_name
            .rsplit_once('.')
            .filter(|(_, extension)| extension.eq_ignore_ascii_case("bik"))
            .map_or(file_name, |(stem, _)| stem);
        format!("{stem}.{}", self.extension())
    }

    fn available(self) -> bool {
        match self {
            Self::Webm => true,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::Mp4 => Mp4Movie::available(),
        }
    }

    /// Require the first picture before giving up the fallback movie.
    pub fn open(self, bytes: &[u8]) -> Result<MovieMedia, AssetError> {
        match self {
            Self::Webm => {
                let movie = WebmMovie::parse(Arc::from(bytes))?;
                let mut decoder = Av1Decoder::new(movie.width, movie.height)?;
                decoder.decode_frame(movie.video_packet(0)?)?;
                Ok(MovieMedia::Webm(movie))
            }
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::Mp4 => Mp4Movie::open(bytes).map(MovieMedia::Mp4),
        }
    }

    fn open_asset<Room: RoomIniSources>(
        self,
        assets: &AssetStore<Room>,
        name: &str,
    ) -> Result<Option<(MovieMedia, String)>, AssetError> {
        let file = match self {
            Self::Webm => assets.get_with_source_ref(name),
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Self::Mp4 => {
                // Avoid keeping a large loose-file snapshot when the decoder is absent.
                if !assets.contains(name) {
                    return Ok(None);
                }
                if !Mp4Movie::available() {
                    return Err(AssetError::Mp4MovieError {
                        reason: "ffmpeg and ffprobe unavailable".into(),
                    });
                }
                assets
                    .resolve_ref_bounded(name, MAX_MP4_BYTES)?
                    .map(|file| (file.bytes, file.source_archive))
            }
        };
        let Some((bytes, source)) = file else {
            return Ok(None);
        };
        Ok(Some((self.open(bytes)?, source.to_owned())))
    }
}

/// Check catalogs and decoder availability without reading or decoding a
/// movie. Only look for an external decoder if its movie is installed.
pub fn movie_installed<Room: RoomIniSources>(assets: &AssetStore<Room>, file_name: &str) -> bool {
    assets.contains(file_name)
        || REPLACEMENTS
            .iter()
            .any(|format| assets.contains(&format.name(file_name)) && format.available())
}

/// Open a movie and report the archive it came from. A broken replacement
/// lets the next candidate play. Return None only if none was installed.
pub fn open_movie<Room: RoomIniSources>(
    assets: &AssetStore<Room>,
    file_name: &str,
) -> Option<Result<(MovieMedia, String), AssetError>> {
    let mut replacement_err = None;
    for &format in REPLACEMENTS {
        let name = format.name(file_name);
        match format.open_asset(assets, &name) {
            Ok(None) => continue,
            Ok(Some((media, source))) => {
                log::info!(
                    "Movie {file_name} plays from {name} ({source}): {}x{} at {}/{} fps, {} frames",
                    media.width(),
                    media.height(),
                    media.fps_num(),
                    media.fps_den(),
                    media.frame_count(),
                );
                return Some(Ok((media, source)));
            }
            Err(err) => {
                log::warn!("Skipping movie {name}: {err}");
                replacement_err = Some(err);
            }
        }
    }
    let Some((bytes, source)) = assets.get_with_source_ref(file_name) else {
        return replacement_err.map(Err);
    };
    Some(BinkFile::parse(Arc::from(bytes)).map(|file| (MovieMedia::Bink(file), source.to_string())))
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;
    use crate::assets::asset_manager::AssetManager;

    /// `tests/fixtures/webm/solid_sine.webm` with its first AV1 packet
    /// overwritten by 0xFF: it still parses, but no AV1 decoder can show its
    /// first picture.
    fn undecodable_webm() -> Vec<u8> {
        let bytes = crate::test_fixture::bytes("tests/fixtures/webm/solid_sine.webm");
        let movie = WebmMovie::parse(Arc::from(bytes)).unwrap();
        let packet = movie.video_packet(0).unwrap();
        let start = bytes
            .windows(packet.len())
            .position(|window| window == packet)
            .unwrap();
        let mut damaged = bytes.to_vec();
        damaged[start..start + packet.len()].fill(0xFF);
        assert!(WebmMovie::parse(Arc::from(damaged.clone())).is_ok());
        damaged
    }

    /// A synthetic Bink file (`tools/bink_audio_oracle.json`).
    fn bink() -> Vec<u8> {
        let corpus = crate::test_fixture::json("tools/bink_audio_oracle.json");
        crate::test_fixture::unhex(corpus["synthetic"][0]["bik_hex"].as_str().unwrap())
    }

    fn open(files: &[(&str, &[u8])]) -> Option<Result<(MovieMedia, String), AssetError>> {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in files {
            std::fs::write(dir.path().join(name), bytes).unwrap();
        }
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        open_movie(&assets, "TEST.BIK")
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn mp4_catalog_lookup_checks_decoder_availability_without_decoding() {
        assert_eq!(Replacement::Mp4.name("intro.BiK"), "intro.mp4");
        assert_eq!(Replacement::Mp4.name("intro"), "intro.mp4");
        assert_eq!(Replacement::Mp4.name("intro.bk2"), "intro.bk2.mp4");

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("test.Mp4"), b"invalid").unwrap();
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        assert_eq!(movie_installed(&assets, "TEST.BIK"), Mp4Movie::available());
        assert!(!movie_installed(&assets, "MISSING.BIK"));
        assert!(open_movie(&assets, "MISSING.BIK").is_none());
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_rejected_mp4_uses_bink_or_reports_the_failure() {
        let (media, _) = open(&[("test.MP4", &[]), ("TEST.BIK", &bink())])
            .unwrap()
            .unwrap();
        assert!(matches!(media, MovieMedia::Bink(_)));
        assert!(open(&[("TEST.mp4", &[])]).unwrap().is_err());
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn webm_has_priority_over_mp4() {
        let webm = crate::test_fixture::bytes("tests/fixtures/webm/solid_sine.webm");
        let mp4 = crate::test_fixture::bytes("tests/fixtures/h264/solid_sine.mp4");
        let (media, _) = open(&[("TEST.webm", webm), ("TEST.mp4", mp4)])
            .unwrap()
            .unwrap();
        assert!(matches!(media, MovieMedia::Webm(_)));
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    #[ignore = "requires ffmpeg and ffprobe with the fd protocol"]
    fn a_bad_webm_first_frame_lets_mp4_play_before_bink() {
        let mp4 = crate::test_fixture::bytes("tests/fixtures/h264/solid_sine.mp4");
        let (media, source) = open(&[
            ("TEST.webm", &undecodable_webm()),
            ("test.Mp4", mp4),
            ("TEST.BIK", &bink()),
        ])
        .unwrap()
        .unwrap();
        assert!(matches!(media, MovieMedia::Mp4(_)));
        assert!(source.to_ascii_lowercase().ends_with("test.mp4"));
        assert_eq!((media.width(), media.height()), (64, 48));
        assert_eq!(
            (media.fps_num(), media.fps_den(), media.frame_count()),
            (15, 1, 10)
        );
    }

    #[test]
    fn a_webm_twin_whose_first_picture_fails_falls_back_to_bink() {
        let webm = crate::test_fixture::bytes("tests/fixtures/webm/solid_sine.webm");
        let (media, _) = open(&[("TEST.webm", webm), ("TEST.BIK", &bink())])
            .unwrap()
            .unwrap();
        assert!(matches!(media, MovieMedia::Webm(_)), "a good twin plays");

        let (media, _) = open(&[("TEST.webm", &undecodable_webm()), ("TEST.BIK", &bink())])
            .unwrap()
            .unwrap();
        assert!(matches!(media, MovieMedia::Bink(_)), "the Bink file plays");

        let alone = open(&[("TEST.webm", &undecodable_webm())]).unwrap();
        assert!(
            alone.is_err(),
            "without a Bink file the failure is reported"
        );
    }
}
