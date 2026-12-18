//! The frozen player saves in `tools/save_compatibility/fixtures`, found by
//! what the folder holds instead of by a list: each `.sav` file there, its
//! bytes checked against `SHA256SUMS`, and the layout its header names.

use super::GameSnapshot;
use super::migration::layouts;

/// The folder, from the checkout root.
pub(super) const FOLDER: &str = "tools/save_compatibility/fixtures";

/// Each frozen save's name, its file name without `.sav`, in name order.
pub(super) fn names() -> Vec<String> {
    let directory = crate::test_fixture::checkout_root().join(FOLDER);
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "sav"))
        .map(|path| path.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

/// The frozen save `name` as stored, once its bytes match its line in
/// `SHA256SUMS`.
pub(super) fn stored(name: &str) -> Vec<u8> {
    let file_name = format!("{name}.sav");
    let path = crate::test_fixture::checkout_root()
        .join(FOLDER)
        .join(&file_name);
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let sums = crate::test_fixture::text("tools/save_compatibility/fixtures/SHA256SUMS");
    let digest = sums
        .lines()
        .filter_map(|line| line.split_once("  "))
        .find(|(_, listed)| *listed == file_name)
        .unwrap_or_else(|| panic!("missing source digest for {file_name}"))
        .0;
    assert_eq!(
        crate::util::sha256::sha256_hex(&bytes),
        digest,
        "{file_name}"
    );
    bytes
}

/// The frozen save `name`, decoded: some writers stored theirs compressed.
pub(super) fn decoded(name: &str) -> Vec<u8> {
    super::storage::decode(&stored(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// The layout the frozen save `name` holds.
pub(super) fn layout(name: &str) -> u32 {
    GameSnapshot::read_metadata(&decoded(name))
        .unwrap_or_else(|error| panic!("{name}: {error}"))
        .layout
}

/// The frozen save of `layout`, decoded, with its name: the first by name
/// when several hold it.
pub(super) fn of_layout(layout: u32) -> Option<(String, Vec<u8>)> {
    names()
        .into_iter()
        .map(|name| {
            let bytes = decoded(&name);
            (name, bytes)
        })
        .find(|(name, bytes)| {
            GameSnapshot::read_metadata(bytes)
                .unwrap_or_else(|error| panic!("{name}: {error}"))
                .layout
                == layout
        })
}

/// The frozen save whose layout is the newest in the save history, with that
/// layout: the first by name when several hold it.
pub(super) fn newest() -> Option<(String, u32)> {
    let history: Vec<u32> = layouts().collect();
    names()
        .into_iter()
        .filter_map(|name| {
            let layout = layout(&name);
            let age = history.iter().position(|&known| known == layout)?;
            Some((age, name, layout))
        })
        .min_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)))
        .map(|(_, name, layout)| (name, layout))
}
