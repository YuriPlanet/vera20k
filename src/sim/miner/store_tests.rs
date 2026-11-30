//! The miner table owns the record; the entity box is its derived cache.

use crate::rules::tiberium_type::TiberiumTypeId;
use crate::sim::game_entity::GameEntity;
use crate::sim::miner::{CargoBale, Miner, MinerConfig, MinerKind, ResourceType};
use crate::sim::world::Simulation;

/// A stored Harvester whose cache was seeded by construction.
fn stored_harvester(sim: &mut Simulation, id: u64, miner: Miner) -> u64 {
    let mut entity = GameEntity::test_default(id, "HARV", "Americans", 4, 5);
    entity.install_miner(Box::new(miner));
    sim.substrate.entities.insert(entity);
    sim.substrate.import_miner_cache(id);
    id
}

fn bale() -> CargoBale {
    CargoBale {
        tiberium_type: TiberiumTypeId(0),
        resource_type: ResourceType::Ore,
        value: 25,
    }
}

#[test]
fn update_miner_writes_the_record_and_leaves_the_entity_cache_in_step() {
    let mut sim = Simulation::new();
    let id = stored_harvester(
        &mut sim,
        7,
        Miner::new(MinerKind::War, &MinerConfig::default(), 40),
    );

    sim.substrate
        .update_miner(id, |miner| miner.set_cargo_for_test(vec![bale()]))
        .expect("the Harvester carries a record");

    assert_eq!(sim.substrate.miner(id).unwrap().cargo(), [bale()]);
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .miner()
            .unwrap()
            .cargo(),
        [bale()],
        "the cache takes the record's hold"
    );
    sim.substrate.assert_miners_consistent_for_test();
}

#[test]
fn the_table_never_invents_a_record_for_a_non_harvester() {
    let mut sim = Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(3, "MTNK", "Americans", 1, 1));

    assert!(
        sim.substrate
            .update_miner(3, |miner| miner.set_unload_active_for_test(true))
            .is_none(),
        "a tank has no Miner to update"
    );
    assert_eq!(sim.substrate.miner_record_count_for_test(), 0);
    assert!(sim.substrate.miner(3).is_none());
}

#[test]
fn a_load_rebuilds_every_record_from_its_entity_cache() {
    let mut sim = Simulation::new();
    let id = stored_harvester(
        &mut sim,
        9,
        Miner::new(MinerKind::Chrono, &MinerConfig::default(), 20),
    );
    sim.substrate
        .update_miner(id, |miner| miner.set_unload_active_for_test(true))
        .unwrap();

    // A load starts from `Default` and adopts the only serialized copy.
    sim.substrate.rebuild_miners();

    assert_eq!(sim.substrate.miner_record_count_for_test(), 1);
    assert!(sim.substrate.miner(id).unwrap().unload_active());
    sim.substrate.assert_miners_consistent_for_test();
}

#[test]
fn removing_the_record_clears_the_entity_cache_with_it() {
    let mut sim = Simulation::new();
    let id = stored_harvester(
        &mut sim,
        11,
        Miner::new(MinerKind::War, &MinerConfig::default(), 40),
    );

    sim.substrate.remove_miner(id);

    assert_eq!(sim.substrate.miner_record_count_for_test(), 0);
    assert!(sim.substrate.miner(id).is_none());
    assert!(
        sim.substrate.entities.get(id).unwrap().miner().is_none(),
        "the cache never outlives its record"
    );
}
