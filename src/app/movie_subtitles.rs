//! Movie subtitles from `subtitlemd.txt`.
//!
//! BinkMovie_Open `0x00432750` builds a subtitle owner for every Bink movie it
//! opens (`0x006C99D0`): the movie file's name without directory or extension
//! is looked up in `subtitlemd.txt` (`0x006C9B70`), and only when that movie
//! has cues does it allocate the 640x255 subtitle surface. After each
//! BinkDoFrame, `0x00432E40` passes `FrameNum * (60 / fps)` to `0x006C9C60`,
//! which shows every cue whose time has come (`0x006C9D40` draws it) and hides
//! the shown one when its duration has passed; `0x00433270` copies the drawn
//! text's rectangle onto the movie with colour 0 transparent.
//!
//! The file is UTF-16 after a two-byte mark (`0x006C9EC0` reads the mark and
//! only logs when it is not `FEFF`). A movie's cues sit between
//! `BeginMovie <name>` and `EndMovie`; empty lines and lines starting with `;`
//! are skipped. A cue is one `<...>` line of `Key=Value` fields, a value
//! ending at `,` or a space unless it is quoted:
//!
//! ```text
//! BeginMovie ALLIES1
//! <Time=00:00:02:50, Duration=00:00:04:00, Position=14:Center, Color=255:255:0, Text="...">
//! EndMovie
//! ```
//!
//! The English retail file holds only its mark; localized releases fill it.
//! VERA's own language files can bring theirs ([`crate::i18n::subtitle_file`]).
//! VERA also ships proofread English cues for both editions, held as i18n
//! data ([`crate::i18n::builtin_english_subtitles`]): they are the last
//! fallback, so an English install with a mark-only game file still shows
//! dialogue. The two editions name many movies alike with different lines,
//! so each mode reads its own table rather than a merged one.
//!
//! Sources are consulted per movie at descending priority: the interface
//! language's own cues, the selected mod's file, the installation's file,
//! then the built-in English table. A higher source that does not name a
//! movie never hides a lower one. The built-in lines are the retail movies',
//! so a movie the mod brings itself never gets them.

use crate::assets::asset_manager::AssetManager;
use crate::util::native_string::{
    crt_wcstol, crt_wcstoul, wcs_eq_ignore_case, wcs_starts_with_ignore_case, wcstrim,
};

/// The file `Subtitle_LookupByKey` `0x006C9B70` opens through the loose-file
/// and MIX search. YR ships `subtitlemd.txt`; an original-RA2 launch reads the
/// base `subtitle.txt`.
const SUBTITLE_FILE: &str = "subtitlemd.txt";
const SUBTITLE_FILE_RA2: &str = "subtitle.txt";

/// Upper bound on a subtitle table we read. Retail tables are tens of
/// kilobytes; this only guards against a corrupt or oversized file.
const MAX_SUBTITLE_FILE: usize = 16 * 1024 * 1024;

/// The subtitle table one source holds for this launch's edition, and never
/// the other edition's: the two name many movies alike, with other lines.
///
/// `from_mod = false` reads the installation's copy — even when a mod shadows
/// its loose file, `base_asset_candidates` yields the saved installation copy.
/// `from_mod = true` reads the selected mod's copy.
fn source_subtitle_file<'a>(assets: &'a AssetManager, from_mod: bool) -> Option<&'a [u8]> {
    let name = if crate::util::ra2_launch::enabled() {
        SUBTITLE_FILE_RA2
    } else {
        SUBTITLE_FILE
    };
    let table = if from_mod {
        assets.mod_asset_candidates(name, MAX_SUBTITLE_FILE).next()
    } else {
        assets.base_asset_candidates(name, MAX_SUBTITLE_FILE).next()
    };
    table.map(|(bytes, _)| bytes)
}

/// The subtitle surface `0x006C99D0` allocates (`BSurface(640, 255, 2)`).
pub const BAND_WIDTH: i32 = 640;
pub const BAND_HEIGHT: i32 = 255;

/// `0x006CA940` (and its inline copy at `0x006CA00D`) store at most this
/// many units per line.
const LINE_UNITS: usize = 0x400;

const SPACE: u16 = b' ' as u16;
const SEMICOLON: u16 = b';' as u16;
const EQUALS: u16 = b'=' as u16;
const QUOTE: u16 = b'"' as u16;
const COMMA: u16 = b',' as u16;
const COLON: u16 = b':' as u16;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubtitleAlign {
    Left,
    Right,
    Center,
}

/// One `SubTitle` (0x18 bytes) with its constructor's defaults
/// (`0x006C9900`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtitle {
    /// Shown from this movie time, in 1/60 s (+0x0).
    pub time: u32,
    /// Shown for this long, in 1/60 s (+0x4).
    pub duration: u32,
    /// `0xRRGGBB` (+0x8).
    pub color: u32,
    /// One-based text line from the top of the band (+0xC).
    pub line: i32,
    /// (+0x10)
    pub align: SubtitleAlign,
    /// (+0x14); `None` when the cue has no `Text=`.
    pub text: Option<String>,
}

impl Default for Subtitle {
    fn default() -> Self {
        Self {
            time: 0,
            duration: 1200,
            color: 0x00FF_FFFF,
            line: 15,
            align: SubtitleAlign::Center,
            text: None,
        }
    }
}

impl Subtitle {
    /// The cue's colour as bytes.
    pub fn rgb(&self) -> [u8; 3] {
        [
            (self.color >> 16) as u8,
            (self.color >> 8) as u8,
            self.color as u8,
        ]
    }
}

/// The file's units after the mark, a line at a time (`0x006CA940`): up to
/// `\n` or 0x400 stored units, `\r` dropped.
struct Lines<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Lines<'_> {
    /// The next line, and whether the file ended while reading it.
    fn next_line(&mut self) -> (Vec<u16>, bool) {
        let mut line = Vec::new();
        while line.len() < LINE_UNITS {
            let Some(pair) = self.bytes.get(self.pos..self.pos + 2) else {
                return (line, true);
            };
            self.pos += 2;
            let unit = u16::from_le_bytes([pair[0], pair[1]]);
            if unit == u16::from(b'\n') {
                break;
            }
            if unit != u16::from(b'\r') {
                line.push(unit);
            }
        }
        (line, false)
    }
}

/// `movie`'s cues at descending priority: the interface language, the
/// selected mod, the installation, then VERA's built-in English table.
fn cues_for_movie(
    assets: Option<&AssetManager>,
    movie: &str,
    extension: &str,
) -> Option<Vec<Subtitle>> {
    let (mod_file, game_file) = match assets {
        Some(assets) => (
            source_subtitle_file(assets, true),
            source_subtitle_file(assets, false),
        ),
        None => (None, None),
    };
    // Only consult the file that opened. A skipped replacement in the mod
    // must not hide the installation's lines or cause another file read.
    let retail_movie =
        !assets.is_some_and(|assets| assets.mod_supplies(&format!("{movie}.{extension}")));
    cues_from(
        crate::i18n::subtitle_file().as_deref(),
        mod_file,
        game_file,
        retail_movie.then(crate::i18n::builtin_english_subtitles),
        movie,
    )
}

/// The sources in priority order: the interface language's own cues, the
/// selected mod's file, the installation's file, then VERA's built-in English
/// cues for this edition. Each is consulted for `movie`; one that omits it
/// never hides a lower source.
fn cues_from(
    language: Option<&[u8]>,
    mod_file: Option<&[u8]>,
    game: Option<&[u8]>,
    builtin: Option<&[u8]>,
    movie: &str,
) -> Option<Vec<Subtitle>> {
    [language, mod_file, game, builtin]
        .into_iter()
        .flatten()
        .find_map(|file| movie_subtitles(file, movie))
}

/// The cues `0x006C9F10` collects for `movie` (the movie file's name without
/// directory or extension, compared case-insensitively); `None` when the file
/// names no such movie or the movie has no cue.
pub fn movie_subtitles(file: &[u8], movie: &str) -> Option<Vec<Subtitle>> {
    // mbstowcs(name, fname, 0x20)
    let movie: Vec<u16> = movie.encode_utf16().take(0x20).collect();
    let (begin, end) = (wide("BeginMovie"), wide("EndMovie"));
    let mut lines = Lines {
        bytes: file,
        pos: 2,
    };
    loop {
        let (line, ended) = lines.next_line();
        let line = wcstrim(&line);
        if line.is_empty() || line[0] == SEMICOLON {
            if ended {
                return None;
            }
            continue;
        }
        if !wcs_starts_with_ignore_case(line, &begin) {
            continue;
        }
        let Some(space) = line.iter().position(|unit| *unit == SPACE) else {
            continue;
        };
        if wcs_eq_ignore_case(wcstrim(&line[space..]), &movie) {
            break;
        }
    }
    let mut cues = Vec::new();
    loop {
        let (line, ended) = lines.next_line();
        let line = wcstrim(&line);
        if !line.is_empty() && line[0] != SEMICOLON {
            if line[0] == u16::from(b'<') && line.last() == Some(&u16::from(b'>')) {
                let fields = wcstrim(&line[1..line.len() - 1]);
                let mut cue = Subtitle::default();
                if !fields.is_empty() && parse_fields(fields, &mut cue) {
                    cues.push(cue);
                }
            } else if wcs_starts_with_ignore_case(line, &end) {
                break;
            }
        }
        // RESIDUAL: the native cue loop (0x006CA00D) never tests the end of
        // the file, so a movie without EndMovie hangs gamemd; VERA ends the
        // movie's cues there.
        if ended {
            break;
        }
    }
    (!cues.is_empty()).then_some(cues)
}

/// `0x006CA310`: the `Key=Value` fields of one cue. `false` (the cue is
/// dropped) for a field without `=`, an unclosed quote or an empty key;
/// unknown keys are ignored.
fn parse_fields(fields: &[u16], cue: &mut Subtitle) -> bool {
    let mut rest = fields;
    loop {
        let Some(equals) = rest.iter().position(|unit| *unit == EQUALS) else {
            return false;
        };
        let key = wcstrim(&rest[..equals]);
        let after = wcstrim(&rest[equals + 1..]);
        let (value, next) = if after.first() == Some(&QUOTE) {
            let Some(close) = after[1..].iter().position(|unit| *unit == QUOTE) else {
                return false;
            };
            let tail = wcstrim(&after[close + 2..]);
            (
                &after[1..close + 1],
                tail.strip_prefix(&[COMMA]).unwrap_or(tail),
            )
        } else {
            match after.iter().position(|unit| matches!(*unit, COMMA | SPACE)) {
                Some(end) => (&after[..end], &after[end + 1..]),
                None => (after, &[][..]),
            }
        };
        if key.is_empty() {
            return false;
        }
        apply_field(key, value, cue);
        rest = wcstrim(next);
        if rest.is_empty() {
            return true;
        }
    }
}

/// The token table at `0x008421A8`: Time `0x006CA670`, Duration
/// `0x006CA680`, Position `0x006CA6A0`, Color `0x006CA730`, Text
/// `0x006CA7B0`; the first name equal to `key` ignoring case wins.
fn apply_field(key: &[u16], value: &[u16], cue: &mut Subtitle) {
    let is = |name: &str| wcs_eq_ignore_case(key, &wide(name));
    if is("Time") {
        cue.time = clock(value);
    } else if is("Duration") {
        let duration = clock(value);
        if duration > 0 {
            cue.duration = duration;
        }
    } else if is("Position") {
        // `line:align`; without the colon the whole value is the alignment.
        let mut align = value;
        if let Some(colon) = value.iter().position(|unit| *unit == COLON) {
            cue.line = crt_wcstol(&value[..colon], 0);
            align = &value[colon + 1..];
        }
        // Table 0x008421D8: Left 0, Right 1, Center 2; anything else is 2.
        cue.align = if wcs_eq_ignore_case(align, &wide("Left")) {
            SubtitleAlign::Left
        } else if wcs_eq_ignore_case(align, &wide("Right")) {
            SubtitleAlign::Right
        } else {
            SubtitleAlign::Center
        };
    } else if is("Color") {
        // `R:G:B`, each `wcstoul(.., 10)` kept as a byte (0x006C9940).
        let mut parts = colon_fields(value);
        let [r, g, b] = [(); 3].map(|_| parts.next().map_or(0, |part| crt_wcstoul(part, 10)) as u8);
        cue.color = u32::from_be_bytes([0, r, g, b]);
    } else if is("Text") {
        cue.text = Some(String::from_utf16_lossy(value));
    }
}

/// Splits on `:` as the native readers do with successive `wcschr`.
/// RESIDUAL: a missing `:` makes gamemd write through NULL; VERA reads the
/// missing fields as 0.
fn colon_fields(value: &[u16]) -> impl Iterator<Item = &[u16]> {
    value.split(|unit| *unit == COLON)
}

/// `0x006CA5A0`: `HH:MM:SS:CC` (CC in hundredths) from the value's first 11
/// units, in 1/60 s: `CC * 60 / 100 + ((HH * 60 + MM) * 60 + SS) * 60`.
fn clock(value: &[u16]) -> u32 {
    let mut parts = colon_fields(&value[..value.len().min(11)]);
    let [hours, minutes, seconds, hundredths] =
        [(); 4].map(|_| parts.next().map_or(0, |part| crt_wcstoul(part, 10)));
    let whole = hours
        .wrapping_mul(60)
        .wrapping_add(minutes)
        .wrapping_mul(60)
        .wrapping_add(seconds)
        .wrapping_mul(60);
    (hundredths.wrapping_mul(60) / 100).wrapping_add(whole)
}

/// One movie's cues and the one on screen: `0x006C99D0`'s owner (list +0x0,
/// next index +0x4, shown cue +0x8).
pub struct SubtitleTrack {
    cues: Vec<Subtitle>,
    next: usize,
    shown: Option<usize>,
    /// Subtitle ticks per picture, expressed as a ratio.
    ticks_per_frame: (u64, u32),
}

impl SubtitleTrack {
    /// Resolve both the cues and the clock for the file that actually opened.
    pub fn for_movie(
        assets: Option<&AssetManager>,
        movie: &str,
        extension: &str,
        fps_num: u32,
        fps_den: u32,
    ) -> Option<Self> {
        let cues = cues_for_movie(assets, movie, extension)?;
        Self::new(cues, fps_num, fps_den, extension)
    }

    /// RESIDUAL: a movie slower than one frame per second makes gamemd divide
    /// by zero there; VERA shows no subtitles for it.
    fn new(cues: Vec<Subtitle>, fps_num: u32, fps_den: u32, extension: &str) -> Option<Self> {
        if fps_den == 0 || fps_num < fps_den {
            return None;
        }
        let ticks_per_frame = if extension == "mp4" {
            // Only round after scaling the absolute frame number. Rounding
            // each frame would stop the clock entirely above 60 fps.
            (60 * u64::from(fps_den), fps_num)
        } else {
            // Preserve BinkMovie_Open's integer clock (+0x24) for Bink and WebM.
            (u64::from(60 / (fps_num / fps_den)), 1)
        };
        Some(Self {
            cues,
            next: 0,
            shown: None,
            ticks_per_frame,
        })
    }

    /// `0x006C9C60` after BinkDoFrame of the one-based Bink `frame`.
    pub fn advance(&mut self, frame: u32) {
        self.advance_with(frame, |_| {});
    }

    /// `0x006C9C96`: radar movies deliver every due cue to their HUD callback.
    pub fn advance_with(&mut self, frame: u32, mut on_cue: impl FnMut(&Subtitle)) {
        let (num, den) = self.ticks_per_frame;
        let now = (u128::from(frame) * u128::from(num) / u128::from(den)) as u32;
        while self.cues.get(self.next).is_some_and(|cue| cue.time <= now) {
            self.shown = Some(self.next);
            self.next += 1;
            on_cue(&self.cues[self.next - 1]);
        }
        if self
            .shown()
            .is_some_and(|cue| cue.time.wrapping_add(cue.duration) <= now)
        {
            self.shown = None;
        }
    }

    pub fn shown(&self) -> Option<&Subtitle> {
        self.shown.map(|index| &self.cues[index])
    }
}

/// Where `0x006C9D40` draws a cue whose text measures `text_width` wide, and
/// `0x00433270` copies it: relative to the movie's top-left, with the band
/// centred on the movie and bottom-aligned to it.
pub fn text_origin(
    cue: &Subtitle,
    text_width: i32,
    line_height: i32,
    movie_w: i32,
    movie_h: i32,
) -> [i32; 2] {
    let x = match cue.align {
        SubtitleAlign::Left => 0,
        SubtitleAlign::Right => BAND_WIDTH - text_width,
        SubtitleAlign::Center => (BAND_WIDTH - text_width) / 2,
    };
    [
        (movie_w - BAND_WIDTH) / 2 + x,
        movie_h - BAND_HEIGHT + cue.line.wrapping_sub(1).wrapping_mul(line_height),
    ]
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    fn file(text: &str) -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    }

    // A temporary subtitle root that removes itself on drop. Kept local so the
    // test needs no extra crate feature for a shared test-directory helper.
    struct SubtitleRoot(std::path::PathBuf);

    impl SubtitleRoot {
        fn new(label: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let path = std::env::temp_dir().join(format!(
                "vera20k-subtitle-{label}-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).expect("create subtitle test root");
            Self(path)
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.0.join(name), file(text)).expect("write subtitle test file");
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for SubtitleRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_movie_section_yields_its_cues_with_native_defaults() {
        let text = "; comment\r\nBeginMovie OTHER\r\n<Text=\"no\">\r\nEndMovie\r\n\
                    beginmovie  allies1 \r\n\
                    <Time=00:01:02:50, Duration=00:00:04:00, Position=14:Left, Color=255:128:0, Text=\"Hold, then go\">\r\n\
                    <Text=\"defaults\">\r\n\
                    <Time 00:00:01:00>\r\n\
                    ENDMOVIE\r\n<Text=\"after\">\r\n";
        let cues = movie_subtitles(&file(text), "ALLIES1").unwrap();
        assert_eq!(cues.len(), 2, "the field without '=' drops its cue");
        assert_eq!(
            cues[0],
            Subtitle {
                time: (62 * 60) + 30,
                duration: 240,
                color: 0xFF8000,
                line: 14,
                align: SubtitleAlign::Left,
                text: Some("Hold, then go".into()),
            }
        );
        assert_eq!(cues[1].text.as_deref(), Some("defaults"));
        assert_eq!((cues[1].duration, cues[1].line), (1200, 15));
        assert_eq!(cues[1].align, SubtitleAlign::Center);
        assert!(movie_subtitles(&file(text), "SOV01").is_none());
    }

    /// A language's subtitles answer first; a movie they leave out keeps the
    /// game's.
    #[test]
    fn a_languages_subtitles_come_before_the_games() {
        let cue = |movie: &str, text: &str| {
            file(&format!(
                "BeginMovie {movie}\r\n<Text=\"{text}\">\r\nEndMovie\r\n"
            ))
        };
        let language = cue("ALLIES1", "own");
        let game = [cue("ALLIES1", "game"), cue("SOV01", "game")];
        let builtin = file("");
        let text = |movie: &str, game: &[u8]| {
            cues_from(Some(&language), None, Some(game), Some(&builtin), movie).unwrap()[0]
                .text
                .clone()
                .unwrap()
        };
        assert_eq!(text("ALLIES1", &game[0]), "own");
        assert_eq!(text("SOV01", &game[1]), "game");
        assert!(cues_from(None, None, None, Some(&builtin), "ALLIES1").is_none());
    }

    /// The built-in English table is the last source: it answers only when
    /// the language, game and mod files all omit the movie.
    #[test]
    fn a_builtin_english_table_answers_when_others_do_not() {
        let builtin = file("BeginMovie SOV01\r\n<Text=\"builtin\">\r\nEndMovie\r\n");
        let game = file("BeginMovie ALLIES1\r\n<Text=\"game\">\r\nEndMovie\r\n");
        let text = |movie: &str| {
            cues_from(None, None, Some(&game), Some(&builtin), movie).unwrap()[0]
                .text
                .clone()
                .unwrap()
        };
        assert_eq!(text("SOV01"), "builtin");
        assert_eq!(text("ALLIES1"), "game");
        assert!(cues_from(None, None, None, Some(&file("")), "SOV01").is_none());
        assert!(cues_from(None, None, Some(&game), None, "SOV01").is_none());
    }

    /// Sources answer in priority order (language, mod, installation,
    /// built-in), and one that omits a movie never hides a lower source.
    #[test]
    fn sources_fall_through_per_movie_in_priority_order() {
        let cue = |movie: &str, text: &str| {
            file(&format!(
                "BeginMovie {movie}\r\n<Text=\"{text}\">\r\nEndMovie\r\n"
            ))
        };
        let language = cue("ALLIES1", "language");
        let game = cue("ALLIES1", "game");
        let mod_file = cue("ALLIES1", "mod");
        let builtin = file("BeginMovie ALLIES1\r\n<Text=\"builtin\">\r\nEndMovie\r\n");
        let text = |language, mod_file, game, movie| {
            cues_from(language, mod_file, game, Some(&builtin), movie).unwrap()[0]
                .text
                .clone()
                .unwrap()
        };
        // Each higher source wins when it names the movie.
        assert_eq!(
            text(Some(&language), Some(&mod_file), Some(&game), "ALLIES1"),
            "language"
        );
        assert_eq!(text(None, Some(&mod_file), Some(&game), "ALLIES1"), "mod");
        assert_eq!(text(None, None, Some(&game), "ALLIES1"), "game");
        assert_eq!(text(None, None, None, "ALLIES1"), "builtin");
        // A source that omits the movie falls through to the next one.
        let other = cue("OTHER", "other");
        assert_eq!(
            text(Some(&other), Some(&mod_file), Some(&game), "ALLIES1"),
            "mod",
            "language file without the movie must not hide the mod's"
        );
        assert_eq!(
            text(None, Some(&other), Some(&game), "ALLIES1"),
            "game",
            "mod file without the movie must not hide the game's"
        );
        assert_eq!(
            text(None, Some(&other), Some(&other), "ALLIES1"),
            "builtin",
            "game file without the movie must not hide the built-in table"
        );
    }

    /// The two sources are really read from separate places: the installation
    /// keeps its copy when a mod shadows the loose file, and a mod only sees
    /// its own. This guards the `base_asset_candidates` /
    /// `mod_asset_candidates` split `source_subtitle_file` depends on.
    #[test]
    fn installation_and_mod_tables_are_read_from_their_own_roots() {
        crate::util::ra2_launch::set_override(false); // YR: one file, subtitlemd.txt
        let game = SubtitleRoot::new("game");
        let mod_root = SubtitleRoot::new("mod");
        game.write(
            "subtitlemd.txt",
            "BeginMovie A\r\n<Text=\"game\">\r\nEndMovie\r\n",
        );
        mod_root.write(
            "subtitlemd.txt",
            "BeginMovie A\r\n<Text=\"mod\">\r\nEndMovie\r\n",
        );
        let assets = AssetManager::from_loose_roots_with_mod_for_test(game.path(), mod_root.path());

        let line = |bytes: Option<&[u8]>| {
            movie_subtitles(bytes.expect("source has a table"), "A").unwrap()[0]
                .text
                .clone()
                .unwrap()
        };
        // The installation still yields its own copy even though the mod's
        // loose file shadowed it in the winning lookup.
        assert_eq!(line(source_subtitle_file(&assets, false)), "game");
        assert_eq!(line(source_subtitle_file(&assets, true)), "mod");
        // RA2 mode leaves YR's table alone, whoever supplies it.
        crate::util::ra2_launch::set_override(true);
        assert!(source_subtitle_file(&assets, false).is_none());
        assert!(source_subtitle_file(&assets, true).is_none());
        crate::util::ra2_launch::clear_override();
    }

    /// The built-in lines belong to the retail movies: a movie the mod brings
    /// under a retail name does not get them, and its other movies still do.
    #[test]
    fn a_movie_the_mod_brings_gets_no_builtin_lines() {
        crate::util::ra2_launch::set_override(false);
        let game = SubtitleRoot::new("game-movies");
        let mod_root = SubtitleRoot::new("mod-movies");
        game.write("A00_F00E.BIK", "retail");
        let cues = |extension: &str| {
            let assets =
                AssetManager::from_loose_roots_with_mod_for_test(game.path(), mod_root.path());
            cues_for_movie(Some(&assets), "A00_F00E", extension)
        };
        assert!(
            cues("bik").is_some(),
            "the installation's movie keeps its lines"
        );
        for (own, extension) in [
            ("A00_F00E.BIK", "bik"),
            ("a00_f00e.webm", "webm"),
            ("a00_f00e.Mp4", "mp4"),
        ] {
            mod_root.write(own, "mod");
            assert!(cues(extension).is_none(), "{own}");
            if extension != "bik" {
                assert!(cues("bik").is_some(), "fallback after skipping {own}");
            }
            std::fs::remove_file(mod_root.path().join(own)).unwrap();
        }
        crate::util::ra2_launch::clear_override();
    }

    /// The launch's edition picks the built-in table, so RA2 mode never
    /// shows YR's opening line for a shared movie name (and vice versa).
    #[test]
    fn the_edition_selects_its_own_builtin_table() {
        let first = |file: &[u8]| {
            movie_subtitles(file, "A00_F00E").unwrap()[0]
                .text
                .clone()
                .unwrap()
        };
        crate::util::ra2_launch::set_override(false);
        let yr = first(crate::i18n::builtin_english_subtitles());
        crate::util::ra2_launch::set_override(true);
        let ra2 = first(crate::i18n::builtin_english_subtitles());
        crate::util::ra2_launch::clear_override();
        assert!(yr.contains("DEF-CON"), "YR mode reads subtitlemd.txt");
        assert!(ra2.contains("Carville"), "RA2 mode reads subtitle.txt");
    }

    /// The public entry point reaches the i18n-built English table as its
    /// last fallback: with no installation or mod files and English having
    /// no language-owned subtitles, the built-in cues answer, per edition.
    #[test]
    fn cues_for_movie_reaches_builtin_english_per_edition() {
        let first = || {
            cues_for_movie(None, "A00_F00E", "bik").unwrap()[0]
                .text
                .clone()
                .unwrap()
        };
        crate::util::ra2_launch::set_override(false);
        let yr = first();
        crate::util::ra2_launch::set_override(true);
        let ra2 = first();
        crate::util::ra2_launch::clear_override();
        assert!(
            yr.contains("DEF-CON"),
            "YR falls through to the built-in MD table"
        );
        assert!(
            ra2.contains("Carville"),
            "RA2 falls through to the built-in RA2 table"
        );
    }

    /// Both shipped tables are valid UTF-16 with a mark and parse into cues,
    /// and they give the same movie name different lines per edition.
    #[test]
    fn shipped_english_tables_have_distinct_movie_cues() {
        // A00_F00E is the opening cinematic in both editions, with different
        // dialogue: RA2 at the Pentagon, YR at DEF-CON 2. A merged table
        // would cross-wire the two modes.
        crate::util::ra2_launch::set_override(true);
        let ra2 = movie_subtitles(crate::i18n::builtin_english_subtitles(), "A00_F00E").unwrap();
        crate::util::ra2_launch::set_override(false);
        let yr = movie_subtitles(crate::i18n::builtin_english_subtitles(), "A00_F00E").unwrap();
        crate::util::ra2_launch::clear_override();
        assert!(!ra2.is_empty());
        assert!(!yr.is_empty());
        assert_ne!(ra2[0].text, yr[0].text);
        assert!(ra2[0].text.as_deref().unwrap().contains("Carville"));
        assert!(yr[0].text.as_deref().unwrap().contains("DEF-CON"));
    }

    #[test]
    fn mp4_cues_follow_fractional_and_high_frame_rates() {
        for (fps_num, fps_den, frame, time) in [
            (24, 1, 24, 60),
            (30000, 1001, 3000, 6006),
            (120, 1, 120, 60),
        ] {
            let cue = Subtitle {
                time,
                duration: 1,
                ..Subtitle::default()
            };
            let mut track = SubtitleTrack::new(vec![cue], fps_num, fps_den, "mp4").unwrap();
            track.advance(frame - 1);
            assert!(track.shown().is_none());
            track.advance(frame);
            assert!(track.shown().is_some());
        }
    }

    #[test]
    fn the_shown_cue_follows_bink_frame_time() {
        let cue = |time, duration| Subtitle {
            time,
            duration,
            ..Subtitle::default()
        };
        // 15 fps: four ticks per frame.
        let mut track =
            SubtitleTrack::new(vec![cue(8, 8), cue(8, 100), cue(40, 4)], 15, 1, "bik").unwrap();
        track.advance(1);
        assert!(track.shown().is_none());
        // Both cues due at tick 8 are drawn in turn; the later one stays.
        track.advance(2);
        assert_eq!(track.shown().unwrap().duration, 100);
        track.advance(10);
        assert_eq!(track.shown().unwrap().time, 40);
        // Hidden once time + duration has passed, before any later cue.
        track.advance(11);
        assert!(track.shown().is_none());
    }

    #[test]
    fn callbacks_deliver_preload_and_catchup_cues_once() {
        let cue = |time, text: &str| Subtitle {
            time,
            duration: 4,
            text: Some(text.to_owned()),
            ..Subtitle::default()
        };
        let mut track = SubtitleTrack::new(
            vec![cue(0, "first"), cue(8, "second"), cue(8, "third")],
            15,
            1,
            "bik",
        )
        .unwrap();
        let mut delivered = Vec::new();
        track.advance_with(1, |cue| delivered.push(cue.text.clone().unwrap()));
        track.advance_with(1, |cue| delivered.push(cue.text.clone().unwrap()));
        assert_eq!(delivered, ["first"]);
        track.advance_with(3, |cue| delivered.push(cue.text.clone().unwrap()));
        assert_eq!(delivered, ["first", "second", "third"]);
        assert!(
            track.shown().is_none(),
            "expired video overlays still deliver HUD cues"
        );
        track.advance_with(3, |_| panic!("same frame must not repost"));
    }

    #[test]
    fn replay_starts_a_fresh_callback_cursor_and_no_cues_stay_disabled() {
        let bytes = file("BeginMovie RADAR\n<Time=00:00:00:00, Text=\"test\">\nEndMovie");
        for _ in 0..2 {
            let mut track =
                SubtitleTrack::new(movie_subtitles(&bytes, "RADAR").unwrap(), 15, 1, "bik")
                    .unwrap();
            let mut delivered = 0;
            track.advance_with(1, |_| delivered += 1);
            track.advance_with(2, |_| delivered += 1);
            assert_eq!(delivered, 1);
        }
        assert!(movie_subtitles(&bytes, "NO_SUBTITLES").is_none());
        assert!(movie_subtitles(&file(""), "RADAR").is_none());
    }

    #[test]
    fn text_sits_on_its_line_in_the_band_at_the_movie_bottom() {
        let cue = Subtitle {
            line: 14,
            align: SubtitleAlign::Right,
            ..Subtitle::default()
        };
        // 800x600 movie: band at (80, 345); line 14 of 17 px rows.
        assert_eq!(text_origin(&cue, 100, 17, 800, 600), [80 + 540, 345 + 221]);
        let centred = Subtitle::default();
        assert_eq!(text_origin(&centred, 101, 17, 640, 480), [269, 225 + 238]);
    }
}
