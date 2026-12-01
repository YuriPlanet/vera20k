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

    assert_eq!(target.miner(), source.miner());
    assert_eq!(target.capture_manager(), source.capture_manager());
    assert_eq!(target.spawn_manager(), source.spawn_manager());
    assert_eq!(target.slave_manager(), source.slave_manager());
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
        include_bytes!("../../../../tools/save_compatibility/fixtures/sparse-349f00aba.sav");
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
    entity.install_miner(Box::new(Miner::new(
        MinerKind::War,
        &MinerConfig::default(),
        40,
    )));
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
    entity.install_slave_manager(Box::new(SlaveManager::new(
        slave_type,
        [None, None],
        500,
        25,
        7,
    )));
    entity.install_cloak(Some(Box::new(CloakRuntime::new(0))));
    snapshot.sim.substrate.entities.insert(entity);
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
    assert_eq!(restored.substrate.miners.records().get(&id), source.miner());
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
        source.slave_manager()
    );
    assert_eq!(restored.substrate.cloaks.records().get(&id), source.cloak());
    assert_eq!(
        restored.bombs.records().get(&id),
        snapshot.sim.bombs.records().get(&id)
    );
    assert_eq!(target.miner(), source.miner());
    assert_eq!(target.capture_manager(), source.capture_manager());
    assert_eq!(target.spawn_manager(), source.spawn_manager());
    assert_eq!(target.slave_manager(), source.slave_manager());
    assert_eq!(target.cloak(), source.cloak());
}
