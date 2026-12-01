//! Ares 3.0 trigger events and actions (TEventExt::HasOccured 1004F7A0,
//! TActionExt::Execute 100396C0) through the production Tag owners and the
//! raise sites cited beside the code.

use super::tests::event_ingress_fixture_with_rules;
use super::*;
use crate::sim::world::trigger_play_sound_at_random_waypoint;

/// PlayAudioAtRandomWP's replacement (10039B60, hook 0x6E1780) draws only
/// when some waypoint is defined.
#[test]
fn random_waypoint_sound_without_waypoints_draws_nothing() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, _overlays, _houses) = event_ingress_fixture_with_rules("");
    sim.session
        .install_waypoints(&std::collections::HashMap::new());
    let before = sim.scenario_rng.logical_state();
    assert!(trigger_play_sound_at_random_waypoint(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.super_weapons,
        None,
        &rules,
        &mut FrameEffects::default()
    ));
    assert_eq!(sim.scenario_rng.logical_state(), before);
}
