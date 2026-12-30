//! Animations made at the zero coordinate, as a vehicle does that dies inside
//! its factory, in a match played from a CnCNet recording and in others.

use super::*;
use crate::rules::cncnet_client::CncnetClient::{self, V9_5_3, V9_5_4};
use crate::rules::recording_rules::RecordingRules;

/// Whether an animation of a `[A]` with `art` made at `coord` is on Display and
/// on Logic, its height, and whether the store still holds it 40 frames later.
fn placed(client: Option<CncnetClient>, art: &str, coord: (i32, i32, i32)) -> (bool, i32, bool) {
    let mut rules = runtime_rules(&format!("[A]\n{art}\n"), &[("A", 10)]);
    rules.set_recording_for_test(client.map(RecordingRules::new));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let type_id = sim.interner.intern("A");
    let coord = AnimWorldCoord {
        x: coord.0,
        y: coord.1,
        z: coord.2,
    };
    let id = sim
        .spawn_anim_at_world(&rules, runtime_descriptor(type_id, 0), coord)
        .unwrap();
    let displayed = (0..5).any(|index| {
        let layer = crate::sim::world::display_layers::DisplayLayer::from_index(index).unwrap();
        sim.substrate.display.members(layer).contains(&id)
    });
    assert_eq!(displayed, sim.logic_order().contains(&id));
    let z = sim.substrate.anims.get(id).unwrap().world_coord().z;
    for _ in 0..40 {
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
    }
    (displayed, z, sim.substrate.anims.get(id).is_some())
}

#[test]
fn a_recordings_anim_at_the_zero_coordinate_is_never_placed() {
    let level = crate::rules::ruleset::RuleSet::empty_for_test()
        .general
        .flight_level;
    assert!(level > 0);
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        let recorded = client.is_some();
        for (art, height) in [
            ("Layer=Ground", 0),
            ("Layer=Air", level),
            ("Layer=Top", level),
            ("Bouncer=yes", level),
        ] {
            let height = if recorded { height } else { 0 };
            assert_eq!(
                placed(client, art, (0, 0, 0)),
                (!recorded, height, recorded),
                "{client:?} {art}"
            );
            for coord in [(2816, 2944, 0), (2816, 0, 0), (0, 0, 104)] {
                assert!(placed(client, art, coord).0, "{client:?} {art} {coord:?}");
            }
        }
        // A meteor moves its start up and aside first.
        let meteor = placed(client, "IsMeteor=yes", (0, 0, 0));
        assert!(meteor.0, "{client:?}");
    }
}
