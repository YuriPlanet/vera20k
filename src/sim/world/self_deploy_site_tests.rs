//! Unit What_Action's self-arm site tests (`0x0073FE95..0x00740115`) on
//! retail rules: a DeploysInto unit's placement with the unit lifted, and a
//! loaded transport's first-passenger land.

use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;
use crate::sim::world::Simulation;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::world_orders::unit_self_deploy_site_refused;

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x24);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    sim
}

/// On clear ground the MCV's own cell lies inside its Construction Yard's
/// foundation (origin one cell north-west), so only the lift admits it; a
/// tank on the foundation refuses it.
#[test]
fn an_mcv_offers_no_deploy_where_its_yard_cannot_stand() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let mcv = sim
        .spawn_object("AMCV", "Americans", 12, 12, 0, rules)
        .expect("mcv");
    assert!(!unit_self_deploy_site_refused(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        mcv,
        rules,
        None
    ));
    let yard = rules.object("GACNST").expect("yard");
    assert!(
        !crate::sim::build_site::can_place_building_at(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
            None,
            yard,
            (11, 11),
            None,
            None,
            None,
        ),
        "the unlifted MCV stands on its own foundation"
    );
    sim.spawn_object("HTNK", "Russians", 14, 14, 0, rules)
        .expect("tank on the foundation's far corner");
    assert!(unit_self_deploy_site_refused(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        mcv,
        rules,
        None
    ));
}

/// An Amphibious Transport (`[LCRF] SpeedType=Hover`) whose first passenger
/// is a GI refuses below1% on Beach, but admits Clear just above1% and the
/// explicit Water exception. The old integer-percent gate admitted0.5%.
#[test]
#[ignore = "slow; CI runs it"]
fn a_loaded_transport_on_a_beach_offers_no_deploy() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &crate::rules::ini_parser::IniFile::from_str(
            "[Clear]\nFoot=1.00001%\n[Beach]\nFoot=0.5%\n",
        ),
    ) else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let transport = sim
        .spawn_object("LCRF", "Americans", 12, 12, 0, rules)
        .expect("transport");
    let gi = sim
        .spawn_object("E1", "Americans", 20, 20, 0, rules)
        .expect("gi");
    let mut cargo = crate::sim::passenger::PassengerCargo::new(12, 0.0);
    cargo.board_forced_chain(&[(gi, 1.0)]);
    sim.entities_mut_for_test()
        .get_mut(transport)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(cargo));
    let land = |sim: &mut Simulation, land: LandType| {
        sim.resolved_terrain_mut_for_test()
            .as_mut()
            .unwrap()
            .cell_mut_for_test(12, 12)
            .unwrap()
            .land_type = land.as_index();
    };
    assert!(!unit_self_deploy_site_refused(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        transport,
        rules,
        None
    ));
    land(&mut sim, LandType::Beach);
    assert!(unit_self_deploy_site_refused(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        transport,
        rules,
        None
    ));
    land(&mut sim, LandType::Water);
    assert!(!unit_self_deploy_site_refused(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        transport,
        rules,
        None
    ));
}

/// A driving MCV's track holds the Cell ahead as well as its own, and the
/// lift clears both (Mark(UP), then Drive's Mark_All_Occupation_Bits(0)). On
/// every frame of a drive the read-only lift answers as the deploy's real
/// lift-and-replace does (`Simulation::deploy_mcv`).
#[test]
fn a_driving_mcv_reads_its_lift_as_the_deploy_performs_it() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let mcv = sim
        .spawn_object("AMCV", "Americans", 12, 12, 0, rules)
        .expect("mcv");
    let yard = rules.object("GACNST").expect("yard");
    assert!(sim.set_unit_destination(
        mcv,
        crate::sim::components::NavTargetRef::cell(18, 12),
        rules,
        true,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    let mut ahead_held = 0;
    for frame in 101..260 {
        sim.session.set_binary_frame_for_test(frame);
        sim.substrate
            .entities
            .get_mut(mcv)
            .unwrap()
            .mission_leaf
            .set_foot_idle_entry_latch(0);
        let grid = sim.map.path_grid.clone();
        sim.process_ground_locomotor_for_test(mcv, Some(rules), grid.as_deref(), None)
            .unwrap();
        let entity = sim.substrate.entities.get(mcv).unwrap();
        let own = (entity.position.rx(), entity.position.ry());
        if let Some(head) = crate::sim::movement::track_head::committed_track_head(entity) {
            let ahead = ((head.x / 256) as u16, (head.y / 256) as u16);
            if ahead != own
                && sim
                    .substrate
                    .raw_cell_occupation
                    .ground_bits(ahead.0, ahead.1)
                    & crate::sim::occupancy::VEHICLE_OCCUPATION_BIT
                    != 0
            {
                ahead_held += 1;
            }
        }
        let origin = crate::sim::world::world_spawn::deploy_origin_from_unit_cell(
            own.0,
            own.1,
            &yard.foundation,
        );
        let read = !unit_self_deploy_site_refused(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            mcv,
            rules,
            None,
        );
        assert!(sim.foot_mark_remove_for_test(mcv, rules, None));
        locomotor_mark_all_occupation_bits(
            &mut sim.substrate,
            &mut sim.lifecycle_test_events,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            mcv,
            false,
            rules.ares_form(),
        );
        let lifted = crate::sim::build_site::can_place_building_at(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
            None,
            yard,
            origin,
            None,
            None,
            None,
        );
        locomotor_mark_all_occupation_bits(
            &mut sim.substrate,
            &mut sim.lifecycle_test_events,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            mcv,
            true,
            rules.ares_form(),
        );
        assert!(foot_mark_put(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            &sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain,
            &mut sim.map.overlay_grid,
            &mut sim.power_states,
            &sim.trigger_runtime,
            mcv,
            rules,
            None
        ));
        assert_eq!(read, lifted, "frame {frame}");
        assert!(lifted, "frame {frame}: the arena admits the yard");
    }
    assert!(ahead_held > 0, "the drive never held a Cell ahead");
}
