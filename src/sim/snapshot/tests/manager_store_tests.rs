//! The six manager tables in the current snapshot layout.
//!
//! Each test restores a whole world, so it runs on the stack the game
//! restores saves with (`on_game_stack`); two restored worlds at once do not
//! fit the smaller stack a test thread starts with.

use super::super::{GameSnapshot, adopt_manager_caches_for_test};
use super::manager_state_fixture;

#[test]
fn a_split_load_keeps_every_bale_through_both_installs_and_resaving() {
    crate::test_fixture::on_game_stack(
        a_split_load_keeps_every_bale_through_both_installs_and_resaving_body,
    );
}

fn a_split_load_keeps_every_bale_through_both_installs_and_resaving_body() {
    use crate::rules::tiberium_type::TiberiumTypeId;
    use crate::sim::miner::{CargoBale, ResourceType};
    use crate::sim::slave_manager::SlaveLink;

    let (mut sim, id) = manager_state_fixture();
    let first = CargoBale {
        tiberium_type: TiberiumTypeId(0),
        resource_type: ResourceType::Ore,
        value: 25,
    };
    let later = CargoBale {
        tiberium_type: TiberiumTypeId(2),
        value: 40,
        ..first
    };
    sim.update_miner_for_test(id, |miner| miner.set_cargo_for_test(vec![first]))
        .unwrap();
    sim.entity_mut_for_test(id)
        .unwrap()
        .set_slave_for_test(SlaveLink::for_test(None, vec![later; 3]));
    let check = |sim: &crate::sim::world::Simulation| {
        let entity = sim.entities().get(id).unwrap();
        assert!(entity.seldom.slave.cargo().is_empty());
        assert_eq!(
            sim.miner_of(entity).unwrap().cargo(),
            [first, later, later, later]
        );
    };
    for _ in 0..2 {
        let bytes = GameSnapshot::save(&sim, 0, 0, "split cargo", 0);
        let decoded = GameSnapshot::load(&bytes).unwrap();
        check(&decoded.sim);
        sim = decoded.restore_references_for_test().unwrap();
        check(&sim);
    }
}

#[test]
fn current_layout_roundtrips_every_manager_store_and_its_entity_cache() {
    crate::test_fixture::on_game_stack(
        current_layout_roundtrips_every_manager_store_and_its_entity_cache_body,
    );
}

fn current_layout_roundtrips_every_manager_store_and_its_entity_cache_body() {
    let (mut sim, id) = manager_state_fixture();
    // The fixture's direct installs and the owner's stores must hold the same
    // records before the save is meaningful.
    adopt_manager_caches_for_test(&mut sim);

    let bytes = GameSnapshot::save(&sim, 0, 0, "manager stores", 0);
    let restored = GameSnapshot::load(&bytes).expect("current snapshot").sim;
    let source = sim.entities().get(id).unwrap();
    let target = restored.entities().get(id).unwrap();
    let source_stores = sim.manager_stores_for_test();
    let restored_stores = restored.manager_stores_for_test();

    assert_eq!(
        restored_stores.miners().get(&id),
        source_stores.miners().get(&id)
    );
    assert_eq!(
        restored_stores.capture_managers().get(&id),
        source_stores.capture_managers().get(&id)
    );
    assert_eq!(
        restored_stores.spawn_managers().get(&id),
        source_stores.spawn_managers().get(&id)
    );
    assert_eq!(
        restored_stores.slave_managers().get(&id),
        source_stores.slave_managers().get(&id)
    );
    assert_eq!(
        restored_stores.cloaks().get(&id),
        source_stores.cloaks().get(&id)
    );
    assert_eq!(
        restored_stores.bombs().get(&id),
        source_stores.bombs().get(&id)
    );

    assert_eq!(restored.miner_of(target), sim.miner_of(source));
    assert_eq!(target.capture_manager(), source.capture_manager());
    assert_eq!(restored.entities().cloak(id), sim.entities().cloak(id));
}

#[test]
fn a_previous_layout_moves_every_cache_into_the_store_block() {
    crate::test_fixture::on_game_stack(
        a_previous_layout_moves_every_cache_into_the_store_block_body,
    );
}

fn a_previous_layout_moves_every_cache_into_the_store_block_body() {
    use crate::sim::snapshot::migration::{self, previous_layout};
    use crate::util::save_codec;

    // A released save carries the scenario resources migration validates.
    const OLD_LAYOUT: u32 = 0xE033_4F41;
    let fixture =
        crate::test_fixture::bytes("tools/save_compatibility/fixtures/sparse-349f00aba.sav");
    let previous = previous_layout(OLD_LAYOUT).expect("the sparse building-facts writer");
    let mut snapshot: GameSnapshot =
        save_codec::deserialize_previous(fixture, previous, &mut Vec::new())
            .expect("release fixture")
            .0;

    let id = crate::sim::snapshot_restore::seed_legacy_manager_entity_for_test(&mut snapshot.sim);
    // The converter keeps the original entity bytes. Adopting this
    // cargo into the outgoing table too would pay it twice on load.
    let split =
        crate::sim::snapshot_restore::seed_legacy_manager_entity_for_test(&mut snapshot.sim);
    let ore = crate::sim::miner::CargoBale {
        tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
        resource_type: crate::sim::miner::ResourceType::Ore,
        value: 25,
    };
    snapshot
        .sim
        .entity_mut_for_test(split)
        .unwrap()
        .set_slave_for_test(crate::sim::slave_manager::SlaveLink::for_test(
            None,
            vec![ore],
        ));
    snapshot.layout = OLD_LAYOUT;

    let mut old = save_codec::serialize_previous(&snapshot, &previous).expect("old layout");
    let mut spans = Vec::new();
    let _: (GameSnapshot, &[u8]) = save_codec::deserialize_previous_with_removals(
        &old,
        previous,
        &mut Vec::new(),
        &mut spans,
        &mut Vec::new(),
    )
    .expect("old manager caches decode");
    assert!(
        spans.len() >= 6,
        "the old layout must carry the six entity caches"
    );
    let header = GameSnapshot::read_metadata(&old).expect("old header");
    assert!(
        migration::supports(&header),
        "old writer header layout {:#010x}",
        header.layout
    );
    migration::migrate(&mut old).expect("convert the manager caches");

    let restored_snapshot = GameSnapshot::load(&old).expect("converted snapshot");
    assert!(restored_snapshot.saved_laser_trails.is_none());
    let restored = restored_snapshot.sim;
    let carried = restored.entities().get(split).unwrap();
    assert!(carried.seldom.slave.cargo().is_empty());
    assert_eq!(restored.miner_of(carried).unwrap().cargo(), [ore]);
    let source = snapshot.sim.entities().get(id).unwrap();
    let target = restored.entities().get(id).unwrap();
    let source_stores = snapshot.sim.manager_stores_for_test();
    let restored_stores = restored.manager_stores_for_test();
    assert_eq!(
        restored_stores.miners().get(&id),
        snapshot.sim.miner_of(source)
    );
    assert_eq!(
        restored_stores.miners().get(&id).unwrap().unload_active(),
        source_stores.miners().get(&id).unwrap().unload_active(),
        "the converted save restores the Miner record"
    );
    assert_eq!(
        restored_stores.capture_managers().get(&id),
        source.capture_manager()
    );
    assert_eq!(
        restored_stores.spawn_managers().get(&id),
        source_stores.spawn_managers().get(&id)
    );
    assert_eq!(
        restored_stores.slave_managers().get(&id),
        source_stores.slave_managers().get(&id)
    );
    assert_eq!(
        restored_stores.cloaks().get(&id),
        snapshot.sim.entities().cloak(id)
    );
    assert_eq!(
        restored_stores.bombs().get(&id),
        source_stores.bombs().get(&id)
    );
    assert_eq!(restored.miner_of(target), snapshot.sim.miner_of(source));
    assert_eq!(target.capture_manager(), source.capture_manager());
    assert_eq!(
        restored.entities().cloak(id),
        snapshot.sim.entities().cloak(id)
    );
}

#[test]
fn a_manager_store_id_past_the_saved_interner_refuses_the_load() {
    crate::test_fixture::on_game_stack(
        a_manager_store_id_past_the_saved_interner_refuses_the_load_body,
    );
}

fn a_manager_store_id_past_the_saved_interner_refuses_the_load_body() {
    use crate::sim::intern::InternedId;
    use crate::sim::snapshot::SnapshotError;
    use crate::sim::snapshot::SnapshotRestoreError;
    use crate::sim::snapshot::saved_ids::SavedIdError;
    use crate::sim::spawn_manager::SpawnManagerState;
    use crate::sim::world::{Simulation, SnapshotProcessState};

    let (mut sim, id) = manager_state_fixture();
    let type_ref = sim.intern("SMIN");
    let owner = sim.intern("Americans");
    {
        let entity = sim.entity_mut_for_test(id).unwrap();
        entity.set_type_ref_for_test(type_ref);
        entity.set_owner_for_test(owner);
    }
    *sim.spawn_manager_mut_for_test(id).unwrap() =
        SpawnManagerState::for_test(InternedId::from_index(9_999), Vec::new());
    adopt_manager_caches_for_test(&mut sim);
    sim.session_mut_for_test()
        .set_map_name_for_test("unknown manager id".to_owned());

    let bytes = GameSnapshot::save(&sim, 0, 0, "unknown manager id", 0);
    let admission_error = GameSnapshot::load_validated(&bytes, 0, 0, "unknown manager id")
        .err()
        .expect("the unknown manager id must be refused before installation");
    assert!(
        matches!(
            admission_error,
            SnapshotError::UnknownSavedId(SavedIdError::Unknown { id: 9_999, .. })
        ),
        "{admission_error:?}"
    );
    let error = GameSnapshot::load(&bytes)
        .unwrap()
        .restore_player_world(
            SnapshotProcessState::Live(&Simulation::new()),
            crate::rules::ruleset::RuleSet::empty_for_test(),
            super::flat_terrain(8, 8),
            Default::default(),
            crate::sim::snapshot::PlayerSaveCells::FixtureBaseline,
        )
        .err()
        .expect("the unknown manager id must be refused");

    assert!(
        matches!(
            error,
            SnapshotRestoreError::UnknownSavedId(SavedIdError::Unknown { id: 9_999, .. })
        ),
        "{error:?}"
    );
}

#[test]
fn a_failed_conversion_does_not_leak_decoded_bombs_into_the_next_one() {
    crate::test_fixture::on_game_stack(
        a_failed_conversion_does_not_leak_decoded_bombs_into_the_next_one_body,
    );
}

fn a_failed_conversion_does_not_leak_decoded_bombs_into_the_next_one_body() {
    use crate::sim::snapshot::migration::{self, previous_layout};
    use crate::util::save_codec;

    const OLD_LAYOUT: u32 = 0xE033_4F41;
    let fixture =
        crate::test_fixture::bytes("tools/save_compatibility/fixtures/sparse-349f00aba.sav");
    let previous = previous_layout(OLD_LAYOUT).expect("the sparse building-facts writer");
    let decode = || -> GameSnapshot {
        save_codec::deserialize_previous(fixture, previous, &mut Vec::new())
            .expect("release fixture")
            .0
    };

    let mut clean = decode();
    let id = crate::sim::snapshot_restore::add_legacy_test_entity_for_test(&mut clean.sim, false);
    let mut clean_bytes =
        save_codec::serialize_previous(&clean, &previous).expect("clean old save");

    let mut dirty = decode();
    assert_eq!(
        crate::sim::snapshot_restore::add_legacy_test_entity_for_test(&mut dirty.sim, true),
        id
    );
    let mut dirty_bytes =
        save_codec::serialize_previous(&dirty, &previous).expect("dirty old save");
    dirty_bytes.push(0);

    assert!(matches!(
        migration::migrate(&mut dirty_bytes),
        Err(migration::MigrationError::TrailingBytes)
    ));
    migration::migrate(&mut clean_bytes).expect("the clean old save converts");

    let restored = GameSnapshot::load(&clean_bytes)
        .expect("converted snapshot")
        .sim;
    assert!(
        restored
            .manager_stores_for_test()
            .bombs()
            .get(&id)
            .is_none(),
        "a bomb from the failed conversion leaked into the next save"
    );
}
