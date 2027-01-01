//! VERA's writable player profile. Retail settings are import sources only.

use std::io;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use std::io::Write;
use std::path::Path;

use crate::rules::ini_parser::IniFile;
use crate::util::case_insensitive_path::find;
use crate::util::config::PathsConfig;
use crate::util::ini_writer::replace_ini_section;

pub use crate::util::config::{FILENAME, profile_path as path};

/// Import once, before any of the profile's owners load their sections. Keep
/// the old files byte-for-byte, including profiles outside the retail folder.
pub fn import_legacy(paths: &PathsConfig) -> io::Result<()> {
    paths.commit_migration()?;
    let destination = path(paths.settings_dir());
    let setup = match crate::util::file_system::read(&destination) {
        Ok(bytes) if crate::util::config::needs_import(&bytes) => Some(bytes),
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let sources = [paths.legacy_settings_dir(), paths.ra2_dir.as_path()];
    let profile = first_profile(paths, setup.as_deref())?;
    crate::util::file_system::create_dir_all(paths.settings_dir())?;
    // These retain their own schemas and owners, but move out of the retail
    // folder with the options they accompany.
    for name in ["wolinfoMD.ini", "coopsave.ini"] {
        if find(paths.settings_dir(), name).is_none()
            && let Some(bytes) = read_legacy(&sources, name)?
        {
            create_new(&paths.settings_dir().join(name), &bytes)?;
        }
    }
    // Even an empty profile records that import has happened. Deleting/resetting
    // a section later must not bring an old retail preference back.
    if setup.is_none() {
        return create_new(&destination, &profile);
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    return crate::util::config::publish_profile(&destination, &profile);
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    crate::util::file_system::write(&destination, profile)
}

fn first_profile(paths: &PathsConfig, setup: Option<&[u8]>) -> io::Result<Vec<u8>> {
    let legacy = legacy_snapshot(paths)?;
    let Some(setup) = setup else {
        return Ok(legacy);
    };
    let setup = crate::util::ini_writer::remove_ini_keys(setup, "Paths", &["ImportSettings"]);
    Ok(crate::util::ini_writer::fill_missing_settings(
        &setup, &legacy,
    ))
}

/// The desktop editor compares this preview with the committed profile on
/// Apply. Import and preview must produce exactly the same bytes.
pub fn options_snapshot(paths: &PathsConfig, installed: bool) -> io::Result<(Vec<u8>, bool)> {
    let existing = match crate::util::file_system::read(path(paths.settings_dir())) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let bytes = paths.preview_migration(existing)?;
    if installed
        && bytes
            .as_deref()
            .is_none_or(crate::util::config::needs_import)
    {
        Ok((first_profile(paths, bytes.as_deref())?, false))
    } else {
        let saved = bytes.is_some();
        Ok((bytes.unwrap_or_default(), saved))
    }
}

/// Preview exactly what initial import would read, without creating a profile.
pub fn legacy_snapshot(paths: &PathsConfig) -> io::Result<Vec<u8>> {
    let sources = [paths.legacy_settings_dir(), paths.ra2_dir.as_path()];
    let mut profile = read_legacy(&sources, "RA2MD.INI")?.unwrap_or_default();
    if let Some(keyboard) = read_legacy(&sources, "KeyboardMD.ini")? {
        let ini = IniFile::from_bytes(&keyboard)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        if let Some(hotkeys) = ini.section("Hotkey") {
            profile = replace_ini_section(
                &profile,
                "Hotkey",
                &hotkeys.raw_entries().collect::<Vec<_>>(),
            );
        }
    }
    // A retail INI may supply options, but cannot select another game,
    // a writable folder or different resource roots.
    Ok(crate::util::ini_writer::remove_ini_sections(
        &profile,
        |name| name.eq_ignore_ascii_case("Paths") || name.eq_ignore_ascii_case("INI"),
    ))
}

fn read_legacy(directories: &[&Path], name: &str) -> io::Result<Option<Vec<u8>>> {
    for directory in directories {
        if let Some(path) = find(directory, name) {
            return crate::util::file_system::read(path).map(Some);
        }
    }
    Ok(None)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn create_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => match file
            .write_all(bytes)
            .and_then(|()| crate::util::file_system::sync_file(&file))
        {
            Ok(()) => {
                drop(file);
                crate::util::file_system::commit_storage()
            }
            Err(error) => {
                drop(file);
                let _ = crate::util::file_system::remove_file(path);
                Err(error)
            }
        },
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn read_regular_bytes(path: &Path) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut file = crate::util::file_system::regular_file(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn read_regular_bytes(path: &Path) -> io::Result<Vec<u8>> {
    crate::util::file_system::read(path)
}

/// Read current disk bytes for every update, so independent section owners
/// cannot erase each other's newer settings.
pub fn update(directory: &Path, transform: impl FnOnce(&[u8]) -> Vec<u8>) -> io::Result<()> {
    crate::util::file_system::create_dir_all(directory)?;
    update_with(
        directory,
        read_regular_bytes,
        |path, bytes| crate::util::file_system::write_regular_atomic(path, bytes),
        transform,
    )
}

pub fn update_with(
    directory: &Path,
    read: impl FnOnce(&Path) -> io::Result<Vec<u8>>,
    write: impl FnOnce(&Path, &[u8]) -> io::Result<()>,
    transform: impl FnOnce(&[u8]) -> Vec<u8>,
) -> io::Result<()> {
    let path = path(directory);
    let input = match read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    write(&path, &transform(&input))
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn create_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match crate::util::file_system::write_new(path, bytes) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::app::frontend::startup_options::RetailStartupOptions;
    use crate::app::input::hotkeys::HotkeyCommand;
    use crate::app::persistence::{keyboard, options_profile::RetailOptionsLoad};
    use crate::util::config::GameConfig;

    #[test]
    fn imports_once_without_changing_retail_files_and_preserves_all_sections() {
        let root = std::env::temp_dir().join(format!("vera-profile-import-{}", std::process::id()));
        let retail = root.join("retail");
        let settings = root.join("profile");
        std::fs::create_dir_all(&retail).unwrap();
        let original = b"; retail\r\n[Audio]\r\nSoundVolume=0.25\r\n[Skirmish]\r\nName=\xE9\r\n";
        let hotkeys = b"[Hotkey]\nStopObject=88\n";
        std::fs::write(retail.join("ra2md.ini"), original).unwrap();
        std::fs::write(retail.join("KEYBOARDMD.INI"), hotkeys).unwrap();
        std::fs::create_dir(&settings).unwrap();
        let previous = b"[Audio]\nSoundVolume=0.6\n[Skirmish]\nName=\xE9\n";
        std::fs::write(settings.join("RA2MD.INI"), previous).unwrap();
        std::fs::write(retail.join("coopsave.ini"), b"[Progress]\nCurrentMap=2\n").unwrap();
        std::fs::write(
            settings.join(FILENAME),
            b"[Paths] ; Jos\xe9\nGameDir=../retail\nImportSettings=yes\n",
        )
        .unwrap();
        let config = GameConfig::load_from(&settings, &root.join("vera20k")).unwrap();
        import_legacy(&config.paths).unwrap();
        let data = std::fs::read(path(&settings)).unwrap();
        assert!(!crate::util::config::needs_import(&data));
        assert!(data.starts_with(b"[Paths] ; Jos\xe9\nGameDir=../retail\n"));
        let profile = RetailOptionsLoad::from_settings(&settings, &RetailStartupOptions::default())
            .retained_profile;
        assert_eq!(profile.sound_volume(), 0.6);
        assert_eq!(
            keyboard::reload(&settings, None).first_key(HotkeyCommand::StopObject),
            Some(88)
        );
        assert!(
            std::fs::read(path(&settings))
                .unwrap()
                .windows(previous.len())
                .any(|bytes| bytes == previous)
        );
        assert_eq!(
            std::fs::read(settings.join("coopsave.ini")).unwrap(),
            b"[Progress]\nCurrentMap=2\n"
        );
        keyboard::reset(&settings, Some(b"[Hotkey]\nStopObject=83\n"));
        profile.commit_settings(&settings).unwrap();
        import_legacy(&config.paths).unwrap();
        assert_eq!(
            keyboard::reload(&settings, None).first_key(HotkeyCommand::StopObject),
            Some(83)
        );
        assert_eq!(std::fs::read(retail.join("ra2md.ini")).unwrap(), original);
        assert_eq!(
            std::fs::read(retail.join("KEYBOARDMD.INI")).unwrap(),
            hotkeys
        );
        assert_eq!(std::fs::read(settings.join("RA2MD.INI")).unwrap(), previous);
        assert!(
            std::fs::read(path(&settings))
                .unwrap()
                .windows(6)
                .any(|bytes| bytes == b"Name=\xE9")
        );
        assert!(!retail.join(FILENAME).exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn update_replaces_atomically_and_rejects_symlinks() {
        let root = std::env::temp_dir().join(format!(
            "vera-profile-atomic-symlink-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        update(&root, |_| b"[VERA]\nZoom=150\n".to_vec()).unwrap();
        assert_eq!(std::fs::read(path(&root)).unwrap(), b"[VERA]\nZoom=150\n");
        let leftover_tmp: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftover_tmp.is_empty());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = root.join("outside.ini");
            std::fs::write(&outside, b"KEEP").unwrap();
            let linked_dir = root.join("linked");
            std::fs::create_dir_all(&linked_dir).unwrap();
            symlink(&outside, linked_dir.join(FILENAME)).unwrap();
            assert_eq!(
                update(&linked_dir, |_| b"OVERWRITE".to_vec())
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(std::fs::read(&outside).unwrap(), b"KEEP");

            let dangling_dir = root.join("dangling");
            let missing_target = root.join("must-not-exist.ini");
            std::fs::create_dir_all(&dangling_dir).unwrap();
            symlink(&missing_target, dangling_dir.join(FILENAME)).unwrap();
            assert_eq!(
                update(&dangling_dir, |_| b"OVERWRITE".to_vec())
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert!(!missing_target.exists());
        }

        let _ = std::fs::remove_dir_all(&root);
    }
}
