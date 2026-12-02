//! The scenario-start reveal: the Event 48 tags of the map's initial objects receive
//! the neutral house's discovery dispatch.

use super::*;
use crate::sim::world::lifecycle::discover_techno;

#[test]
fn native_trigger_reveal_initial_event48_tags_receive_neutral_discovery_dispatch() {
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::UninitContext;
    let Some(raw_map) = crate::rules::retail_ini_fixture::retail_archive_bytes("SOV01UMD.MAP")
    else {
        return;
    };
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    let map = crate::map::map_file::MapFile::from_bytes(&raw_map).unwrap();
    let corpus = crate::sim::vision::discovery_corpus();
    let footprint = &corpus["full_startup_footprint"];
    assert_eq!(
        crate::util::sha256::sha256_hex(&raw_map),
        footprint["sources"]["sov01umd.map"]["sha256"]
    );
    assert!(
        footprint["event4_lead_intersection"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let mut compared = 0;
    for lead in footprint["admitted_structure_anchor_leads"]
        .as_array()
        .unwrap()
    {
        if lead["type"] != "GTGCAN" {
            continue;
        }
        let mut sim = Simulation::with_seed(31);
        let player = sim.interner.intern("Player");
        let owner = sim.interner.intern(lead["owner"].as_str().unwrap());
        sim.session.set_current_house_for_test(Some(player));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false),
        );
        sim.houses
            .register(HouseState::new(player, 0, None, true, 0, 10));
        sim.houses
            .register(HouseState::new(owner, 0, None, false, 0, 10));
        initialize_trigger_definitions(
            &sim.session,
            &mut sim.trigger_runtime,
            &map,
            &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
            None,
            None,
            None,
        );
        let typ = sim.interner.intern("GTGCAN");
        let id = sim.substrate.allocate_stable_id();
        let mut entity = GameEntity::new_at_frame_for_test(
            id,
            integer(&lead["cell"][0]) as u16,
            integer(&lead["cell"][1]) as u16,
            4,
            0,
            owner,
            crate::sim::combat::Health::new(100),
            typ,
            crate::map::entities::EntityCategory::Structure,
            0,
            0,
            false,
            0,
        );
        entity.building_art.set_actually_placed_for_test(true);
        sim.substrate.entities.insert(entity);
        attach_object_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            id,
            Some(lead["tag"].as_str().unwrap()),
        );
        let tag = sim.trigger_runtime.attachments[&TagAttachment::Object(id)];
        let chain = sim.trigger_runtime.tag(tag).unwrap().triggers.clone();
        assert_eq!(chain.len(), 1);
        let trigger = sim.trigger_runtime.trigger(chain[0]).unwrap();
        let events = &sim.trigger_runtime.definitions.trigger_types[trigger.type_index].events;
        assert_eq!(events.len(), 1);
        assert_eq!(
            json!(events[0].condition.kind),
            lead["native_trigger"]["events"][0]["kind"]
        );
        assert_eq!(events[0].condition.kind, 48);
        let before = (*sim.trigger_runtime).clone();
        let (_, draws) = crate::sim::rng::trace_draws(|| {
            sim.with_object_placement_scope(|sim| {
                assert!(discover_techno(
                    &mut sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &sim.object_placement_scope,
                    &mut sim.houses,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    id,
                    owner,
                    UninitContext::new(&rules)
                ));
            });
            assert!(sim.trigger_runtime.dispatch_trace.is_empty());
            assert!(discover_techno(
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.interner,
                &sim.session,
                &sim.object_placement_scope,
                &mut sim.houses,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                player,
                UninitContext::new(&rules)
            ));
        });
        assert!(draws.is_empty());
        assert_eq!(sim.trigger_runtime.dispatch_trace, [(tag, 4)]);
        assert_eq!(*sim.trigger_runtime, before);
        assert!(sim.drain_trigger_effects().is_empty());
        assert!(!discover_techno(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            &sim.session,
            &sim.object_placement_scope,
            &mut sim.houses,
            &mut sim.power_states,
            &sim.trigger_runtime,
            id,
            player,
            UninitContext::new(&rules)
        ));
        assert_eq!(sim.trigger_runtime.dispatch_trace, [(tag, 4)]);
        compared += 1;
    }
    assert_eq!(compared, 2);
}
