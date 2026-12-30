//! The local match history. Its files outlive rotation of diagnostic segments.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::sim::replay::ReplayLog;
use crate::sim::replay::yrrp::{self, Recording, RecordingError, archives::ArchiveError};
use crate::sim::scenario_session::ScenarioGameMode;

pub const AVAILABLE: bool = !cfg!(all(target_arch = "wasm32", target_os = "unknown"));
/// Whether the list has the CnCNet client's recordings: watching one starts
/// another copy of the game (`Restart::Recording`).
const RECORDINGS: bool = cfg!(any(windows, target_os = "macos", target_os = "linux"));
/// Where the CnCNet client keeps its recordings, in the game's folder.
const CLIENT_REPLAYS: &str = "Replays";
/// How many of the matches the game recorded itself are kept and listed.
pub const KEPT_MATCHES: usize = 20;
const HISTORY: &str = "recent";
const RECORDING: &str = "match.json.gz";
type SortKey = (u64, u64, u64);

#[derive(Default)]
pub struct ReplayPage {
    recent: Vec<RecentReplay>,
    result: Option<PathBuf>,
    playing: bool,
    own_copy: bool,
}
impl ReplayPage {
    pub fn entries(&self) -> &[RecentReplay] {
        &self.recent
    }
    /// `game` is the game's folder.
    pub fn open(&mut self, game: Option<&Path>) {
        self.recent = list(Path::new(REPLAYS_DIR), game);
    }
    /// The row of `recording`, which may be named by another path.
    pub fn row_of(&self, recording: &Path) -> Option<usize> {
        let whole = recording.canonicalize().ok()?;
        let same = |row: &RecentReplay| row.path.canonicalize().is_ok_and(|path| path == whole);
        self.recent.iter().position(same)
    }
    pub fn close(&mut self) {
        self.recent.clear();
    }
    pub fn record_result(&mut self, replay: Option<PathBuf>) {
        self.result = replay;
    }
    pub fn result(&self) -> Option<&Path> {
        self.result.as_deref()
    }
    pub fn playing(&self) -> bool {
        self.playing
    }
    pub fn begin_watch(&mut self) {
        self.playing = true;
    }
    /// The page of another copy started this one to watch a CnCNet client's
    /// recording (`Restart::Recording`).
    pub fn begin_watch_in_own_copy(&mut self) {
        self.begin_watch();
        self.own_copy = true;
    }
    /// Leaving the match starts the copy with the page again.
    pub fn watches_in_own_copy(&self) -> bool {
        self.own_copy
    }
    pub fn end_watch(&mut self) {
        self.playing = false;
    }
}

pub const REPLAYS_DIR: &str = "replays";

pub struct RecentReplay {
    pub path: PathBuf,
    /// The map's name, or the file's where the map is not known.
    map: String,
    kind: ReplayKind,
    seconds: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReplayKind {
    Match(ScenarioGameMode),
    /// A CnCNet client's recording.
    Recording,
    /// One whose first part cannot be read. Watching it says why.
    Unreadable,
}

impl RecentReplay {
    pub fn label(&self, strings: &crate::app::strings::Strings) -> String {
        let mode = match self.kind {
            ReplayKind::Match(ScenarioGameMode::Skirmish) => {
                strings.label("GUI:Skirmish", "Skirmish")
            }
            ReplayKind::Match(ScenarioGameMode::Lan) => "LAN".to_owned(),
            ReplayKind::Match(ScenarioGameMode::Wol) => crate::i18n::tr("VERA:ReplayOnline"),
            ReplayKind::Match(_) => String::new(),
            ReplayKind::Recording | ReplayKind::Unreadable => "CnCNet".to_owned(),
        };
        let date = crate::util::time::UNIX_EPOCH
            .checked_add(crate::util::time::Duration::from_secs(self.seconds))
            .map(crate::map::rmg::saved_seeds::system_time_to_file_time)
            .and_then(crate::util::native_file_time::format_file_time_parts)
            .map_or_else(String::new, |(date, time)| format!("{date} {time}  "));
        let map = match self.kind {
            ReplayKind::Unreadable => {
                crate::i18n::tr_fill("VERA:RecordingUnreadable", &[("file", &self.map)])
            }
            _ => self.map.clone(),
        };
        format!("{date}{mode}  {map}")
    }
}

pub fn records_mode(mode: ScenarioGameMode) -> bool {
    matches!(
        mode,
        ScenarioGameMode::Skirmish | ScenarioGameMode::Lan | ScenarioGameMode::Wol
    )
}

/// Whether `path` names a `.vrep` file, which holds a whole match.
pub fn is_packed(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vrep"))
}

/// The active mod is encrypted, and no restart here hands on its decoder: the
/// way back from a recording would lose the mod.
#[derive(Debug, thiserror::Error)]
#[error("a protected mod is active")]
pub struct ProtectedMod;

/// Why a CnCNet client's recording cannot be watched, for the player. None
/// for an error that is not about one.
pub fn recording_problem(error: &anyhow::Error) -> Option<String> {
    use crate::i18n::tr_fill;

    if error.is::<ProtectedMod>() {
        return Some(crate::i18n::tr("VERA:RecordingNeedsPlainGame"));
    }
    if let Some(error) = error.downcast_ref::<ArchiveError>() {
        let texts = [
            ("VERA:RecordingFilesMissing", &error.missing),
            ("VERA:RecordingFilesDiffer", &error.different),
        ]
        .into_iter()
        .filter(|(_, files)| !files.is_empty())
        .map(|(key, files)| {
            let files = files.join(", ");
            tr_fill(key, &[("files", &files), ("client", &error.client)])
        });
        return Some(texts.collect::<Vec<_>>().join("\n"));
    }
    Some(match error.downcast_ref::<RecordingError>()? {
        RecordingError::Io(_) => return None,
        RecordingError::UnknownClient(client) => {
            tr_fill("VERA:RecordingUnknownClient", &[("client", client)])
        }
        RecordingError::UnknownOrder { frame, opcode } => tr_fill(
            "VERA:RecordingUnknownOrder",
            &[
                ("order", &format!("0x{opcode:02X}")),
                ("frame", &frame.to_string()),
            ],
        ),
        error @ (RecordingError::UnsupportedFormat(_)
        | RecordingError::UnsupportedMatch(_)
        | RecordingError::NotPlayable(_)) => tr_fill(
            "VERA:RecordingUnsupported",
            &[("error", &error.to_string())],
        ),
        error @ (RecordingError::NotARecording
        | RecordingError::Truncated(_)
        | RecordingError::TooLarge { .. }
        | RecordingError::Damaged(_)
        | RecordingError::DamagedFrame { .. }
        | RecordingError::MissingClient
        | RecordingError::ConflictingClient) => {
            tr_fill("VERA:RecordingDamaged", &[("error", &error.to_string())])
        }
    })
}

fn modified(path: &Path) -> Option<u64> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(time.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
}

/// The CnCNet client's recordings in `folder`. One that cannot be read stays
/// in the list, by its file's name and time.
fn recordings(folder: &Path) -> Vec<(SortKey, RecentReplay)> {
    let row = |path: PathBuf| {
        let file = || path.file_stem().unwrap_or_default().to_string_lossy();
        let (map, kind, seconds) = match Recording::inspect(&path) {
            Ok(start) if start.map_name.trim().is_empty() => (
                file().into_owned(),
                ReplayKind::Recording,
                start.started_unix,
            ),
            Ok(start) => (start.map_name, ReplayKind::Recording, start.started_unix),
            Err(_) => {
                let seconds = modified(&path).unwrap_or_default();
                (file().into_owned(), ReplayKind::Unreadable, seconds)
            }
        };
        let row = RecentReplay {
            path,
            map,
            kind,
            seconds,
        };
        ((seconds, 0, 0), row)
    };
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| yrrp::is_recording(path) && path.is_file())
        .map(row)
        .collect()
}

/// VERA's folder of replays, and the CnCNet client's where that is another.
fn recording_folders(root: &Path, game: Option<&Path>) -> Vec<PathBuf> {
    let client = game.map(|game| game.join(CLIENT_REPLAYS));
    let same = client
        .as_ref()
        .and_then(|client| client.canonicalize().ok())
        .is_some_and(|client| root.canonicalize().is_ok_and(|root| root == client));
    std::iter::once(root.to_owned())
        .chain(client.filter(|_| !same))
        .collect()
}

pub fn list(root: &Path, game: Option<&Path>) -> Vec<RecentReplay> {
    if !AVAILABLE {
        return Vec::new();
    }
    // A match writes one `.vrep` file. Older builds stored plain and
    // compressed segments, and a history copy that takes precedence over them.
    // A converted recording has any name, so its file time orders it.
    let mut imported: Vec<(SortKey, PathBuf)> = Vec::new();
    let mut candidates: BTreeMap<_, _> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            if let Some(key) = segment_age(entry.file_name().to_str()?) {
                let file = entry.file_type().ok()?.is_file();
                return file.then(|| (key, entry.path()));
            }
            if is_packed(&entry.path()) {
                if entry.file_type().ok()?.is_file() {
                    let modified = entry
                        .metadata()
                        .ok()?
                        .modified()
                        .ok()?
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()?
                        .as_secs();
                    imported.push(((modified, 0, 0), entry.path()));
                }
            }
            None
        })
        .collect();
    candidates.extend(
        archives(&root.join(HISTORY))
            .into_iter()
            .map(|(key, directory)| (key, directory.join(RECORDING))),
    );
    let row = |((seconds, tick, n), path): (SortKey, PathBuf)| {
        let (map, mode) = ReplayLog::inspect(&path).ok()?;
        records_mode(mode).then_some((
            (seconds, tick, n),
            RecentReplay {
                path,
                map,
                kind: ReplayKind::Match(mode),
                seconds,
            },
        ))
    };
    imported.sort();
    let mut kept: Vec<_> = imported.into_iter().filter_map(row).collect();
    if RECORDINGS {
        let folders = recording_folders(root, game);
        kept.extend(folders.iter().flat_map(|folder| recordings(folder)));
    }
    newest_first(candidates.into_iter().rev().filter_map(row), kept)
}

/// The limit belongs to the automatic history, which comes newest first. A
/// packed recording is the player's own file and stays listed however many
/// matches follow it.
fn newest_first<T>(
    automatic: impl Iterator<Item = (SortKey, T)>,
    packed: Vec<(SortKey, T)>,
) -> Vec<T> {
    let mut rows = packed;
    rows.extend(automatic.take(KEPT_MATCHES));
    rows.sort_by_key(|row| std::cmp::Reverse(row.0));
    rows.into_iter().map(|(_, row)| row).collect()
}

fn archives(history: &Path) -> BTreeMap<SortKey, PathBuf> {
    std::fs::read_dir(history)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name();
            let key = segment_age(&format!("{}.json", name.to_str()?))?;
            let path = entry.path();
            (entry.file_type().ok()?.is_dir() && path.join(RECORDING).is_file())
                .then_some((key, path))
        })
        .collect()
}

/// The history directory an older version of the game kept for a diagnostic
/// segment. It still owns the segment's name.
pub fn archive_directory(diagnostic: &Path) -> Option<PathBuf> {
    Some(
        diagnostic
            .parent()?
            .join(HISTORY)
            .join(diagnostic.file_stem()?),
    )
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn a_match_file_is_ordered_by_its_name() {
        assert_eq!(segment_age("replay_tick9_70.vrep"), Some((70, 9, 0)));
        assert_eq!(segment_age("replay_tick9_70_2.vrep"), Some((70, 9, 2)));
        assert_eq!(segment_age("replay_tick9_70.json.gz"), Some((70, 9, 0)));
        assert_eq!(segment_age("my match.vrep"), None);
        assert_eq!(segment_age("replay_tick9_70.map"), None);
    }

    #[test]
    fn packed_recordings_are_listed_beside_the_automatic_ones() {
        let automatic = |seconds| ((seconds, 0, 0), format!("match{seconds}"));
        let packed = |seconds| ((seconds, 0, 0), format!("packed{seconds}"));
        let newest = KEPT_MATCHES as u64 + 1;
        let listed = newest_first(
            (1..=newest).rev().map(automatic),
            vec![packed(0), packed(newest - 5)],
        );
        assert_eq!(listed.len(), KEPT_MATCHES + 2);
        assert_eq!(listed[0], format!("match{newest}"));
        assert_eq!(listed[5], format!("packed{}", newest - 5));
        assert_eq!(listed[6], format!("match{}", newest - 5));
        assert!(!listed.contains(&"match1".to_owned()));
        assert_eq!(listed.last().unwrap(), "packed0");
    }

    fn recording(folder: &Path, file: &str, map: &str, started: u32) {
        let settings = format!("[Settings]\nName=Somebody\nColor=0\nUIMapName={map}\n");
        let start = yrrp::start_of_file_for_test(&settings, started);
        std::fs::write(folder.join(file), start).unwrap();
    }

    fn rows(list: &[RecentReplay]) -> Vec<(&str, ReplayKind)> {
        list.iter()
            .map(|row| (row.map.as_str(), row.kind))
            .collect()
    }

    #[test]
    fn the_clients_recordings_are_listed_by_time() {
        use ReplayKind::{Recording, Unreadable};

        let root = tempfile::tempdir().unwrap();
        let (own, game) = (root.path().join("replays"), root.path().join("game"));
        let client = game.join(CLIENT_REPLAYS);
        for folder in [&own, &client] {
            std::fs::create_dir_all(folder).unwrap();
        }
        recording(&own, "a.yrrp", "Old Map", 1_000);
        recording(&client, "b.YRRP", "New Map", 3_000);
        recording(&client, "no name.yrrp", "", 2_500);
        std::fs::write(client.join("not one.yrrp"), b"text").unwrap();
        std::fs::write(client.join("notes.txt"), b"text").unwrap();
        std::fs::create_dir(client.join("folder.yrrp")).unwrap();
        // VERA's own replays that cannot be read stay out of the list.
        std::fs::write(own.join("broken.vrep"), b"text").unwrap();

        let listed = list(&own, Some(&game));
        // The file that cannot be read has only its own, present time.
        let expected = [
            ("not one", Unreadable),
            ("New Map", Recording),
            ("no name", Recording),
            ("Old Map", Recording),
        ];
        assert_eq!(rows(&listed), expected);
        let strings = crate::app::strings::Strings::new(None);
        let labels: Vec<_> = listed.iter().map(|row| row.label(&strings)).collect();
        assert!(labels[0].ends_with("CnCNet  not one (cannot be played)"));
        assert!(labels[1].ends_with("CnCNet  New Map"), "{labels:?}");
        assert!(!labels.iter().any(|label| label.contains("Somebody")));

        // Without a game folder, or with VERA's own folder in it, each file
        // still has one row.
        assert_eq!(rows(&list(&own, None)), expected[3..]);
        assert_eq!(rows(&list(&client, Some(&game))), expected[..3]);
        let other_name = client.join("..").join(CLIENT_REPLAYS);
        assert_eq!(rows(&list(&other_name, Some(&game))), expected[..3]);

        let page = ReplayPage {
            recent: listed,
            ..ReplayPage::default()
        };
        assert_eq!(page.row_of(&other_name.join("b.YRRP")), Some(1));
        assert_eq!(page.row_of(&own.join("a.yrrp")), Some(3));
        assert_eq!(page.row_of(&own.join("gone.yrrp")), None);
        #[cfg(unix)]
        {
            let link = root.path().join("another name.yrrp");
            std::os::unix::fs::symlink(client.join("b.YRRP"), &link).unwrap();
            assert_eq!(page.row_of(&link), Some(1));
        }
    }

    #[test]
    fn a_recording_that_cannot_be_watched_says_why() {
        let client = "9.5.4";
        let files = |missing: &[&'static str], different: &[&'static str]| {
            anyhow::Error::from(ArchiveError {
                client,
                missing: missing.to_vec(),
                different: different.to_vec(),
            })
        };
        let errors: Vec<(anyhow::Error, &[&str])> = vec![
            (
                files(&["ra2mode.mix", "cncnet.mix"], &[]),
                &["ra2mode.mix, cncnet.mix", "9.5.4"],
            ),
            (files(&[], &["cncnet.mix"]), &["cncnet.mix", "9.5.4"]),
            (
                files(&["ra2mode.mix"], &["cncnet.mix"]),
                &["ra2mode.mix", "\n", "cncnet.mix"],
            ),
            (
                RecordingError::UnknownClient("1.2.3".into()).into(),
                &["1.2.3"],
            ),
            (
                RecordingError::UnknownOrder {
                    frame: 77,
                    opcode: 0x2f,
                }
                .into(),
                &["0x2F", "77"],
            ),
            (RecordingError::NotARecording.into(), &[]),
            (
                RecordingError::NotPlayable("two of them".into()).into(),
                &["two of them"],
            ),
            (ProtectedMod.into(), &[]),
        ];
        let mut texts = std::collections::BTreeSet::new();
        for (error, named) in &errors {
            let text = recording_problem(error).unwrap();
            assert!(named.iter().all(|name| text.contains(name)), "{text}");
            assert!(
                !["VERA:", "{", "--"].iter().any(|raw| text.contains(raw)),
                "{text}"
            );
            texts.insert(text);
        }
        assert_eq!(texts.len(), errors.len());
        assert_eq!(recording_problem(&anyhow::anyhow!("another")), None);
    }
}

/// The `(unix_secs, tick, n)` order key of a
/// `replay_tick{tick}_{secs}[_{n}]` name, a `.vrep`, `.json` or `.json.gz`
/// file; None for any other file.
pub fn segment_age(name: &str) -> Option<(u64, u64, u64)> {
    let stem = name.strip_prefix("replay_tick")?;
    let stem = [".vrep", ".json.gz", ".json"]
        .iter()
        .find_map(|extension| stem.strip_suffix(extension))?;
    let mut parts = stem.split('_').map(|part| part.parse::<u64>().ok());
    let tick = parts.next()??;
    let secs = parts.next()??;
    let n = parts.next().unwrap_or(Some(0))?;
    parts.next().is_none().then_some((secs, tick, n))
}
