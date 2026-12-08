//! The test of `rules::foundation::custom_tests` that reads a whole retail Battle, which loads a
//! stock map through the engine (moved from that module, whose other
//! tests and fixtures stay in the rules crate).

use crate::rules::foundation::custom_tests::*;
use serde_json::Value;

#[test]
fn custom_outline_backing_and_cursor_match_native_direct_consumers() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::sim::docking::building_dock::foundation_exit_pair;
    let packet: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/rules_oracle/ares_foundation.json",
    ))
    .unwrap();
    let row = &packet["outline_backing"];
    let rules = rules(row);
    let foundation = &rules.object("CUSTOM_TEST").unwrap().foundation;
    assert_eq!(
        serde_json::json!(foundation.custom_outline().unwrap()),
        row["outline_backing"]
    );
    assert_eq!(
        serde_json::json!(foundation_exit_pair(foundation, 10)),
        row["index10"]
    );
    let bounds = foundation.cell_bounds();
    assert_eq!(
        serde_json::json!([
            (i32::from(bounds.2) - i32::from(bounds.0) + 1).max(1),
            (i32::from(bounds.3) - i32::from(bounds.1) + 1).max(1),
        ]),
        row["cursor_bounds"]
    );
    let cursor = (
        row["cursor_input"][0].as_u64().unwrap() as u16,
        row["cursor_input"][1].as_u64().unwrap() as u16,
    );
    let origin = foundation.placement_origin_at_cursor(cursor);
    assert_eq!(serde_json::json!(origin), row["marker_origin"]);
    assert_eq!(
        serde_json::json!([
            origin.0.wrapping_sub(cursor.0) as i16,
            origin.1.wrapping_sub(cursor.1) as i16,
        ]),
        row["cursor_offset"]
    );
    assert_eq!(row["marker_bool"], 1);
    assert!(row["code_unchanged"].as_bool().unwrap());
    assert_eq!(row["rng_states_before"], row["rng_states_after"]);
}
