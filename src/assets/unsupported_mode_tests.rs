// portable regression tests for client_install::unsupported_mode_names.
// included as a child module of client_install.rs under
// cfg(all(test, tests_assets)); super::* provides client_install and the
// module imports. test_directory gives an isolated temporary root; std::fs
// writes the fixtures below it. no external dependencies, installed games,
// network, shell or environment variables are used.

use super::*;
use crate::assets::asset_manager::test_support::TestDirectory;

// write utf-8 fixture bytes under the temporary root, creating parent
// directories as needed.
fn write_fixture(dir: &TestDirectory, relative: &str, contents: &str) {
    let path = dir.path().join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, contents).unwrap();
}

fn read_bytes(root: &std::path::Path, relative: &str) -> Vec<u8> {
    std::fs::read(root.join(relative)).unwrap()
}

fn definitions_with_catalog(catalog: &str) -> String {
    format!("[Settings]\nMPMapsPath={catalog}\n")
}

// no client definitions at all: an empty list, never an error.
#[test]
fn unsupported_mode_names_absent_definitions_is_empty() {
    let dir = TestDirectory::new("unsupported-absent-definitions");
    assert_eq!(
        ClientInstall::unsupported_mode_names(dir.path()).unwrap(),
        Vec::<String>::new()
    );
}

// definitions present but no mpmaps path and no default catalog: empty.
#[test]
fn unsupported_mode_names_missing_default_catalog_is_empty() {
    let dir = TestDirectory::new("unsupported-missing-default-catalog");
    write_fixture(&dir, "Resources/ClientDefinitions.ini", "[Settings]\n");
    assert_eq!(
        ClientInstall::unsupported_mode_names(dir.path()).unwrap(),
        Vec::<String>::new()
    );
}

// an empty mpmaps path falls back to the default catalog, so a missing
// default catalog still yields an empty list.
#[test]
fn unsupported_mode_names_empty_mpmaps_path_uses_default_catalog() {
    let dir = TestDirectory::new("unsupported-empty-mpmaps-path");
    write_fixture(
        &dir,
        "Resources/ClientDefinitions.ini",
        "[Settings]\nMPMapsPath=\n",
    );
    assert_eq!(
        ClientInstall::unsupported_mode_names(dir.path()).unwrap(),
        Vec::<String>::new()
    );
}

// an explicitly configured catalog that does not exist is an error naming
// the configured catalog.
#[test]
fn unsupported_mode_names_configured_missing_catalog_is_error() {
    let dir = TestDirectory::new("unsupported-configured-missing-catalog");
    write_fixture(
        &dir,
        "Resources/ClientDefinitions.ini",
        &definitions_with_catalog("INI/MPMaps.ini"),
    );
    assert_eq!(
        ClientInstall::unsupported_mode_names(dir.path()),
        Err("Client map catalog is unavailable: INI/MPMaps.ini".to_string())
    );
}

// a configured catalog escaping the root with ../ is an error.
#[test]
fn unsupported_mode_names_parent_escape_is_error() {
    let dir = TestDirectory::new("unsupported-parent-escape");
    write_fixture(
        &dir,
        "Resources/ClientDefinitions.ini",
        &definitions_with_catalog("../outside.ini"),
    );
    assert!(ClientInstall::unsupported_mode_names(dir.path()).is_err());
}

// an unsafe root path propagates as an error: a nonexistent root cannot be
// canonicalized, unlike a real parent directory.
#[test]
fn unsupported_mode_names_unsafe_root_path_is_error() {
    let dir = TestDirectory::new("unsupported-unsafe-root");
    write_fixture(&dir, "Resources/ClientDefinitions.ini", "[Settings]\n");
    assert!(ClientInstall::unsupported_mode_names(&dir.path().join("no-such-root")).is_err());
}

// game modes rows carry numeric keys and mode names as values: the value is
// reported, the numeric key is not. unsupported sections are marked with
// forcedoptions and basesection.
#[test]
fn unsupported_mode_names_reports_values_not_numeric_keys() {
    let dir = TestDirectory::new("unsupported-values-not-keys");
    write_fixture(
        &dir,
        "Resources/ClientDefinitions.ini",
        &definitions_with_catalog("INI/MPMaps.ini"),
    );
    write_fixture(
        &dir,
        "INI/MPMaps.ini",
        concat!(
            "[GameModes]\n",
            "1=Alpha\n",
            "2=Bravo\n",
            "\n",
            "[Alpha]\n",
            "ForcedOptions=X=1\n",
            "\n",
            "[Bravo]\n",
            "BaseSection=Generic\n",
        ),
    );
    assert_eq!(
        ClientInstall::unsupported_mode_names(dir.path()).unwrap(),
        vec!["Alpha".to_string(), "Bravo".to_string()]
    );
}

// supported modes are excluded; declaration order and original spelling are
// preserved.
#[test]
fn unsupported_mode_names_preserves_order_and_spelling_excluding_supported() {
    let dir = TestDirectory::new("unsupported-order-and-spelling");
    write_fixture(
        &dir,
        "Resources/ClientDefinitions.ini",
        &definitions_with_catalog("INI/MPMaps.ini"),
    );
    write_fixture(
        &dir,
        "INI/MPMaps.ini",
        concat!(
            "[GameModes]\n",
            "1=Co-op Operation\n",
            "2=Golden Sky\n",
            "3=Nightmare\n",
            "\n",
            "[Co-op Operation]\n",
            "BaseSection=CoopBase\n",
            "\n",
            "[Golden Sky]\n",
            "BaseSection=SkyBase\n",
            "\n",
            "[Nightmare]\n",
            "Difficulty=3\n",
        ),
    );
    assert_eq!(
        ClientInstall::unsupported_mode_names(dir.path()).unwrap(),
        vec!["Co-op Operation".to_string(), "Golden Sky".to_string()]
    );
}

// empty mode names are skipped, and ascii-insensitive duplicates collapse to
// the first declaration with its original spelling.
#[test]
fn unsupported_mode_names_skips_empty_and_ascii_duplicates() {
    let dir = TestDirectory::new("unsupported-empty-and-duplicates");
    write_fixture(
        &dir,
        "Resources/ClientDefinitions.ini",
        &definitions_with_catalog("INI/MPMaps.ini"),
    );
    write_fixture(
        &dir,
        "INI/MPMaps.ini",
        concat!(
            "[GameModes]\n",
            "1=Alpha\n",
            "2=\n",
            "3=ALPHA\n",
            "4=  \n",
            "5=Bravo\n",
            "\n",
            "[Alpha]\n",
            "ForcedOptions=X=1\n",
            "\n",
            "[Bravo]\n",
            "BaseSection=Generic\n",
        ),
    );
    assert_eq!(
        ClientInstall::unsupported_mode_names(dir.path()).unwrap(),
        vec!["Alpha".to_string(), "Bravo".to_string()]
    );
}

// the query is read-only: fixture bytes and the client_install::read result
// are unchanged before and after the query.
#[test]
fn unsupported_mode_names_leaves_fixtures_and_read_result_unchanged() {
    let dir = TestDirectory::new("unsupported-read-only");
    write_fixture(
        &dir,
        "Resources/ClientDefinitions.ini",
        &definitions_with_catalog("INI/MPMaps.ini"),
    );
    write_fixture(
        &dir,
        "INI/MPMaps.ini",
        concat!(
            "[GameModes]\n",
            "1=Alpha\n",
            "\n",
            "[Alpha]\n",
            "ForcedOptions=X=1\n",
        ),
    );

    let definitions_before = read_bytes(dir.path(), "Resources/ClientDefinitions.ini");
    let catalog_before = read_bytes(dir.path(), "INI/MPMaps.ini");
    let read_before = ClientInstall::read(dir.path()).unwrap();

    let modes = ClientInstall::unsupported_mode_names(dir.path()).unwrap();
    assert_eq!(modes, vec!["Alpha".to_string()]);

    let definitions_after = read_bytes(dir.path(), "Resources/ClientDefinitions.ini");
    let catalog_after = read_bytes(dir.path(), "INI/MPMaps.ini");
    let read_after = ClientInstall::read(dir.path()).unwrap();

    assert_eq!(definitions_before, definitions_after);
    assert_eq!(catalog_before, catalog_after);
    assert_eq!(read_before, read_after);
}
