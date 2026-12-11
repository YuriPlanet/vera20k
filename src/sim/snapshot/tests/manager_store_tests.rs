//! The six manager tables in the Milestone 2 snapshot layout.

use super::super::{GameSnapshot, adopt_manager_caches_for_test};
use super::manager_state_fixture;

#[test]
fn current_layout_roundtrips_every_manager_store_and_its_entity_cache() {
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

    assert_eq!(restored_stores.miners().get(&id), source_stores.miners().get(&id));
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
    assert_eq!(restored_stores.cloaks().get(&id), source_stores.cloaks().get(&id));
    assert_eq!(restored_stores.bombs().get(&id), source_stores.bombs().get(&id));

    assert_eq!(restored.miner_of(target), sim.miner_of(source));
    assert_eq!(target.capture_manager(), source.capture_manager());
    assert_eq!(target.spawn_manager(), source.spawn_manager());
    assert_eq!(target.cloak(), source.cloak());
}

#[test]
fn a_manager_store_id_past_the_saved_interner_refuses_the_load() {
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
        *entity.spawn_manager_mut_for_test().unwrap() =
            SpawnManagerState::for_test(InternedId::from_index(9_999), Vec::new());
    }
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
