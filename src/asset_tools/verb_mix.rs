//! `asset mix-rebuild` and `asset audio-export`: packaging a smaller install.
//! They read MIX files directly and need no retail install.
//!
//! - `asset audio-export <MIX> <OUT-DIR> [--names <FILE>]` writes every sample
//!   of the archive's `audio.idx`/`audio.bag`, and every RIFF WAVE entry whose
//!   name the names file lists (one per line), as 16-bit PCM WAV, decoded by
//!   the game's own readers. The report lists the entries it could not name.
//! - `asset mix-rebuild <MIX> <OUT> [--drop <NAME>]... [--drop-list <FILE>]
//!   [--add <NAME>=<PATH>]... [--add-dir <DIR>]` writes a new unencrypted MIX
//!   with the entries of `MIX` less the dropped ones, plus the added files
//!   (an added name replaces an entry of that name; `--add-dir` adds every
//!   file of a folder under its file name).
//!
//! `MIX` may name an archive nested in another as `outer.mix::inner.mix`.
//! These serve the opus audio package (docs/en/opus-audio.md), which replaces
//! the sound bank and the music with `.opus` files and keeps everything else
//! of the language archives. Each verb prints one JSON object and exits
//! nonzero on failure.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::assets::audio_bag::{AudioIndex, decode_bag_audio};
use crate::assets::mix_archive::MixArchive;
use crate::assets::mix_hash::mix_hash;
use crate::assets::wav_file::{WavFile, WavPcmCursor};

const NESTED_SEPARATOR: &str = "::";
const BAG_IDX: &str = "audio.idx";
const BAG_DATA: &str = "audio.bag";

/// Runs a `mix-rebuild` or `audio-export` verb; `None` when `verb` is neither.
pub fn run(verb: &str, args: &[String]) -> Option<Result<serde_json::Value, String>> {
    Some(match verb {
        "mix-rebuild" => rebuild_command(args),
        "audio-export" => export_command(args),
        _ => return None,
    })
}

/// The archive `spec` names: a file, or `file::nested.mix[::...]`.
pub fn open_archive(spec: &str) -> Result<MixArchive, String> {
    let mut parts = spec.split(NESTED_SEPARATOR);
    let path = parts.next().unwrap_or_default();
    let mut archive =
        MixArchive::load(Path::new(path)).map_err(|error| format!("{path}: {error}"))?;
    for nested in parts {
        archive = archive
            .nested_archive_by_id(mix_hash(nested))
            .map_err(|error| format!("{spec}: {error}"))?
            .ok_or_else(|| format!("{spec}: no entry {nested}"))?;
    }
    Ok(archive)
}

/// A new-format MIX without encryption or checksum holding `entries` by ID.
/// The index is sorted by signed ID, which the game's lookup bisects
/// (`MixArchive::entry_by_id`); entries of one ID keep their order.
pub fn write_mix(entries: &[(i32, &[u8])]) -> Result<Vec<u8>, String> {
    let count = u16::try_from(entries.len())
        .map_err(|_| format!("{} entries; a MIX holds at most 65535", entries.len()))?;
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by_key(|&at| entries[at].0);
    let mut body_size = 0u32;
    for &(_, body) in entries {
        let len = u32::try_from(body.len())
            .map_err(|_| format!("{} bytes exceed a MIX entry", body.len()))?;
        body_size = body_size
            .checked_add(len)
            .ok_or_else(|| "entries exceed a MIX body".to_owned())?;
    }
    let body_len = usize::try_from(body_size)
        .map_err(|_| format!("{body_size} bytes exceed address space"))?;
    let total = 10usize
        .checked_add(entries.len().saturating_mul(12))
        .and_then(|n| n.checked_add(body_len))
        .ok_or_else(|| "MIX archive size overflows address space".to_owned())?;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&body_size.to_le_bytes());
    let mut offset = 0u32;
    for &at in &order {
        let (id, body) = entries[at];
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        offset += body.len() as u32;
    }
    for &at in &order {
        out.extend_from_slice(entries[at].1);
    }
    Ok(out)
}

/// What [`rebuild`] wrote.
#[derive(Debug, Default, serde::Serialize)]
pub struct RebuildReport {
    pub kept: usize,
    pub dropped: Vec<String>,
    /// Names asked to be dropped that the archive does not hold.
    pub absent: Vec<String>,
    pub added: usize,
    pub replaced: Vec<String>,
}

/// `archive`'s entries less `drop`, then `add` (an added name replaces the
/// entry it hashes to), as a new MIX.
pub fn rebuild(
    archive: &MixArchive,
    drop: &[String],
    add: &[(String, Vec<u8>)],
) -> Result<(Vec<u8>, RebuildReport), String> {
    let mut report = RebuildReport::default();
    let mut removed: HashSet<i32> = HashSet::new();
    for name in drop {
        let id = mix_hash(name);
        if archive.contains_id(id) {
            removed.insert(id);
            report.dropped.push(name.clone());
        } else {
            report.absent.push(name.clone());
        }
    }
    let mut added: BTreeMap<i32, (&str, &[u8])> = BTreeMap::new();
    for (name, body) in add {
        if added.insert(mix_hash(name), (name, body)).is_some() {
            return Err(format!(
                "{name} is added twice or shares an ID with another addition"
            ));
        }
    }
    let mut entries: Vec<(i32, &[u8])> = Vec::new();
    let mut replaced_ids: HashSet<i32> = HashSet::new();
    for entry in archive.entries() {
        if removed.contains(&entry.id) {
            continue;
        }
        if let Some((name, _)) = added.get(&entry.id) {
            if replaced_ids.insert(entry.id) {
                report.replaced.push((*name).to_owned());
            }
            continue;
        }
        let body = archive
            .entry_bytes(entry)
            .ok_or_else(|| format!("entry {:08X} lies outside the archive", entry.id))?;
        entries.push((entry.id, body));
        report.kept += 1;
    }
    for (&id, &(_, body)) in &added {
        entries.push((id, body));
        report.added += 1;
    }
    Ok((write_mix(&entries)?, report))
}

fn rebuild_command(args: &[String]) -> Result<serde_json::Value, String> {
    let [input, output, options @ ..] = args else {
        return Err(
            "usage: mix-rebuild <MIX> <OUT> [--drop NAME] [--drop-list FILE] \
                    [--add NAME=PATH] [--add-dir DIR]"
                .into(),
        );
    };
    let mut drop = Vec::new();
    let mut add = Vec::new();
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let value = options
            .next()
            .ok_or_else(|| format!("{option} needs a value"))?;
        match option.as_str() {
            "--drop" => drop.push(value.clone()),
            "--drop-list" => drop.extend(read_names(Path::new(value))?),
            "--add" => {
                let (name, path) = value
                    .split_once('=')
                    .ok_or_else(|| format!("--add {value}: expected NAME=PATH"))?;
                add.push((name.to_owned(), read(Path::new(path))?));
            }
            "--add-dir" => {
                let mut files: Vec<PathBuf> = Vec::new();
                for entry in std::fs::read_dir(value)
                    .map_err(|error| format!("{value}: {error}"))?
                {
                    let path = entry
                        .map_err(|error| format!("{value}: {error}"))?
                        .path();
                    if path.is_file() {
                        files.push(path);
                    }
                }
                files.sort();
                for path in files {
                    let name = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .ok_or_else(|| format!("{}: not a UTF-8 name", path.display()))?
                        .to_owned();
                    add.push((name, read(&path)?));
                }
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    let archive = open_archive(input)?;
    let (bytes, report) = rebuild(&archive, &drop, &add)?;
    // Unmap `input` before writing `output` so in-place rebuilds never
    // truncate or fail on an actively mapped archive.
    std::mem::drop(archive);
    // Read back what was written, as the game will.
    let written = MixArchive::from_bytes(bytes.clone()).map_err(|error| error.to_string())?;
    if written.entry_count() != report.kept + report.added
        || add
            .iter()
            .any(|(name, body)| written.get_by_name(name) != Some(body.as_slice()))
    {
        return Err("the rebuilt archive does not read back".into());
    }
    std::fs::write(output, &bytes).map_err(|error| format!("{output}: {error}"))?;
    let mut json = serde_json::to_value(&report).map_err(|error| error.to_string())?;
    json["ok"] = true.into();
    json["bytes"] = bytes.len().into();
    Ok(json)
}

/// One sound [`export`] wrote.
#[derive(Debug, serde::Serialize)]
pub struct ExportedSound {
    /// The sample's or entry's name as the game asks for it (bag names
    /// lowercased; a WAV entry's name without `.wav`).
    pub name: String,
    pub source: &'static str,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: usize,
}

/// What [`export`] wrote.
#[derive(Debug, Default, serde::Serialize)]
pub struct ExportReport {
    pub sounds: Vec<ExportedSound>,
    /// The archive entries exported, by name, for `mix-rebuild --drop-list`.
    pub entries: Vec<String>,
    /// Listed WAV names already exported from the bag (the bag wins, as in
    /// `ClipCache::load`).
    pub shadowed: Vec<String>,
    /// Entries that are neither the bag nor a listed WAV, as hex IDs.
    pub unnamed: Vec<String>,
    /// Entries that could not be decoded, a listed name that is no RIFF
    /// WAVE among them.
    pub failed: Vec<String>,
}

/// Decode `archive`'s bag samples and its RIFF WAVE entries named in `names`;
/// `write(name, wav)` receives each as a 16-bit PCM WAV.
pub fn export(
    archive: &MixArchive,
    names: &[String],
    mut write: impl FnMut(&str, &[u8]) -> Result<(), String>,
) -> Result<ExportReport, String> {
    let mut report = ExportReport::default();
    let mut claimed: HashSet<i32> = HashSet::new();
    let mut written: HashSet<String> = HashSet::new();
    if let (Some(idx), Some(bag)) = (archive.get_by_name(BAG_IDX), archive.get_by_name(BAG_DATA)) {
        let index = AudioIndex::from_idx_bag(idx, bag.to_vec())
            .ok_or_else(|| "audio.idx does not parse".to_owned())?;
        for entry in index.entries() {
            let name = entry.name.to_ascii_lowercase();
            if written.contains(&name) {
                continue;
            }
            let decoded = index
                .get(&entry.name)
                .and_then(|(entry, data)| {
                    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                    let audio = decode_bag_audio(entry, data);
                    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                    let audio = decode_bag_audio(entry, &data);
                    audio
                })
                .filter(|audio| !audio.samples_i16.is_empty());
            let Some(audio) = decoded else {
                report.failed.push(name);
                continue;
            };
            let wav = wav_bytes(&audio.samples_i16, audio.channels, audio.sample_rate)
                .ok_or_else(|| format!("{name}: no WAV header describes it"))?;
            write(&name, &wav)?;
            report.sounds.push(ExportedSound {
                frames: audio.samples_i16.len() / usize::from(audio.channels.max(1)),
                name: name.clone(),
                source: "bag",
                sample_rate: audio.sample_rate,
                channels: audio.channels,
            });
            written.insert(name);
        }
        claimed.insert(mix_hash(BAG_IDX));
        claimed.insert(mix_hash(BAG_DATA));
        report
            .entries
            .extend([BAG_IDX.to_owned(), BAG_DATA.to_owned()]);
    }
    let mut by_id: HashMap<i32, &str> = HashMap::new();
    for name in names {
        by_id.entry(mix_hash(name)).or_insert(name);
    }
    for entry in archive.entries() {
        if claimed.contains(&entry.id) {
            continue;
        }
        let Some(&name) = by_id.get(&entry.id) else {
            report.unnamed.push(format!("{:08X}", entry.id as u32));
            continue;
        };
        let Some(body) = archive.entry_bytes(entry) else {
            report.failed.push(name.to_owned());
            continue;
        };
        let Some(wav) = WavFile::parse(body) else {
            report.failed.push(name.to_owned());
            continue;
        };
        let stem = name
            .len()
            .checked_sub(4)
            .filter(|&dot| name.get(dot..).is_some_and(|ext| ext.eq_ignore_ascii_case(".wav")))
            .and_then(|dot| name.get(..dot))
            .unwrap_or(name)
            .to_ascii_lowercase();
        if written.contains(&stem) {
            claimed.insert(entry.id);
            report.entries.push(name.to_owned());
            report.shadowed.push(name.to_owned());
            continue;
        }
        let mut samples = Vec::new();
        if let Some(mut cursor) = WavPcmCursor::new(&wav) {
            while cursor.decode_next(wav.data, &mut samples) {}
        }
        if samples.is_empty() {
            report.failed.push(name.to_owned());
            continue;
        }
        let pcm = wav_bytes(&samples, wav.channels, wav.sample_rate)
            .ok_or_else(|| format!("{name}: no WAV header describes it"))?;
        write(&stem, &pcm)?;
        claimed.insert(entry.id);
        report.entries.push(name.to_owned());
        report.sounds.push(ExportedSound {
            frames: samples.len() / usize::from(wav.channels),
            name: stem.clone(),
            source: "wav",
            sample_rate: wav.sample_rate,
            channels: wav.channels,
        });
        written.insert(stem);
    }
    Ok(report)
}

fn export_command(args: &[String]) -> Result<serde_json::Value, String> {
    let (input, out, names) = match args {
        [input, out] => (input, out, Vec::new()),
        [input, out, flag, names] if flag == "--names" => {
            (input, out, read_names(Path::new(names))?)
        }
        _ => return Err("usage: audio-export <MIX> <OUT-DIR> [--names FILE]".into()),
    };
    let archive = open_archive(input)?;
    let out = Path::new(out);
    std::fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let report = export(&archive, &names, |name, wav| {
        if name.is_empty()
            || name.contains('/')
            || name.contains('\\')
            || name == "."
            || name == ".."
        {
            return Err(format!("refusing unsafe export name {name:?}"));
        }
        let path = out.join(format!("{name}.wav"));
        std::fs::write(&path, wav).map_err(|error| format!("{}: {error}", path.display()))
    })?;
    let mut json = serde_json::to_value(&report).map_err(|error| error.to_string())?;
    json["ok"] = true.into();
    Ok(json)
}

/// The canonical 44-byte 16-bit PCM WAV header and samples.
fn wav_bytes(samples: &[i16], channels: u16, sample_rate: u32) -> Option<Vec<u8>> {
    if channels == 0 || sample_rate == 0 {
        return None;
    }
    let data_len = u32::try_from(samples.len().checked_mul(2)?).ok()?;
    let block_align = channels.checked_mul(2)?;
    let byte_rate = sample_rate.checked_mul(u32::from(block_align))?;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&data_len.checked_add(36)?.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    Some(out)
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

/// Non-empty trimmed lines of a text file.
fn read_names(path: &Path) -> Result<Vec<String>, String> {
    let text = String::from_utf8(read(path)?)
        .map_err(|_| format!("{}: not UTF-8 text", path.display()))?;
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

#[cfg(all(test, tests_asset_tools))]
mod tests {
    use super::*;
    use crate::assets::audio_bag::test_support::build_idx;

    fn mix(entries: &[(&str, &[u8])]) -> MixArchive {
        let entries: Vec<(i32, &[u8])> = entries
            .iter()
            .map(|(name, body)| (mix_hash(name), *body))
            .collect();
        MixArchive::from_bytes(write_mix(&entries).unwrap()).unwrap()
    }

    #[test]
    fn a_written_mix_reads_back_every_entry_by_name() {
        let names: Vec<String> = (0..200).map(|n| format!("file{n}.bin")).collect();
        let bodies: Vec<Vec<u8>> = (0..200u8).map(|n| vec![n; usize::from(n)]).collect();
        let entries: Vec<(&str, &[u8])> = names
            .iter()
            .zip(&bodies)
            .map(|(name, body)| (name.as_str(), body.as_slice()))
            .collect();
        let archive = mix(&entries);
        assert_eq!(archive.entry_count(), 200);
        for (name, body) in entries {
            assert_eq!(archive.get_by_name(name), Some(body), "{name}");
        }
        let ids: Vec<i32> = archive.entries().iter().map(|entry| entry.id).collect();
        assert!(ids.is_sorted(), "the index must be sorted by signed ID");
    }

    #[test]
    fn rebuild_drops_replaces_and_adds_and_keeps_the_rest() {
        let archive = mix(&[
            ("keep.csf", b"strings"),
            ("audio.bag", b"bag"),
            ("audio.idx", b"idx"),
            ("song.opus", b"old"),
        ]);
        let (bytes, report) = rebuild(
            &archive,
            &["audio.bag".into(), "audio.idx".into(), "absent.wav".into()],
            &[
                ("song.opus".into(), b"new".to_vec()),
                ("eva.opus".into(), b"eva".to_vec()),
            ],
        )
        .unwrap();
        let rebuilt = MixArchive::from_bytes(bytes).unwrap();
        assert_eq!(rebuilt.entry_count(), 3);
        assert_eq!(rebuilt.get_by_name("keep.csf"), Some(&b"strings"[..]));
        assert_eq!(rebuilt.get_by_name("song.opus"), Some(&b"new"[..]));
        assert_eq!(rebuilt.get_by_name("eva.opus"), Some(&b"eva"[..]));
        assert_eq!(rebuilt.get_by_name("audio.bag"), None);
        assert_eq!(report.absent, ["absent.wav"]);
        assert_eq!(report.replaced, ["song.opus"]);
        assert_eq!((report.kept, report.added), (1, 2));
    }

    #[test]
    fn a_nested_archive_is_named_after_its_container() {
        let inner = write_mix(&[(mix_hash("a.wav"), b"inner")]).unwrap();
        let outer = write_mix(&[(mix_hash("audiomd.mix"), &inner)]).unwrap();
        let dir = crate::assets::asset_manager::test_support::TestDirectory::new("mix-nested");
        let path = dir.path().join("langmd.mix");
        std::fs::write(&path, outer).unwrap();
        let spec = format!("{}::audiomd.mix", path.display());
        assert_eq!(
            open_archive(&spec).unwrap().get_by_name("a.wav"),
            Some(&b"inner"[..])
        );
        assert!(open_archive(&format!("{}::missing.mix", path.display())).is_err());
    }

    /// The bag's samples and the listed WAV entries come out as PCM by the
    /// name the game asks for; a WAV the bag already holds is not written
    /// twice, an unlisted entry is reported, and a listed entry that is no
    /// RIFF WAVE fails.
    #[test]
    fn export_decodes_the_bag_and_the_listed_wavs() {
        // Two 16-bit mono PCM samples each (flags 0x04 = 16-bit).
        let bag: Vec<u8> = [1i16, 2, 3, 4]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        let idx = build_idx(&[("SHOT", 0, 4, 22050, 0x04), ("BOOM", 4, 4, 11025, 0x04)]);
        let pcm = wav_bytes(&[7, 8, 9], 1, 22050).unwrap();
        let shot = wav_bytes(&[5], 1, 22050).unwrap();
        let archive = mix(&[
            ("audio.idx", &idx),
            ("audio.bag", &bag),
            ("ceva001.wav", &pcm),
            ("shot.wav", &shot),
            ("other.bin", b"x"),
            ("notwave.wav", b"RIFF\x04\0\0\0AVI "),
        ]);
        let mut files = BTreeMap::new();
        let report = export(
            &archive,
            &[
                "ceva001.wav".into(),
                "shot.wav".into(),
                "notwave.wav".into(),
            ],
            |name, wav| {
                files.insert(name.to_owned(), wav.to_vec());
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            files.keys().collect::<Vec<_>>(),
            ["boom", "ceva001", "shot"]
        );
        assert_eq!(files["ceva001"], pcm);
        assert_eq!(files["shot"], wav_bytes(&[1, 2], 1, 22050).unwrap());
        assert_eq!(files["boom"], wav_bytes(&[3, 4], 1, 11025).unwrap());
        assert_eq!(report.shadowed, ["shot.wav"]);
        assert_eq!(report.failed, ["notwave.wav"]);
        assert_eq!(
            report.unnamed,
            [format!("{:08X}", mix_hash("other.bin") as u32)]
        );
        let mut entries = report.entries.clone();
        entries.sort();
        assert_eq!(
            entries,
            ["audio.bag", "audio.idx", "ceva001.wav", "shot.wav"]
        );
    }
}
