//! Ares's INI syntax, which a thread that reads the Ares way loads with
//! (`ares_switch::ares_way`): each test opens that scope first.
use super::super::IniFile;

fn physical(ini: &IniFile, ordinal: usize) -> Vec<(&str, &str)> {
    ini.sections[ordinal].physical_entries().collect()
}

#[test]
fn fresh_load_renames_plus_keys_and_lists_a_repeated_key_last() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str("[BuildingTypes]\n+=GAPOWR\n+=GACNST\n[General]\nA=1\nB=2\nA=3\n");
    assert_eq!(
        physical(&ini, 0),
        [("var_0", "GAPOWR"), ("var_1", "GACNST")]
    );
    // INIClass_Parse_Override deletes the first A; the later entry is last.
    assert_eq!(physical(&ini, 1), [("B", "2"), ("A", "3")]);
    assert_eq!(ini.section("General").unwrap().get_for_test("A"), Some("3"));
}
