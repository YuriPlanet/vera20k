//! Retained Side EVA field controls from Ares1002D9F0/1002E190/1002B450,
//! tag reader1002EC00 and scalar save/load1002D516/1002D2EE. The native corpus
//! covers component reads and one framed scalar, not an entire Side savefile.

use super::*;
use crate::util::save_codec;
use serde_json::Value;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/ares_eva.json")
}

fn integer(row: &Value, field: &str) -> i32 {
    i32::try_from(row[field].as_i64().unwrap()).unwrap()
}

fn read(state: &mut AresSideState, id: &str, pass: &IniFile, eva: &EvaRegistry) {
    state.read_pass(id, 0, pass, eva, &SideRegisteredTypes::default(), |_| None);
}

#[test]
fn retained_side_save_roundtrip_preserves_native_signed_eva_scalars_without_catalog_clamp() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    // VERA's enclosing serde format is its own save format. Only this retained
    // signed field's value and four payload bytes are compared with native;
    // the native extension framing and entire Side/OLE record are excluded.
    let empty_catalog = EvaRegistry::default();
    for row in corpus()["scalar_roundtrips"].as_array().unwrap() {
        let mut state = AresSideState::default();
        read(&mut state, "ThirdSide", &IniFile::empty(), &empty_catalog);
        state.fields.eva_voice_index = integer(row, "input");
        let payload = save_codec::serialize(&state.fields.eva_voice_index).unwrap();
        let payload_hex: String = payload.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(payload_hex, row["payload_hex"].as_str().unwrap(), "{row}");

        let bytes = save_codec::serialize(&state).unwrap();
        let sidebar = (
            state.fields.sidebar_mix_file_index,
            state.fields.sidebar_yuri_file_names,
        );
        state.fields.eva_voice_index = integer(row, "overwrite_before_load");
        assert_eq!(state.fields.eva_voice_index, 99);
        state = save_codec::deserialize(&bytes).unwrap();
        assert_eq!(
            state.fields.eva_voice_index,
            integer(row, "restored"),
            "{row}"
        );
        assert_eq!(state.phase, 2);
        assert_eq!(
            (
                state.fields.sidebar_mix_file_index,
                state.fields.sidebar_yuri_file_names
            ),
            sidebar
        );
        // A later read without a recognized tag retains the serialized index,
        // including extra index4 with an empty current catalog and sentinel-1.
        read(
            &mut state,
            "ThirdSide",
            &IniFile::from_str("[ThirdSide]\nEVA.Tag=unknown\n"),
            &empty_catalog,
        );
        assert_eq!(
            state.fields.eva_voice_index,
            integer(row, "restored"),
            "{row}"
        );
    }
}
