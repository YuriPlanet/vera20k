//! HD map previews: a sharp picture of the whole map in the Skirmish, LAN and
//! online setup screens' preview boxes, drawn by VERA's own tactical renderer.
//! VERA-only; gamemd shows the map's own `[PreviewPack]` picture, which shows
//! when Options' HD Map Previews is off or a map's picture cannot be drawn.
//! While the picture is drawn the box shows the map's own preview, or black
//! in the picture's place for a map without one.
//!
//! The first time a map is shown, the menus start a hidden run of this
//! executable (`--map-picture`, [`session`]) that loads the map as a quiet
//! Battle, draws its battlefield where the map's own preview shows it
//! ([`placement`]), marks its ore yellow and its gems purple as map library
//! previews do, and writes a PNG to `MapPreviews/<generation>/<sha256>.png`
//! in the settings folder ([`pictures`]). The picture is kept by the map's
//! SHA-256, so every map with the same bytes, under any name, shares it; one
//! that does not decode is removed ([`read_kept_png`]), so a run can draw it
//! again.
//! Every later build shows it until the pictures' version changes, so a new
//! build never waits for it; each game folder keeps its own
//! ([`generation_folder`]). Showing the
//! preview's place in the preview's shape lets the menus fit the picture in
//! the very rectangle the preview fills, so the map and its start markers
//! stay put when the picture replaces the preview there.
//!
//! The run is a separate process because loading a map changes process-wide
//! tables a live game must not see, and it keeps the menus responsive.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

pub mod canvas;
mod pictures;
pub mod placement;

pub use pictures::{MapPictures, drawing_map, stop_for_exit};

/// The switch that starts a hidden map-picture run.
const FLAG: &str = "--map-picture";
/// Android: where the menus leave a request for the `:mappic` helper,
/// relative to the app's folder, which both processes take as their working
/// directory (`entry::adopt_android_data_dir`): the arguments a desktop run is
/// started with ([`MapPictureRequest::run_args`]), one to a line. The helper
/// deletes it once it holds its lock ([`take_request_file`]).
pub const HELPER_REQUEST: &str = "tmp/mappic-request";
/// Android: the lock a helper holds until its process ends
/// ([`hold_helper_lock`]).
const HELPER_LOCK: &str = "tmp/mappic.lock";
/// The longest a run lives, however it hangs: past it the run ends itself,
/// so no run outlives the game that started it for long.
const LIFETIME: std::time::Duration = std::time::Duration::from_secs(150);
/// Hex digits naming a pictures folder ([`generation_folder`]).
const GENERATION_LEN: usize = 16;
/// The pictures' version. Bump it when a change to how VERA draws a picture
/// (its framing, size or marks) should redraw the pictures kept so far;
/// until then every build shows them.
const PICTURE_VERSION: u32 = 2;

/// One hidden run's job: `vera20k --map-picture <map> --sha256 <hex> --output
/// <png>`, and for tools/map_render.py `--area view`, `--max-size <w>x<h>` and
/// with `--area view` `--markers <json>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapPictureRequest {
    /// The map as the menus name it, or a path, found the way a game finds it.
    map: String,
    /// The SHA-256 of the map's bytes when the menus asked; other bytes draw
    /// nothing.
    sha256: String,
    /// Where the PNG goes.
    output: PathBuf,
    area: PictureArea,
    /// The largest picture; the menus' [`canvas::MAX_PICTURE`] unless asked.
    max_size: (u32, u32),
    /// Where the start markers' JSON goes, when asked ([`session`]).
    markers: Option<PathBuf>,
    /// The parent game's temporary mod files, borrowed for this picture.
    pub prepared_mod: Option<PathBuf>,
    /// Whether the target map or active mod is encrypted and needs the
    /// parent's content decoder handed over on stdin.
    #[cfg(not(target_os = "android"))]
    pub(crate) needs_decoder: bool,
}

/// The world rectangle a picture shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureArea {
    /// Where the map's own preview shows the map ([`placement`]), in the
    /// preview's shape; when it matches no place, `[Header]`'s preview
    /// rectangle, over which the setup screens place the start markers, or
    /// on a map without one all the camera can show.
    Preview,
    /// All the camera can show (`--area view`).
    View,
}

impl MapPictureRequest {
    /// The menus' request: the preview's place at their largest size.
    fn for_menus(map: String, sha256: String, output: PathBuf) -> Self {
        Self {
            map,
            sha256,
            output,
            area: PictureArea::Preview,
            max_size: canvas::MAX_PICTURE,
            markers: None,
            prepared_mod: None,
            #[cfg(not(target_os = "android"))]
            needs_decoder: false,
        }
    }
}

impl MapPictureRequest {
    /// The map as the menus name it.
    pub fn map(&self) -> &str {
        &self.map
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub fn area(&self) -> PictureArea {
        self.area
    }

    pub fn max_size(&self) -> (u32, u32) {
        self.max_size
    }

    pub fn output(&self) -> &Path {
        &self.output
    }

    pub fn markers(&self) -> Option<&Path> {
        self.markers.as_deref()
    }

    /// The mod a run draws with: the switch it was started with, or with
    /// `--prepared-mod` the selected mod's files its parent game prepared,
    /// borrowed for this picture.
    pub fn take_mod_switch(
        &mut self,
        switch: Option<crate::app::mods::ModSwitch>,
    ) -> Result<Option<crate::app::mods::ModSwitch>> {
        use crate::app::mods::ModSwitch;
        let Some(prepared) = self.prepared_mod.take() else {
            return Ok(switch);
        };
        let Some(ModSwitch::Use(folder)) = switch else {
            bail!("--prepared-mod needs a selected mod");
        };
        Ok(Some(ModSwitch::Picture { folder, prepared }))
    }
}

/// Android: draw `request` with the `:mappic` helper process, which reads it
/// from [`HELPER_REQUEST`] with the game's mod switch (`Mods::child_args`) and
/// runs the hidden map-picture run.
pub fn start_helper(request: &MapPictureRequest, mod_args: &[OsString]) -> Result<()> {
    let path = Path::new(HELPER_REQUEST);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let ra2 = crate::util::ra2_launch::enabled();
    write_request_file(path, &request.run_args(mod_args, ra2))?;
    ensure!(
        crate::util::mappic::start(),
        "the map-picture helper could not be started"
    );
    Ok(())
}

/// A run's arguments for the Android helper, one to a line.
fn write_request_file(path: &Path, args: &[OsString]) -> Result<()> {
    let mut text = String::new();
    for arg in args {
        let arg = arg
            .to_str()
            .context("a map-picture argument is not valid UTF-8")?;
        ensure!(
            !arg.contains(['\n', '\r']),
            "a map-picture argument holds a line break"
        );
        text.push_str(arg);
        text.push('\n');
    }
    std::fs::write(path, text).with_context(|| format!("write {}", path.display()))
}

/// Take the arguments the menus left for the helper ([`write_request_file`]):
/// read them and delete the file, so the menus can tell this helper's end
/// ([`helper_done_with_request`]). The helper holds its lock first.
pub fn take_request_file(path: &Path) -> Result<Vec<OsString>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    if let Err(error) = std::fs::remove_file(path) {
        // The menus then see this helper's end only by its picture or their
        // time limit.
        log::warn!(
            "The map-picture helper cannot take {}: {error}",
            path.display()
        );
    }
    Ok(text.lines().map(OsString::from).collect())
}

/// Android: hold the helper lock for the rest of this process's life. The
/// system lets go of it when the process ends, and only then do the menus
/// start the next helper ([`helper_ended`]): a start that reached this process
/// while it ended would run in it and be lost with it.
pub fn hold_helper_lock() {
    match open_helper_lock().and_then(|file| file.lock().map(|()| file)) {
        // Never closed: the lock lasts as long as the process.
        Ok(file) => std::mem::forget(file),
        Err(error) => log::warn!("The map-picture helper cannot hold {HELPER_LOCK}: {error}"),
    }
}

/// Android: whether the helper started for the last request is over, with or
/// without a picture: it took the request ([`take_request_file`]) while it
/// held its lock, and the lock is free again.
pub fn helper_done_with_request() -> bool {
    !Path::new(HELPER_REQUEST).exists() && helper_ended()
}

/// Android: whether no helper process lives, so a start makes a fresh one
/// ([`hold_helper_lock`]).
pub fn helper_ended() -> bool {
    match open_helper_lock() {
        Ok(file) => !matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
        // No helper made it yet; and a lock that fails otherwise must not stop
        // the pictures for good.
        Err(_) => true,
    }
}

fn open_helper_lock() -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(HELPER_LOCK)
}

/// Whether these process arguments start a map-picture run. Checked before
/// anything else so the run logs to its own file.
pub fn is_invocation<I>(args: I) -> bool
where
    I: IntoIterator<Item = OsString>,
{
    args.into_iter().next().is_some_and(|arg| arg == FLAG)
}

/// End this run after [`LIFETIME`], whatever it is doing then. The run's own
/// time limit is checked only between frames, after the map has loaded.
pub fn watch_lifetime() {
    std::thread::spawn(|| {
        std::thread::sleep(LIFETIME);
        log::error!("The map picture run ran for {LIFETIME:?}; ending it");
        log::logger().flush();
        std::process::exit(3);
    });
}

/// The run's arguments, flag first, as the menus write them.
pub fn parse_args(args: Vec<OsString>) -> Result<MapPictureRequest> {
    let mut args = args.into_iter();
    ensure!(
        args.next().as_deref() == Some(OsStr::new(FLAG)),
        "a map-picture run starts with {FLAG}"
    );
    let map = args
        .next()
        .context("missing map after --map-picture")?
        .into_string()
        .map_err(|_| anyhow::anyhow!("the map name is not valid UTF-8"))?;
    let (mut sha256, mut output, mut area, mut max_size, mut markers, mut prepared_mod) =
        (None, None, None, None, None, None);
    while let Some(flag) = args.next() {
        // The parent's RA2 mode (`pictures::start`), which
        // `util::ra2_launch::configure` has already read.
        if flag.eq_ignore_ascii_case("-ra2") {
            continue;
        }
        let value = args
            .next()
            .with_context(|| format!("missing value after {}", flag.to_string_lossy()))?;
        let slot = match flag.to_str() {
            Some("--sha256") => &mut sha256,
            Some("--output") => &mut output,
            Some("--area") => &mut area,
            Some("--max-size") => &mut max_size,
            Some("--markers") => &mut markers,
            Some("--prepared-mod") => &mut prepared_mod,
            _ => bail!("unknown map-picture option {}", flag.to_string_lossy()),
        };
        ensure!(
            slot.replace(value).is_none(),
            "duplicate map-picture option {}",
            flag.to_string_lossy()
        );
    }
    let sha256 = sha256
        .context("missing --sha256")?
        .into_string()
        .map_err(|_| anyhow::anyhow!("--sha256 is not valid UTF-8"))?;
    ensure!(
        crate::map::source::valid_source_sha256(&sha256),
        "--sha256 is not a SHA-256"
    );
    let area = match area.as_ref().map(|area| area.to_str()) {
        None | Some(Some("preview")) => PictureArea::Preview,
        Some(Some("view")) => PictureArea::View,
        Some(_) => bail!("--area is preview or view"),
    };
    // The markers' JSON describes the whole drawing, which only a view keeps.
    ensure!(
        markers.is_none() || area == PictureArea::View,
        "--markers needs --area view"
    );
    let max_size = match max_size {
        None => canvas::MAX_PICTURE,
        Some(size) => size
            .to_str()
            .and_then(|size| size.split_once('x'))
            .and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)))
            .filter(|&(width, height): &(u32, u32)| width > 0 && height > 0)
            .context("--max-size is <width>x<height>")?,
    };
    Ok(MapPictureRequest {
        map,
        sha256,
        output: output.context("missing --output")?.into(),
        area,
        max_size,
        markers: markers.map(PathBuf::from),
        prepared_mod: prepared_mod.map(PathBuf::from),
        #[cfg(not(target_os = "android"))]
        needs_decoder: false,
    })
}

impl MapPictureRequest {
    fn args(&self) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            FLAG.into(),
            self.map.clone().into(),
            "--sha256".into(),
            self.sha256.clone().into(),
            "--output".into(),
            self.output.clone().into(),
        ];
        if self.area == PictureArea::View {
            args.extend(["--area".into(), "view".into()]);
        }
        if self.max_size != canvas::MAX_PICTURE {
            let (width, height) = self.max_size;
            args.extend(["--max-size".into(), format!("{width}x{height}").into()]);
        }
        if let Some(markers) = &self.markers {
            args.extend(["--markers".into(), markers.clone().into()]);
        }
        if let Some(prepared) = &self.prepared_mod {
            args.extend(["--prepared-mod".into(), prepared.clone().into()]);
        }
        args
    }

    /// The whole run the menus start: its own arguments, by which it is known
    /// ([`is_invocation`]), then the switch that gives it the game's mod
    /// (`Mods::child_args`), which start-up takes out first, and with `ra2`
    /// the game's edition (`util::ra2_launch::enabled`): RA2 Mode reads other
    /// rules and theaters.
    pub fn run_args(&self, mod_args: &[OsString], ra2: bool) -> Vec<OsString> {
        let mut args = self.args();
        args.extend_from_slice(mod_args);
        if ra2 {
            args.push("-ra2".into());
        }
        args
    }
}

/// Where a map's picture is kept in its build's folder.
fn picture_path(folder: &Path, sha256: &str) -> PathBuf {
    folder.join(format!("{sha256}.png"))
}

/// The folder in `pictures` for the [`PICTURE_VERSION`] pictures of maps
/// drawn with the art in `ra2_dir`, under the mod in `mod_dir` when one is in
/// use and in RA2 Mode when it is on (`util::ra2_launch`): every build of
/// that version shares it, and another game folder, mod or mode draws its own. The folders of other versions, game folders and mods,
/// which this run never shows, are removed.
fn generation_folder(pictures: &Path, ra2_dir: &Path, mod_dir: Option<&Path>) -> PathBuf {
    let mut key = format!("{PICTURE_VERSION}\0{}", ra2_dir.to_string_lossy());
    if let Some(mod_dir) = mod_dir {
        key.push('\0');
        key.push_str(&mod_dir.to_string_lossy());
    }
    if crate::util::ra2_launch::enabled() {
        key.push_str("\0ra2");
    }
    let name = crate::util::sha256::sha256_hex(key.as_bytes())[..GENERATION_LEN].to_owned();
    for entry in std::fs::read_dir(pictures).into_iter().flatten().flatten() {
        let other = entry.file_name().to_str().is_some_and(|other| {
            other != name
                && other.len() == GENERATION_LEN
                && other.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
        if other
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Err(error) = std::fs::remove_dir_all(entry.path())
        {
            log::debug!("Could not remove {}: {error}", entry.path().display());
        }
    }
    pictures.join(name)
}

/// Write packed RGB as a PNG, whole or not at all.
pub fn write_png(path: &Path, width: u32, height: u32, rgb: &[u8]) -> Result<()> {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        rgb,
        width,
        height,
        image::ExtendedColorType::Rgb8,
    )?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).with_context(|| format!("create {}", folder.display()))?;
    }
    let part = path.with_extension(format!("png.{}.part", std::process::id()));
    std::fs::write(&part, &png).with_context(|| format!("write {}", part.display()))?;
    if let Err(error) = std::fs::rename(&part, path) {
        let _ = std::fs::remove_file(&part);
        return Err(error).with_context(|| format!("keep {}", path.display()));
    }
    Ok(())
}

/// A kept picture as RGBA, or None when it is missing or unreadable.
fn read_png(path: &Path) -> Option<crate::map::preview::DecodedPreview> {
    let bytes = std::fs::read(path).ok()?;
    decode_png(path, &bytes)
}

/// [`read_png`] for the menus' look at a map's kept picture, which removes a
/// file that does not decode, so it is read, and warned about, once: a run the
/// menus ask for next starts without it, and neither the Android helper's
/// polls nor the menus' later looks find it. Runs write whole pictures or none
/// ([`write_png`]), so such a file is never one a run is writing.
fn read_kept_png(path: &Path) -> Option<crate::map::preview::DecodedPreview> {
    let bytes = std::fs::read(path).ok()?;
    let picture = decode_png(path, &bytes);
    if picture.is_none() {
        match std::fs::remove_file(path) {
            Ok(()) => log::info!("Removed the unreadable map picture {}", path.display()),
            Err(error) => log::debug!("Could not remove {}: {error}", path.display()),
        }
    }
    picture
}

/// `bytes`, read from the picture at `path`, as RGBA.
fn decode_png(path: &Path, bytes: &[u8]) -> Option<crate::map::preview::DecodedPreview> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .inspect_err(|error| log::warn!("Unreadable map picture {}: {error}", path.display()))
        .ok()?
        .into_rgba8();
    Some(crate::map::preview::DecodedPreview {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn a_kept_picture_that_does_not_decode_is_removed_and_a_good_one_stays() {
        let root = tempfile::tempdir().unwrap();
        let corrupt = root.path().join("corrupt.png");
        std::fs::write(&corrupt, b"\x89PNG\r\n\x1a\n").unwrap();
        assert!(read_kept_png(&corrupt).is_none());
        assert!(!corrupt.exists(), "removed, so not read again");

        let good = root.path().join("good.png");
        write_png(&good, 1, 1, &[10, 20, 30]).unwrap();
        let picture = read_kept_png(&good).expect("a whole picture reads");
        assert_eq!((picture.width, picture.height), (1, 1));
        assert!(good.exists());

        assert!(read_kept_png(&root.path().join("missing.png")).is_none());
    }

    #[test]
    fn run_arguments_round_trip_and_refuse_a_bad_digest() {
        let menus = MapPictureRequest::for_menus(
            "8_Normandy_2054.yrm".into(),
            "a".repeat(64),
            PathBuf::from("MapPreviews").join("x.png"),
        );
        let args = menus.args();
        assert_eq!(args.len(), 6, "the menus ask for nothing more");
        assert!(is_invocation(args.clone()));
        assert_eq!(parse_args(args.clone()).unwrap(), menus);
        // A parent in RA2 Mode adds its switch (`MapPictureRequest::run_args`).
        let mut ra2 = args.clone();
        ra2.push("-ra2".into());
        assert_eq!(parse_args(ra2).unwrap(), menus);
        let tool = MapPictureRequest {
            area: PictureArea::View,
            max_size: (1200, 1200),
            markers: Some(PathBuf::from("markers.json")),
            prepared_mod: Some(PathBuf::from("prepared files")),
            ..menus
        };
        assert_eq!(parse_args(tool.args()).unwrap(), tool);
        let preview_markers = MapPictureRequest {
            area: PictureArea::Preview,
            ..tool
        };
        assert!(parse_args(preview_markers.args()).is_err());

        let mut bad = args;
        bad[3] = "not-a-digest".into();
        assert!(parse_args(bad).is_err());
    }

    /// The Android helper reads the run the menus asked for with their mod's
    /// prepared files and in their edition, as a desktop run gets them.
    #[test]
    fn a_helper_request_keeps_the_menus_mod_and_edition() {
        use crate::app::mods::ModSwitch;
        let folder =
            std::env::temp_dir().join(format!("vera20k-mappic-request-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("mappic-request");
        let menus = MapPictureRequest::for_menus(
            "8_Normandy_2054.yrm".into(),
            "a".repeat(64),
            PathBuf::from("MapPreviews").join("x.png"),
        );
        let prepared = PathBuf::from("files/Mods/prepared");
        let asked = MapPictureRequest {
            prepared_mod: Some(prepared.clone()),
            ..menus.clone()
        };
        let args = asked.run_args(&["--mod".into(), "Big Mod".into()], true);
        write_request_file(&path, &args).unwrap();

        let read = take_request_file(&path).unwrap();
        assert!(read.iter().any(|arg| arg == "-ra2"), "RA2 Mode was lost");
        let (switch, rest) = crate::app::mods::take_switch(read).unwrap();
        let mut request = parse_args(rest).unwrap();
        assert_eq!(
            request.take_mod_switch(switch).unwrap(),
            Some(ModSwitch::Picture {
                folder: "Big Mod".into(),
                prepared,
            })
        );
        assert_eq!(request, menus);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// The helper deletes the request it takes: a request gone and the lock
    /// free is how the menus tell a helper that ended without a picture from
    /// one not started yet.
    #[test]
    fn the_helper_takes_its_request() {
        let folder =
            std::env::temp_dir().join(format!("vera20k-mappic-take-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("mappic-request");
        let args = vec![OsString::from(FLAG), OsString::from("a.map")];
        write_request_file(&path, &args).unwrap();

        assert_eq!(take_request_file(&path).unwrap(), args);
        assert!(
            !path.exists(),
            "the request stayed for the menus to wait on"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn each_picture_version_and_game_folder_keeps_its_own_pictures() {
        let pictures =
            std::env::temp_dir().join(format!("vera20k-map-pictures-{}", std::process::id()));
        // Version 1 of the same game's pictures predates ice shading.
        let older = pictures.join("15dae2fa124079a9");
        let not_ours = pictures.join("Notes");
        std::fs::create_dir_all(&older).unwrap();
        std::fs::create_dir_all(&not_ours).unwrap();
        let folder = generation_folder(&pictures, Path::new("/games/yr"), None);
        // Named by the pictures' version 2 and the game folder alone, so
        // every build of that version shows the same pictures.
        assert_eq!(folder, pictures.join("932cd6eb52ab97bd"));
        assert!(!older.exists(), "another version's pictures stayed");
        assert_ne!(
            folder,
            generation_folder(&pictures, Path::new("/games/modded"), None)
        );
        // A mod draws with its own art.
        assert_ne!(
            folder,
            generation_folder(
                &pictures,
                Path::new("/games/yr"),
                Some(Path::new("/mods/a"))
            )
        );
        assert!(not_ours.exists());
        std::fs::remove_dir_all(&pictures).unwrap();
    }
}
