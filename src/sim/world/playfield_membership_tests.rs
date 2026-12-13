//! Foot4DA63B..670 admits a BalloonHover actor before Process, using the
//! retained physical Cell. Cruise does not substitute a PerCell callback.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::ObjectAiCtx;

const PLAYFIELD: crate::sim::cell_rect::PlayfieldBounds =
    crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(20, 0, 0, 20, 8);

fn rules(balloon: bool) -> Option<crate::rules::retail_ini_fixture::RetailBattleRules> {
    let patch = if balloon {
        IniFile::from_str("")
    } else {
        IniFile::from_str("[JUMPJET]\nBalloonHover=no\n")
    };
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &patch,
    )?;
    let object = retail.rules.object("JUMPJET").unwrap();
    assert_eq!(object.balloon_hover, balloon);
    assert!(object.jumpjet);
    assert_eq!(
        object.locomotor,
        crate::rules::locomotor_type::LocomotorKind::Jumpjet
    );
    assert!(!retail.rules.object("MTNK").unwrap().balloon_hover);
    assert!(!retail.rules.object("SHAD").unwrap().balloon_hover);
    Some(retail)
}

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x4DA670);
    sim.playfield_bounds = Some(PLAYFIELD);
    sim.session.game_options_mut_for_test().short_game = false;
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    intern_rule_type_ids(&mut sim.interner, rules);
    for house in sim.houses.values_mut() {
        house.set_country_for_test(Some(house.name()));
    }
    sim.session
        .set_current_house_for_test(sim.interner.get("Americans"));
    sim
}

#[test]
fn foot_ai_promotes_a_stationary_balloon_using_the_retained_physical_cell() {
    for balloon in [true, false] {
        let Some(retail) = rules(balloon) else {
            return;
        };
        for alias in [false, true] {
            let mut sim = arena(&retail.rules);
            let actor = sim
                .spawn_object("JUMPJET", "Americans", 14, 12, 0, &retail.rules)
                .unwrap();
            resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &retail.rules);
            let (entity, status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(actor)
                .unwrap();
            // Supplied entry to the FootAI leaf, separate from the natural
            // reinforcement producer in the integration test below.
            status.set_in_playfield_for_test(false);
            if alias {
                // Raw world cell (526,11) aliases the allocated (14,12)
                // through Map565730's fixed512 index. Map578540 reads the
                // returned Cell coordinate, not this requested coordinate.
                entity.position.set_rx_for_test(526);
                entity.position.set_ry_for_test(11);
            }
            let before = position_world_coord(&entity.position);
            sim.advance_live_object_turn(actor, &retail.rules, &mut ObjectAiCtx::default())
                .unwrap();
            let (entity, status) = sim.entities().get_with_status(actor).unwrap();
            assert_eq!(position_world_coord(&entity.position), before);
            assert_eq!(
                status.in_playfield(),
                balloon,
                "FootAI admits only BalloonHover, including a stationary real-cell alias"
            );
            assert!(status.is_object_alive());
        }
    }
}
