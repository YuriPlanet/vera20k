//! Ares 3.0 trigger events and actions (TEventExt::HasOccured 1004F7A0,
//! TActionExt::Execute 100396C0) through the production Tag owners and the
//! raise sites cited beside the code.

use super::tests::event_ingress_fixture_with_rules;
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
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

#[test]
fn category_scan_counts_only_the_requested_type_and_house() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n0=SCANINF\n[SCANINF]\nStrength=100\nInsignificant=yes\n",
    ))
    .unwrap();
    assert!(rules.object("SCANINF").unwrap().insignificant);
    let mut entities = crate::sim::entity_store::EntityStore::new();
    for (id, name, house, category) in [
        (1, "WRONGINF", "Americans", EntityCategory::Infantry),
        (2, "SCANINF", "Americans", EntityCategory::Unit),
        (3, "SCANINF", "Russians", EntityCategory::Infantry),
        (4, "SCANINF", "Americans", EntityCategory::Infantry),
    ] {
        entities.insert(
            crate::sim::game_entity::GameEntity::test_default_of_category(
                id, name, house, 10, 10, category,
            ),
        );
    }
    let interner = crate::sim::intern::test_interner();
    let simulation = Simulation::new();
    let session = simulation.session();
    let houses = crate::sim::houses::Houses::default();
    let evaluate = |kind, value, house| {
        super::ares::ares_has_occurred(
            &entities,
            &interner,
            session,
            &houses,
            &crate::map::events::EventCondition {
                kind,
                value,
                type_name: Some("SCANINF".into()),
                team_name: None,
            },
            TagEventInput::default(),
            house,
            &rules,
        )
    };
    let americans = interner.get("Americans");
    assert!(americans.is_some());
    assert_eq!(evaluate(60, 2, None), Some(true));
    assert_eq!(evaluate(60, 3, None), Some(false));
    assert_eq!(evaluate(81, 1, americans), Some(true));
    assert_eq!(evaluate(81, 2, americans), Some(false));
}
