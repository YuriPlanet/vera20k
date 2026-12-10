//! The test of `map::actions` that binds and constructs the retail beacon in
//! a simulation (moved from its inline `tests` module, which the map crate
//! cannot build; the module's other tests stay there).

use crate::map::actions::*;
use crate::rules::ini_parser::IniFile;

#[test]
#[ignore = "slow; CI runs it"]
fn waypoint_cue_retail_beacon_binds_and_constructs_through_the_shared_asset_root() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut rules = retail.rules;
    let actions = parse_actions(&IniFile::from_str("[Actions]\nCUE=1,8,0,99,0,0,0,0,B\n"));
    let roots = trigger_anim_class_roots(&rules, &actions);
    assert_eq!(roots, ["BEACON"]);
    // Same strict owner used by both app load roots and saved resources.
    // Native BEACON controls read its physical ten-frame SHP and ART.
    rules.bind_scheduler_anim_assets(&roots, &assets, "TEM", "TEMPERATE");
    let mut sim = crate::sim::world::Simulation::with_seed(31);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session_mut_for_test()
        .install_waypoints(&std::collections::HashMap::from([(
            1,
            crate::map::waypoints::Waypoint {
                index: 1,
                rx: 10,
                ry: 10,
            },
        )]));
    assert!(
        sim.trigger_drop_zone_flare(&rules, 1),
        "the retail asset closure admits the production constructor"
    );
}
