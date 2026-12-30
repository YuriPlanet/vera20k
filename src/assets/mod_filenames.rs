//! Select static filename declarations from the selected mod's root DLLs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::asset_manager::MediaArchiveMode;
use super::client_install::ResourceDlls;
use super::resource_filename_patch::{self, ResourceSlot};
use crate::assets::mod_definition::ResourceConfig;
use crate::util::file_system;
use crate::util::ini_roots::{IniProfile, IniRoots};

const HEADER_LIMIT: usize = 64 * 1024;
const DLL_LIMIT: usize = 64 * 1024 * 1024;
const SIDECAR_LIMIT: usize = 256 * 1024;
const READ_BUDGET: usize = 256 * 1024 * 1024;
type HeaderProbe = fn(&[u8]) -> Result<bool, usize>;

// A failed reservation invalidates the whole automatic selection. This also
// propagates a sidecar limit hit through the reader's lazy eligibility check.
fn reserve(size: u64, limit: usize, remaining: &mut Option<usize>) -> Option<usize> {
    let left = remaining.as_mut()?;
    if size > limit as u64 || size > *left as u64 {
        *remaining = None;
        return None;
    }
    let size = size as usize;
    *left -= size;
    Some(size)
}

// A DLL that cannot be read leaves the original game's names in use, so say so.
fn readable<T>(path: &Path, result: std::io::Result<T>) -> Option<T> {
    result
        .inspect_err(|error| {
            log::warn!(
                "The mod may start with the original game's files: could not read {}: {error}",
                path.display()
            );
        })
        .ok()
}

/// An encrypted file's plaintext, read whole and checked as [`read_bounded`] checks a file.
fn read_decrypted(
    path: &Path,
    limit: usize,
    remaining: &mut Option<usize>,
    header: Option<HeaderProbe>,
) -> Option<Vec<u8>> {
    use crate::util::content_crypt::EncryptedFile;

    #[cfg(all(any(unix, windows), not(target_os = "horizon")))]
    let file = readable(
        path,
        file_system::regular_file(path).and_then(|file| EncryptedFile::open_file(&file)),
    )??;
    #[cfg(not(all(any(unix, windows), not(target_os = "horizon"))))]
    let file = readable(path, EncryptedFile::open_path(path))??;
    if let Some(check) = header {
        let len = file.len().min(HEADER_LIMIT as u64) as usize;
        if check(&readable(path, file.read_vec(0, len))?) != Ok(true) {
            return None;
        }
    }
    reserve(file.len(), limit, remaining)?;
    readable(path, file.read_all())
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn read_bounded(
    path: &Path,
    limit: usize,
    remaining: &mut Option<usize>,
    header: Option<HeaderProbe>,
) -> Option<std::sync::Arc<[u8]>> {
    if crate::util::content_crypt::file_is_encrypted(path) {
        return read_decrypted(path, limit, remaining, header).map(Into::into);
    }
    // The header and the size first: a file the page keeps is read whole.
    if header.is_some_and(|check| {
        file_system::read_range(path, 0, HEADER_LIMIT).map_or(true, |head| check(&head) != Ok(true))
    }) {
        return None;
    }
    reserve(
        readable(path, file_system::metadata(path))?.len(),
        limit,
        remaining,
    )?;
    readable(path, file_system::read_shared(path))
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn read_bounded(
    path: &Path,
    limit: usize,
    remaining: &mut Option<usize>,
    header: Option<HeaderProbe>,
) -> Option<Vec<u8>> {
    use std::io::Read;
    // First: this refuses a link and never waits on a pipe.
    let mut file = readable(path, file_system::regular_file(path))?;
    if crate::util::content_crypt::file_is_encrypted(path) {
        return read_decrypted(path, limit, remaining, header);
    }
    let length = readable(path, file.metadata())?.len();
    let mut bytes = Vec::new();
    if let Some(check) = header {
        loop {
            match check(&bytes) {
                Ok(true) => break,
                Ok(false) => return None,
                Err(needed) => {
                    let read = bytes.len();
                    if needed <= read || needed > HEADER_LIMIT || needed as u64 > length {
                        return None;
                    }
                    bytes.resize(needed, 0);
                    readable(path, file.read_exact(bytes.get_mut(read..)?))?;
                }
            }
        }
    }
    let size = reserve(length, limit, remaining)?;
    let read = bytes.len();
    bytes.resize(size, 0);
    readable(path, file.read_exact(bytes.get_mut(read..)?))?;
    Some(bytes)
}

// Syringe `.inj` sidecar files list a hex address, '=' and a symbol.
// An empty sidecar supplies no hook that would select this DLL.
fn declares_hook(bytes: &[u8]) -> bool {
    bytes
        .split_inclusive(|&c| c == b'\n')
        .flat_map(|line| line.chunks(255))
        .any(|line| {
            let line = line
                .split(|&c| c == 0)
                .next()
                .unwrap_or_default()
                .trim_ascii();
            let mut fields = line.splitn(2, |c| *c == b'=');
            let address = fields.next().unwrap_or_default().trim_ascii();
            let Some(symbol) = fields.next() else {
                return false;
            };
            let digits = address
                .strip_prefix(b"0x")
                .or_else(|| address.strip_prefix(b"0X"))
                .unwrap_or(address);
            let symbol = symbol.trim_ascii_start();
            !digits.is_empty()
                && digits.iter().all(u8::is_ascii_hexdigit)
                && symbol.first().is_some_and(|c| !matches!(c, b';' | b','))
        })
}

fn filenames(
    dir: &Path,
    candidates: &ResourceDlls,
    media_mode: MediaArchiveMode,
) -> Result<BTreeMap<ResourceSlot, Option<String>>, String> {
    let mut modules = Vec::new();
    let mut sidecars = BTreeMap::<String, BTreeSet<PathBuf>>::new();
    for entry in file_system::read_dir(dir)
        .map_err(|err| err.to_string())?
        .flatten()
    {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let key = name.to_ascii_lowercase();
        // A link in place of a file is refused, with a warning, when it is read.
        if let Some(dll) = key.strip_suffix(".inj").filter(|dll| dll.ends_with(".dll")) {
            if entry.file_type().is_ok_and(|kind| !kind.is_dir()) {
                sidecars
                    .entry(dll.to_owned())
                    .or_default()
                    .insert(entry.path());
            }
        } else if key.ends_with(".dll")
            && let Some(host) = candidates.host_for(&name)
            && entry.file_type().is_ok_and(|kind| !kind.is_dir())
        {
            modules.push((key, entry.path(), host));
        }
    }

    let mut names = BTreeMap::new();
    let mut remaining = Some(READ_BUDGET);
    for (key, path, host) in modules {
        if remaining.is_none() {
            break;
        }
        let Some(bytes) = read_bounded(
            &path,
            DLL_LIMIT,
            &mut remaining,
            Some(resource_filename_patch::patch_header),
        ) else {
            continue;
        };
        let external_hooks = || {
            sidecars.get(&key).is_some_and(|paths| {
                paths.iter().all(|path| {
                    read_bounded(path, SIDECAR_LIMIT, &mut remaining, None)
                        .is_some_and(|bytes| declares_hook(&bytes))
                })
            })
        };
        let Some(table) = resource_filename_patch::read(&bytes, external_hooks, host) else {
            continue;
        };
        for (slot, name) in table {
            resource_filename_patch::merge_name(&mut names, slot, name);
        }
    }
    if remaining.is_none() {
        return Err("The mod exceeds the filename scan limits (64 MiB per DLL, 256 KiB per hook list, 256 MiB total). Set the filenames in mod.ini.".into());
    }
    resource_filename_patch::finish_names(&mut names, media_mode)?;
    Ok(names)
}

pub(super) fn apply(
    dir: &Path,
    candidates: &ResourceDlls,
    resources: &mut ResourceConfig,
    media_mode: MediaArchiveMode,
) -> Result<(), String> {
    let names = filenames(dir, candidates, media_mode)?;
    if names.is_empty() {
        return Ok(());
    }
    let ini = &mut resources.ini;
    let archives = &mut resources.archives;
    if ini.profile != IniProfile::Custom
        && [ResourceSlot::Rules, ResourceSlot::Art, ResourceSlot::Ai]
            .iter()
            .any(|slot| names.contains_key(slot))
    {
        let stock = IniRoots::default();
        ini.profile = IniProfile::Custom;
        ini.rules = Some(stock.rules().into());
        ini.art = Some(stock.art().into());
        ini.ai = Some(stock.ai().into());
    }
    for (slot, name) in names {
        let name = name.ok_or_else(|| format!("The mod's DLLs give an incomplete or conflicting {slot:?} filename. Set the filenames in mod.ini."))?;
        match slot {
            ResourceSlot::Rules => ini.rules = Some(name),
            ResourceSlot::Art => ini.art = Some(name),
            ResourceSlot::Ai => ini.ai = Some(name),
            ResourceSlot::Sound => ini.sound = Some(name),
            ResourceSlot::Eva => ini.eva = Some(name),
            ResourceSlot::Theme => ini.theme = Some(name),
            ResourceSlot::Battle => ini.battle = Some(name),
            ResourceSlot::Mission => ini.mission = Some(name),
            ResourceSlot::MapSelect => ini.mapsel = Some(name),
            ResourceSlot::Modes => ini.modes = Some(name),
            ResourceSlot::MapCatalog => ini.map_catalog = Some(name),
            ResourceSlot::TheaterSuffix => ini.theater_suffix = Some(name),
            ResourceSlot::ExpansionPrefix => archives.expansion_prefix = name,
            ResourceSlot::MapPrefix => archives.map_prefix = name,
            ResourceSlot::MultiplayerMix => archives.multiplayer = name,
            ResourceSlot::ThemeMix => archives.theme = name,
            ResourceSlot::MoviePrefix => archives.movie_prefix = name,
            ResourceSlot::CdMapWildcard | ResourceSlot::CdMovie(_) => {}
        }
    }
    ini.validate()
        .and_then(|()| archives.validate())
        .map_err(|err| format!("Mod DLL filenames: {err}. Set the filenames in mod.ini."))
}

#[cfg(all(test, tests_assets, unix))]
mod tests {
    use super::*;

    #[test]
    fn dll_names_are_read_through_a_folder_link() {
        let root = tempfile::tempdir().unwrap();
        let (real, link) = (root.path().join("real"), root.path().join("link"));
        std::fs::create_dir(&real).unwrap();
        let dll = resource_filename_patch::fixture(&[(0x00826260, b"config.ini\0")]);
        std::fs::write(real.join("names.dll"), dll).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        // Neither is a file to read names from.
        std::os::unix::fs::symlink("/dev/null", real.join("linked.dll")).unwrap();
        std::os::unix::net::UnixListener::bind(real.join("socket.dll")).unwrap();
        for dir in [&real, &link] {
            let mode = MediaArchiveMode::STOCK_DIGITAL;
            let names = filenames(dir, &ResourceDlls::All, mode).unwrap();
            assert_eq!(names.len(), 1, "{}", dir.display());
            assert!(
                names
                    .values()
                    .all(|name| name.as_deref() == Some("config.ini"))
            );
        }
    }
}
