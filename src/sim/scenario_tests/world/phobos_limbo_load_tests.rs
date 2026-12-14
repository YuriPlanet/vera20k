//! A game without Phobos has no Phobos limbo hooks: the Limbo and Unlimbo
//! hooks count only once Phobos's StartTracking hook (`0x00687B18`) has run,
//! after the scenario is read. Their controls are not saved and decode on, so
//! a load settles them from the saved rules, and so does a new game whose map
//! has no objects (it skips the objects' pass that settles them otherwise).
//! Left on, a game without Phobos counted the limbo of its objects, and a
//! loaded game's house state parted from the game that was not saved.

use super::*;
use crate::map::entities::MapEntity;
use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};

fn rules(phobos: bool) -> RuleSet {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=4\n",
    ))
    .unwrap();
    assert!(!rules.phobos(), "plain rules play no Phobos");
    rules.set_phobos_for_test(phobos);
    rules
}

/// The arena with one human house and a tank the map load placed.
fn map_loaded_game(rules: &RuleSet) -> (Simulation, u64) {
    let mut sim = Simulation::with_seed(0x11B0);
    let parts = sim.test_parts_mut();
    let americans = parts.interner.intern("Americans");
    parts
        .houses
        .register(crate::sim::house_state::HouseState::new(
            americans, 0, None, true, 0, 10,
        ));
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    // A player save needs the map's overlay grid.
    *sim.test_parts_mut().map.overlay_grid =
        Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let tank = MapEntity {
        owner: "Americans".into(),
        type_id: "MTNK".into(),
        health: 256,
        cell_x: 10,
        cell_y: 10,
        facing: 0,
        category: EntityCategory::Unit,
        sub_cell: 0,
        veterancy: None,
        high: false,
        mission: None,
        recruitable_a: true,
        recruitable_b: true,
        group: -1,
        follows: None,
        structure_columns: Default::default(),
        structure_ai_sellable: false,
        structure_ai_repairable: false,
        structure_online: true,
        trigger_tag: None,
    };
    assert_eq!(sim.spawn_from_map(&[tank], Some(rules)), 1);
    let id = sim.entities().keys_sorted()[0];
    (sim, id)
}

fn load(sim: &Simulation, rules: &RuleSet) -> Simulation {
    let terrain = sim
        .test_parts()
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .clone();
    let bytes = GameSnapshot::save(sim, 0, rules.simulation_config_hash(), "limbo", 0);
    GameSnapshot::load(&bytes)
        .unwrap()
        .restore_player_world(
            SnapshotProcessState::Live(sim),
            rules,
            terrain,
            Default::default(),
            PlayerSaveCells::FixtureBaseline,
        )
        .unwrap()
        .0
}

fn houses_hash(sim: &Simulation) -> u64 {
    sim.state_hash_owners()
        .into_iter()
        .find(|(owner, _)| *owner == "houses")
        .unwrap()
        .1
}

/// Saved and loaded, a game sends its tank into limbo as the game that was
/// not saved does: the hooks are off in both without Phobos, on with it.
#[test]
fn a_loaded_game_runs_the_phobos_limbo_hooks_as_the_unsaved_one() {
    for phobos in [false, true] {
        let rules = rules(phobos);
        let (mut live, tank) = map_loaded_game(&rules);
        let mut loaded = load(&live, &rules);
        assert_eq!(live.phobos_limbo_hooks_on_for_test(), phobos);
        assert_eq!(loaded.phobos_limbo_hooks_on_for_test(), phobos);
        // A stock player load resets the Scenario RNG and the AI planning;
        // the houses are what the hooks count into.
        assert_eq!(houses_hash(&loaded), houses_hash(&live), "phobos {phobos}");
        for sim in [&mut live, &mut loaded] {
            sim.techno_limbo_with_rules(tank, &rules);
            assert!(sim.entities().in_limbo(tank));
        }
        assert_eq!(houses_hash(&loaded), houses_hash(&live), "phobos {phobos}");
    }
}

/// A map without objects: the new game runs the hooks only with Phobos.
#[test]
fn a_map_without_objects_runs_the_phobos_limbo_hooks_only_with_phobos() {
    let map = crate::map::map_file::MapFile::from_bytes(
        b"[Map]\nTheater=TEMPERATE\nSize=0,0,40,40\nLocalSize=2,2,36,32\n\
          [IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n",
    )
    .unwrap();
    assert!(map.entities.is_empty());
    for phobos in [false, true] {
        let rules = rules(phobos);
        let mut sim = Simulation::new();
        crate::sim::runtime::populate_staged_fixture(
            &mut sim,
            &map,
            &ResolvedTerrainGrid::from_cells(0, 0, Vec::new()),
            "TEMPERATE",
            &rules,
            None,
            None,
            crate::map::basic::BridgeDestroyabilityMode::CampaignOrEditor,
            &crate::sim::scenario_session::ScenarioDescriptor::default(),
            None,
            |_| {},
        )
        .unwrap();
        assert_eq!(sim.phobos_limbo_hooks_on_for_test(), phobos);
    }
}
