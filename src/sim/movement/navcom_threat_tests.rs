//! Original controls for the Foot threat-avoidance getter a path search reads.

use crate::sim::components::NavigationState;
use crate::util::native_x87::NativeF64Bits;

#[test]
fn original_nullable_team_getter_controls() {
    let packet = crate::test_fixture::json("tools/spatial_oracle/astar_threat_inputs.json");
    let mut nav = NavigationState::at_frame(37);
    assert_eq!(nav.path_threat_coefficient(), NativeF64Bits::POSITIVE_ZERO);
    let rows = packet["getter"].as_array().unwrap();
    assert_eq!(rows.len(), 12);
    for row in rows {
        let retained = NativeF64Bits::from_bits(
            u64::from_str_radix(row["coefficient_bits"].as_str().unwrap(), 16).unwrap(),
        );
        nav.retain_threat_avoidance_after_unlimbo(retained);
        let expected = NativeF64Bits::from_bits(
            u64::from_str_radix(row["returned_bits"].as_str().unwrap(), 16).unwrap(),
        );
        assert_eq!(
            nav.path_threat_coefficient_for_team(row["team_flag"] == 1),
            expected,
            "{row}"
        );
        assert_eq!(
            nav.path_threat_coefficient(),
            retained,
            "the Team override must not overwrite Foot+530"
        );
    }
}
