//! The six manager tables in the current snapshot layout.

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
    let source = sim.substrate.entities.get(id).unwrap();
    let target = restored.substrate.entities.get(id).unwrap();

    assert_eq!(
        restored.substrate.miners.records().get(&id),
        sim.substrate.miners.records().get(&id)
    );
    assert_eq!(
        restored.substrate.capture_managers.records().get(&id),
        sim.substrate.capture_managers.records().get(&id)
    );
    assert_eq!(
        restored.substrate.spawn_managers.records().get(&id),
        sim.substrate.spawn_managers.records().get(&id)
    );
    assert_eq!(
        restored.substrate.slave_managers.records().get(&id),
        sim.substrate.slave_managers.records().get(&id)
    );
    assert_eq!(
        restored.substrate.cloaks.records().get(&id),
        sim.substrate.cloaks.records().get(&id)
    );
    assert_eq!(
        restored.bombs.records().get(&id),
        sim.bombs.records().get(&id)
    );

    assert_eq!(restored.miner_of(target), sim.miner_of(source));
    assert_eq!(target.capture_manager(), source.capture_manager());
    assert_eq!(target.spawn_manager(), source.spawn_manager());
    assert_eq!(target.cloak(), source.cloak());
}

#[test]
fn a_previous_layout_moves_every_cache_into_the_store_block() {
    use crate::sim::bomb::Bomb;
    use crate::sim::capture_manager::CaptureManagerState;
    use crate::sim::cloak_disguise::CloakRuntime;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::miner::{Miner, MinerConfig, MinerKind};
    use crate::sim::slave_manager::SlaveManager;
    use crate::sim::snapshot::migration::{self, previous_layout};
    use crate::sim::spawn_manager::SpawnManagerState;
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

    let id = snapshot.sim.substrate.allocate_stable_id();
    let house = snapshot.sim.interner.intern("Americans");
    let slave_type = snapshot.sim.interner.intern("SLAV");
    let spawn_type = snapshot.sim.interner.intern("HORNET");
    let mut entity = GameEntity::test_default(id, "SMIN", "Americans", 4, 5);
    let mut miner = Miner::new(MinerKind::War, &MinerConfig::default(), 40);
    miner.set_unload_active_for_test(true);
    entity.seed_legacy_miner_for_test(miner.clone());
    let bomb = Bomb::for_test(Some(id), house, 5, 50);
    entity.seed_legacy_bomb_for_test(bomb.clone());
    snapshot.sim.bombs.insert_for_test(id, bomb);
    entity.install_capture_manager(Box::new(CaptureManagerState::with_victims_for_test(
        3,
        false,
        &[],
    )));
    entity.install_spawn_manager(Box::new(SpawnManagerState::for_test(
        spawn_type,
        Vec::new(),
    )));
    let manager = SlaveManager::new(slave_type, [None, None], 500, 25, 7);
    entity.seed_legacy_slave_for_test(manager.clone());
    entity.install_cloak(Some(Box::new(CloakRuntime::new(0))));
    snapshot.sim.substrate.entities.insert(entity);
    snapshot.sim.substrate.install_miner_record(id, miner);
    snapshot
        .sim
        .substrate
        .install_slave_manager_record(id, manager);
    snapshot.layout = OLD_LAYOUT;

    let mut old = save_codec::serialize_previous(&snapshot, &previous).expect("old layout");
    let mut spans = Vec::new();
    let _: (GameSnapshot, &[u8]) =
        save_codec::deserialize_previous_with_removals(&old, previous, &mut Vec::new(), &mut spans)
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

    let restored = GameSnapshot::load(&old).expect("converted snapshot").sim;
    let source = snapshot.sim.substrate.entities.get(id).unwrap();
    let target = restored.substrate.entities.get(id).unwrap();
    assert_eq!(
        restored.substrate.miners.records().get(&id),
        snapshot.sim.miner_of(source)
    );
    assert_eq!(
        restored.substrate.miners.get(id).unwrap().unload_active(),
        snapshot.sim.substrate.miners.get(id).unwrap().unload_active(),
        "the converted save restores the Miner record"
    );
    assert_eq!(
        restored.substrate.capture_managers.records().get(&id),
        source.capture_manager()
    );
    assert_eq!(
        restored.substrate.spawn_managers.records().get(&id),
        source.spawn_manager()
    );
    assert_eq!(
        restored.substrate.slave_managers.records().get(&id),
        snapshot.sim.substrate.slave_managers.records().get(&id)
    );
    assert_eq!(restored.substrate.cloaks.records().get(&id), source.cloak());
    assert_eq!(
        restored.bombs.records().get(&id),
        snapshot.sim.bombs.records().get(&id)
    );
    assert_eq!(restored.miner_of(target), snapshot.sim.miner_of(source));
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
    let type_ref = sim.interner.intern("SMIN");
    let owner = sim.interner.intern("Americans");
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.set_type_ref_for_test(type_ref);
        entity.set_owner_for_test(owner);
        *entity.spawn_manager_mut_for_test().unwrap() =
            SpawnManagerState::for_test(InternedId::from_index(9_999), Vec::new());
    }
    adopt_manager_caches_for_test(&mut sim);
    sim.session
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
    use crate::sim::bomb::Bomb;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::snapshot::migration::{self, previous_layout};
    use crate::sim::world::Simulation;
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
    let add_entity = |sim: &mut Simulation| -> u64 {
        let owner = sim.intern("Americans");
        let type_ref = sim.intern("SMIN");
        let id = sim.substrate.allocate_stable_id();
        let mut entity = GameEntity::test_default(id, "SMIN", "Americans", 1, 1);
        entity.set_type_ref_for_test(type_ref);
        entity.set_owner_for_test(owner);
        sim.substrate.entities.insert(entity);
        id
    };

    let mut clean = decode();
    let id = add_entity(&mut clean.sim);
    let mut clean_bytes =
        save_codec::serialize_previous(&clean, &previous).expect("clean old save");

    let mut dirty = decode();
    assert_eq!(add_entity(&mut dirty.sim), id);
    let house = dirty.sim.interner.intern("Americans");
    dirty
        .sim
        .substrate
        .entities
        .get(id)
        .expect("the same entity")
        .seed_legacy_bomb_for_test(Bomb::for_test(Some(id), house, 5, 50));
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
        restored.bombs.record(id).is_none(),
        "a bomb from the failed conversion leaked into the next save"
    );
}
