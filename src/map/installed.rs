//! Install editable Arctic Circle scenarios in the player's Maps folder.
mod crossings;
pub(super) use crossings::shade_preview;

use crate::assets::asset_manager::AssetManager;
use crate::util::{case_insensitive_path, file_system as fs};
use std::io;
use std::path::Path;

pub const ARCTIC_MAP: &str = "Arctic_Circle_16_Ice_Passages.map";
pub(super) const ICE_CROSSINGS: &str = "8_Arctic_Circle_Ice_Crossings.yrm";
pub(super) const SPLIT_ICE: &str = "8_Arctic_Circle_Split_Ice.yrm";
const RECEIPT: &str = ".Arctic_Circle_16_Ice_Passages.installed";
const CROSSINGS_RECEIPT: &str = ".8_Arctic_Circle_Ice_Crossings.installed";
const SPLIT_RECEIPT: &str = ".8_Arctic_Circle_Split_Ice.installed";

/// Record the first installation even if the player already had a copy.
/// Subsequent launches respect edits and deletions.
pub fn install_arctic_map(
    maps_dir: &Path,
    read_package: impl FnOnce() -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    install_once(maps_dir, ARCTIC_MAP, RECEIPT, || read_package().map(Some))
}

pub(super) fn install_ice_crossings(maps_dir: &Path, assets: &AssetManager) -> io::Result<()> {
    use crossings::Layout;
    let install = |name, receipt, layout| {
        install_once(maps_dir, name, receipt, || {
            crossings::from_install(assets, layout).map_err(io::Error::other)
        })
    };
    // Each layout has its own installation history, including player edits
    // and deletions made before Split Ice was available.
    let original = install(ICE_CROSSINGS, CROSSINGS_RECEIPT, Layout::Crossings);
    let split = install(SPLIT_ICE, SPLIT_RECEIPT, Layout::Split);
    original.and(split)
}

fn install_once(
    maps_dir: &Path,
    name: &str,
    receipt: &str,
    prepare: impl FnOnce() -> io::Result<Option<Vec<u8>>>,
) -> io::Result<()> {
    let receipt = maps_dir.join(receipt);
    if fs::try_exists(&receipt)? {
        return Ok(());
    }
    if case_insensitive_path::find(maps_dir, name).is_none() {
        // An incomplete install may gain the original scenario later.
        let Some(bytes) = prepare()? else {
            return Ok(());
        };
        fs::create_dir_all(maps_dir)?;
        write_if_absent(&maps_dir.join(name), &bytes)?;
    }
    write_if_absent(&receipt, b"")
}

fn write_if_absent(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::write_new(path, bytes) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

/// Windows installs directly into Maps by default. App bundles and custom
/// profiles need a writable copy. Source checkouts also ship the loose file.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn install_desktop_map(maps_dir: &Path) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let packaged = exe
        .parent()
        .and_then(|dir| crate::util::platform_dir::packaged_resource_dir(dir, "Maps"));
    let source_dir = packaged.or_else(|| {
        let cwd = std::env::current_dir().ok()?;
        cwd.join("src/map/mod.rs")
            .is_file()
            .then(|| cwd.join("data/Maps"))
    });
    let Some(source_dir) = source_dir else {
        return Ok(());
    };
    let source = source_dir.join(ARCTIC_MAP);
    if !source.is_file() {
        return Ok(());
    }
    install_arctic_map(maps_dir, || fs::read(source))
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn missing_or_replaced_stock_map_does_not_install_or_leave_a_receipt() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("Maps");
        for name_collision in [false, true] {
            if name_collision {
                fs::write_new(
                    root.path().join("XMP22S8.MAP"),
                    b"[Basic]\nName=Different map\n",
                )
                .unwrap();
            }
            let assets = AssetManager::from_loose_root_for_test(root.path());
            install_ice_crossings(&dir, &assets).unwrap();
            assert!(!dir.join(ICE_CROSSINGS).exists());
            assert!(!dir.join(CROSSINGS_RECEIPT).exists());
            assert!(!dir.join(SPLIT_ICE).exists());
            assert!(!dir.join(SPLIT_RECEIPT).exists());
        }
    }

    #[test]
    fn an_existing_eight_player_map_is_kept_and_has_its_own_receipt() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join(ICE_CROSSINGS.to_ascii_lowercase());
        fs::write_new(&file, b"player edit").unwrap();
        let assets = AssetManager::from_loose_root_for_test(root.path());
        install_ice_crossings(root.path(), &assets).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"player edit");
        assert!(root.path().join(CROSSINGS_RECEIPT).is_file());
        assert!(!root.path().join(SPLIT_RECEIPT).exists());
        assert!(!root.path().join(RECEIPT).exists());
    }

    #[test]
    fn first_launch_installs_a_complete_map_and_respects_later_removal() {
        let root = tempfile::tempdir().unwrap();
        let maps = root.path().join("Maps");
        assert!(install_arctic_map(&maps, || Err(io::ErrorKind::NotFound.into())).is_err());
        install_arctic_map(&maps, || Ok(b"packaged map".to_vec())).unwrap();
        let file = maps.join(ARCTIC_MAP);
        assert_eq!(fs::read(&file).unwrap(), b"packaged map");
        fs::remove_file(&file).unwrap();
        install_arctic_map(&maps, || panic!("map was already installed")).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn existing_copy_keeps_its_contents_and_filename() {
        let maps = tempfile::tempdir().unwrap();
        let file = maps.path().join(ARCTIC_MAP.to_ascii_lowercase());
        fs::write(&file, b"player edit").unwrap();
        install_arctic_map(maps.path(), || panic!("player already has a copy")).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"player edit");
        assert_eq!(fs::read_dir(maps.path()).unwrap().count(), 2);
    }
}
