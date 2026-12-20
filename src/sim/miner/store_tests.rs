//! The miner table owns the record; the entity carries no derived cache.

use crate::rules::tiberium_type::TiberiumTypeId;
use crate::sim::game_entity::GameEntity;
use crate::sim::miner::{CargoBale, Miner, MinerConfig, MinerKind, ResourceType};
use crate::sim::world::Simulation;

/// A stored Harvester whose record construction installed.
fn stored_harvester(sim: &mut Simulation, id: u64, miner: Miner) -> u64 {
    let entity = GameEntity::test_default(id, "HARV", "Americans", 4, 5);
    sim.substrate.entities.insert(entity);
    sim.substrate.install_miner_record(id, miner);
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
fn update_miner_writes_the_only_record() {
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
fn removing_the_record_leaves_no_trace() {
    let mut sim = Simulation::new();
    let id = stored_harvester(
        &mut sim,
        11,
        Miner::new(MinerKind::War, &MinerConfig::default(), 40),
    );

    sim.substrate.remove_miner(id);

    assert_eq!(sim.substrate.miner_record_count_for_test(), 0);
    assert!(sim.substrate.miner(id).is_none());
}

#[test]
fn records_stay_in_stable_id_order_across_edits() {
    let mut sim = Simulation::new();
    for id in [9, 2, 7] {
        stored_harvester(
            &mut sim,
            id,
            Miner::new(MinerKind::War, &MinerConfig::default(), 40),
        );
    }
    sim.substrate.remove_miner(7);
    stored_harvester(
        &mut sim,
        4,
        Miner::new(MinerKind::War, &MinerConfig::default(), 40),
    );

    let ids: Vec<u64> = sim
        .substrate
        .miners
        .records()
        .iter()
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(ids, [2, 4, 9]);
    assert!(
        sim.substrate
            .update_miner(4, |miner| miner.set_unload_active_for_test(true))
            .is_some()
    );
    assert_eq!(
        sim.substrate
            .miners
            .records()
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        [2, 4, 9]
    );
}
