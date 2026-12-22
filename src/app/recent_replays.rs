//! The local match history. Its files outlive rotation of diagnostic segments.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::sim::replay::ReplayLog;
use crate::sim::scenario_session::ScenarioGameMode;

pub const AVAILABLE: bool = !cfg!(all(target_arch = "wasm32", target_os = "unknown"));
const LIMIT: usize = 10;
const HISTORY: &str = "recent";
const RECORDING: &str = "match.json.gz";
type SortKey = (u64, u64, u64);

#[derive(Default)]
pub struct ReplayPage {
    recent: Vec<RecentReplay>,
    result: Option<PathBuf>,
    playing: bool,
}
impl ReplayPage {
    pub fn entries(&self) -> &[RecentReplay] {
        &self.recent
    }
    pub fn open(&mut self) {
        self.recent = list(Path::new(REPLAYS_DIR));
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
    pub fn end_watch(&mut self) {
        self.playing = false;
    }
}

pub const REPLAYS_DIR: &str = "replays";

pub struct RecentReplay {
    pub path: PathBuf,
    map: String,
    mode: ScenarioGameMode,
    seconds: u64,
}

impl RecentReplay {
    pub fn label(&self, strings: &crate::app::strings::Strings) -> String {
        let mode = match self.mode {
            ScenarioGameMode::Skirmish => strings.label("GUI:Skirmish", "Skirmish"),
            ScenarioGameMode::Lan => "LAN".to_owned(),
            ScenarioGameMode::Wol => crate::i18n::tr("VERA:ReplayOnline"),
            _ => String::new(),
        };
        let date = crate::util::time::UNIX_EPOCH
            .checked_add(crate::util::time::Duration::from_secs(self.seconds))
            .map(crate::map::rmg::saved_seeds::system_time_to_file_time)
            .and_then(crate::util::native_file_time::format_file_time_parts)
            .map_or_else(String::new, |(date, time)| format!("{date} {time}  "));
        format!("{date}{mode}  {}", self.map)
    }
}

pub fn records_mode(mode: ScenarioGameMode) -> bool {
    matches!(
        mode,
        ScenarioGameMode::Skirmish | ScenarioGameMode::Lan | ScenarioGameMode::Wol
    )
}

pub fn list(root: &Path) -> Vec<RecentReplay> {
    if !AVAILABLE {
        return Vec::new();
    }
    // Older builds stored both plain and compressed diagnostic segments.
    // A published history copy takes precedence over that same segment.
    // Packed recordings carry any name, so their file time orders them.
    let mut imported: Vec<(SortKey, PathBuf)> = Vec::new();
    let mut candidates: BTreeMap<_, _> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            if entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("vrep"))
            {
                if entry.file_type().ok()?.is_file() {
                    let modified = entry
                        .metadata()
                        .ok()?
                        .modified()
                        .ok()?
                        .duration_since(crate::util::time::UNIX_EPOCH)
                        .ok()?
                        .as_secs();
                    imported.push(((modified, 0, 0), entry.path()));
                }
                return None;
            }
            let key = segment_age(entry.file_name().to_str()?)?;
            entry
                .file_type()
                .ok()?
                .is_file()
                .then(|| (key, entry.path()))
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
                mode,
                seconds,
            },
        ))
    };
    imported.sort();
    newest_first(
        candidates.into_iter().rev().filter_map(row),
        imported.into_iter().filter_map(row).collect(),
    )
}

/// The limit belongs to the automatic history, which comes newest first. A
/// packed recording is the player's own file and stays listed however many
/// matches follow it.
fn newest_first<T>(
    automatic: impl Iterator<Item = (SortKey, T)>,
    packed: Vec<(SortKey, T)>,
) -> Vec<T> {
    let mut rows = packed;
    rows.extend(automatic.take(LIMIT));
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

/// Publish the replay and its loose map together. Diagnostic pruning can
/// gzip or remove the original independently once the history copy exists.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn archive(
    diagnostic: &Path,
    map_name: &str,
    map: Option<&crate::map::source::LoadedMapSource>,
) -> anyhow::Result<PathBuf> {
    use anyhow::Context;
    use std::fs::{create_dir_all, rename};

    let parent = diagnostic.parent().context("replay directory")?;
    let history = parent.join(HISTORY);
    create_dir_all(&history)?;
    let stage = tempfile::Builder::new()
        .prefix(".recording-")
        .tempdir_in(&history)?;
    crate::util::gzip::gzip_copy(diagnostic, &stage.path().join(RECORDING))?;
    if let Some(crate::map::source::LoadedMapSource::Loose {
        path,
        payload_len,
        source_sha256,
        ..
    }) = map
        && !map_name.contains(['/', '\\'])
        && let Err(error) = preserve_map(
            path,
            *payload_len,
            source_sha256,
            &stage.path().join(map_name),
        )
    {
        log::warn!("Could not keep the replay's map: {error:#}");
    }
    let target = history.join(diagnostic.file_stem().context("replay file name")?);
    rename(stage.path(), &target)?;
    prune(&history);
    Ok(target.join(RECORDING))
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn preserve_map(path: &Path, len: usize, digest: &str, target: &Path) -> anyhow::Result<()> {
    use std::io::Read;

    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take((len as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() == len && crate::util::sha256::sha256_hex(&bytes) == digest,
        "map bytes changed during the match"
    );
    crate::util::file_system::write_new(target, &bytes)?;
    Ok(())
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn prune(history: &Path) {
    for path in archives(history).into_values().rev().skip(LIMIT) {
        if let Err(error) = std::fs::remove_dir_all(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("Could not remove old replay {}: {error}", path.display());
        }
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::sim::replay::{REPLAY_VERSION, ReplayHeader};
    use std::fs;

    #[test]
    fn archive_keeps_ten_recordings_and_keeps_their_exact_map() {
        let root = tempfile::tempdir().unwrap();
        let map_file = root.path().join("custom.map");
        let map_bytes = b"map bytes";
        fs::write(&map_file, map_bytes).unwrap();
        let map = crate::map::source::LoadedMapSource::Loose {
            path: map_file,
            payload_len: map_bytes.len(),
            source_sha256: crate::util::sha256::sha256_hex(map_bytes),
            cache_lease: Default::default(),
        };
        let mut published = Vec::new();
        for seconds in 1..=11 {
            let diagnostic = root.path().join(format!("replay_tick100_{seconds}.json"));
            let log = ReplayLog::new(ReplayHeader {
                pixel_conversion_bounds: Default::default(),
                version: REPLAY_VERSION,
                tick_hz: 15,
                seed: seconds,
                map_name: "custom.map".to_owned(),
                rules_hash: 0,
            });
            log.write_json(&mut fs::File::create(&diagnostic).unwrap())
                .unwrap();
            let recording = archive(&diagnostic, "custom.map", Some(&map)).unwrap();
            assert!(diagnostic.is_file());
            published.push((recording, seconds));
        }
        assert_eq!(archives(&root.path().join(HISTORY)).len(), LIMIT);
        assert!(!published[0].0.exists());
        for (recording, seed) in published.into_iter().skip(1) {
            assert_eq!(ReplayLog::load(&recording).unwrap().header.seed, seed);
            assert_eq!(
                fs::read(recording.with_file_name("custom.map")).unwrap(),
                map_bytes
            );
        }
        assert!(
            list(root.path()).is_empty(),
            "diagnostics without startup stay out of history"
        );
    }

    #[test]
    fn packed_recordings_are_listed_beside_the_ten_automatic_ones() {
        let automatic = |seconds| ((seconds, 0, 0), format!("match{seconds}"));
        let packed = |seconds| ((seconds, 0, 0), format!("packed{seconds}"));
        let listed = newest_first((1..=11).rev().map(automatic), vec![packed(0), packed(6)]);
        assert_eq!(listed.len(), LIMIT + 2);
        assert_eq!(listed[0], "match11");
        assert_eq!(&listed[5..7], ["packed6", "match6"]);
        assert!(!listed.contains(&"match1".to_owned()));
        assert_eq!(listed.last().unwrap(), "packed0");
    }
}

/// The `(unix_secs, tick, n)` order key of a
/// `replay_tick{tick}_{secs}[_{n}].json[.gz]` name; None for any other file.
pub fn segment_age(name: &str) -> Option<(u64, u64, u64)> {
    let stem = name.strip_prefix("replay_tick")?;
    let stem = stem
        .strip_suffix(".json.gz")
        .or_else(|| stem.strip_suffix(".json"))?;
    let mut parts = stem.split('_').map(|part| part.parse::<u64>().ok());
    let tick = parts.next()??;
    let secs = parts.next()??;
    let n = parts.next().unwrap_or(Some(0))?;
    parts.next().is_none().then_some((secs, tick, n))
}
