//! Phobos `[ShieldTypes]` reader regressions.

use super::*;
use crate::rules::ini_parser::IniFile;

#[test]
fn registry_walk_reads_duplicate_keys_through_name_reader() {
    let stored = "B".repeat(31);
    let incoming = format!("{stored}x");
    let mut catalog = ShieldTypeCatalog::default();
    catalog.apply_pass(&IniFile::from_str(&format!(
        "[ShieldTypes]\nROOT=SHORT\nROOT={incoming}\nSHOW=TAIL\n"
    )));
    assert_eq!(
        catalog.names().collect::<Vec<_>>(),
        [stored.as_str(), stored.as_str(), "TAIL"]
    );
}
