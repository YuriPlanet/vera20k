//! Bounded native catalog/filename controls from Ares10063660/100639C0/10063920.
//! The corpus executes original ReadString and secure copy; it does not certify
//! installed hooks, physical startup, queue timing, saves or audible playback.

use super::*;
use serde_json::Value;

fn controls() -> &'static [Value] {
    crate::test_fixture::json("tools/spatial_oracle/ares_eva.json")["read_bind"]["controls"]
        .as_array()
        .unwrap()
}

#[test]
fn registered_none_spellings_are_resolved_before_side_none_handling() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for row in controls()
        .iter()
        .filter(|row| row["kind"] == "none_tag_precedence")
    {
        let mut ini = String::from("[EVATypes]\n");
        for (index, tag) in row["tags"].as_array().unwrap().iter().enumerate() {
            ini.push_str(&format!("{index}={}\n", tag.as_str().unwrap()));
        }
        let registry = EvaRegistry::from_ini(&IniFile::from_str(&ini));
        let expected = row["registered"]
            .as_bool()
            .unwrap()
            .then(|| i32::try_from(row["resolved"].as_i64().unwrap()).unwrap());
        assert_eq!(
            registry.voice_index_for_tag(row["input"].as_str().unwrap()),
            expected,
            "{row}",
        );
    }
}
