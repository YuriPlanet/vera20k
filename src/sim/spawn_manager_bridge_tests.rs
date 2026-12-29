//! A carrier standing on a high bridge.

use super::SpawnSlotState;
use super::tests::spawner_rules_text;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::world::Simulation;

/// A Carrier standing on a bridge takes its aircraft back with Phobos on
/// (`0x4CF3F9`). Without it they hover one bridge height over the deck.
#[test]
fn a_carrier_on_a_bridge_takes_its_aircraft_back_with_phobos() {
    for phobos in [false, true] {
        let text = spawner_rules_text()
            .replace("[General]\n", &format!("[General]\nPhobos={phobos}\n"))
            .replace("Name=Hornet\n", "Name=Hornet\nLandable=yes\nROT=3\n");
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text)).unwrap();
        assert_eq!(rules.phobos(), phobos);
        let mut sim = Simulation::new();
        // The Hornets fly only on a map with a Size and a playfield.
        sim.session.set_map_width_for_test(65);
        sim.session.set_map_height_for_test(65);
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::test_flat_ground_grid(65),
        );
        sim.install_playfield_from_map_header(&crate::map::map_file::MapHeader {
            theater: "TEMPERATE".into(),
            fill: "Clear".into(),
            level: 0,
            width: 32,
            height: 32,
            local_left: 2,
            local_top: 2,
            local_width: 28,
            local_height: 24,
        });
        assert!(sim.rebuild_dynamic_navigation(&rules));
        let carrier = sim
            .spawn_object("CARRIER", "Americans", 20, 20, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("TARGET", "Yuri", 34, 20, 0, &rules)
            .unwrap();
        let cell = sim.map.resolved_terrain.as_mut().unwrap();
        *cell.cell_mut_for_test(20, 20).unwrap() =
            crate::sim::world::lifecycle_tests::common_raw_terrain_cell(20, 20, 0, true);
        let deck = crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
        let entities = &mut sim.substrate.entities;
        entities
            .get_mut(carrier)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(deck));
        entities
            .status_mut_for_test(carrier)
            .unwrap()
            .on_bridge_mut()
            .store(true);
        sim.substrate.update_spawn_manager(carrier, |manager| {
            manager.set_target(Some(TargetKind::Entity(target)));
        });
        let mut came_home = false;
        let landed = (0..1500).any(|_| {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
            let slot = sim.substrate.spawn_manager(carrier).unwrap().slots()[0];
            came_home |= slot.state() == SpawnSlotState::ComingHome;
            slot.state() == SpawnSlotState::Reloading
        });
        assert!(came_home, "Phobos={phobos}: the Hornet is recalled");
        assert_eq!(landed, phobos, "Phobos={phobos}");
    }
}
