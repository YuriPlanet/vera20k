//! Tests for the entity store: its walks, columns, sleep and pass stamps.

use super::*;
use crate::sim::game_entity::GameEntity;

/// The descending cursor visits what a copy of the ids taken at its
/// start would, in the same order: an entity removed before its turn is
/// passed over, one stored during the walk (a fresh, higher id) is not
/// visited, unkept categories are skipped, and a compaction mid-walk
/// loses nothing.
#[test]
fn the_descending_cursor_walks_as_a_snapshot_would() {
    let mut store = EntityStore::new();
    for id in 1..=100 {
        store.insert(GameEntity::test_default(id, "MTNK", "Americans", 5, 5));
    }
    store.insert(GameEntity::test_default_of_category(
        101,
        "GI",
        "Americans",
        5,
        5,
        EntityCategory::Infantry,
    ));
    let mut visited = Vec::new();
    let mut cursor = EntityStore::descending_ids(|category| category == EntityCategory::Unit);
    while let Some(id) = cursor.next(&store) {
        visited.push(id);
        if id == 90 {
            // Enough removals below the cursor to compact the store.
            for removed in 2..80 {
                store.remove(removed);
            }
            store.insert(GameEntity::test_default(200, "MTNK", "Americans", 5, 5));
        }
    }
    assert!(store.cols.ids.len() < 100, "the walk crossed a compaction");
    let expected: Vec<u64> = (80..=100).rev().chain([1]).collect();
    assert_eq!(visited, expected);
}

/// Populated original412B40 ->4137A0 controls. Buckets hold opaque
/// tokens; the last numeric row deliberately repeats a token in two
/// buckets, which is not a legal EntityStore membership. Its bucket walk
/// is still compared, without fabricating two actors with the same ID.
#[test]
fn shared_air_query_bucket_and_entity_order_match_original() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/distributed_fire.json",
    ))
    .unwrap();
    let rows = corpus["air_query"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    let mut materialized = 0;
    for row in rows {
        let input = &row["input"];
        let point = |name: &str| {
            (
                input[name][0].as_u64().unwrap() as u16,
                input[name][1].as_u64().unwrap() as u16,
            )
        };
        let center = point("center_cell");
        let extent = point("map_extent");
        let radius = input["radius_cells"].as_i64().unwrap() as i32;
        let actual: Vec<_> = crate::sim::occupancy::air_spatial_query_bucket_order(
            center.0, center.1, radius, extent.0, extent.1,
        )
        .collect();
        let expected: Vec<_> = row["copied_bucket_order"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as u16)
            .collect();
        assert_eq!(actual, expected, "{}", row["name"]);
        if row["name"] == "retained_order_duplicate_tokens" {
            continue;
        }
        let mut store = EntityStore::new();
        let mut order = 0;
        for bucket in input["buckets"].as_array().unwrap() {
            for token in bucket["ids"].as_array().unwrap() {
                order += 1;
                let id = token.as_u64().unwrap();
                store.insert(make_entity(id).with_air_spatial_membership_for_test(
                    Some(bucket["bucket"].as_u64().unwrap() as u16),
                    order,
                ));
            }
        }
        let expected: Vec<_> = row["copied_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect();
        let cell = crate::map::resolved_terrain::test_flat_cell(center.0, center.1);
        assert_eq!(
            store
                .airborne_in_query_order(
                    &crate::sim::cell_rect::CellRef::Real(&cell),
                    radius,
                    extent
                )
                .collect::<Vec<_>>(),
            expected,
            "{}",
            row["name"]
        );
        assert_eq!(row["copied_ids"], row["drained_ids"]);
        assert_eq!(row["remaining_count"], 0);
        materialized += 1;
    }
    assert_eq!(materialized, 6);
}

fn make_entity(id: u64) -> GameEntity {
    GameEntity::test_default(id, "HTNK", "Americans", 10, 10)
}

/// The owner walk on the worker pool picks what the owner walk on this
/// thread selects, in the same ascending order: only the owners kept,
/// an owner change seen, removed entities passed over.
#[test]
fn par_filter_map_of_owners_picks_as_values_of_owners() {
    let mut store = EntityStore::new();
    for id in 1..=40 {
        store.insert(make_entity(id));
    }
    let russians = crate::sim::intern::test_intern("Russians");
    for id in (3..=40).step_by(3) {
        store.change_owner(id, russians);
    }
    store.remove(9);
    store.remove(10);
    let here: Vec<u64> = store
        .values_of_owners(|_, owner| owner == russians)
        .map(GameEntity::stable_id)
        .collect();
    let pooled = store.par_filter_map_of_owners(
        |owner| owner == russians,
        |id, entity| {
            assert_eq!(entity.owner(), russians);
            Some(id)
        },
    );
    assert_eq!(pooled, here);
    assert_eq!(pooled, [3, 6, 12, 15, 18, 21, 24, 27, 30, 33, 36, 39]);

    // A store big enough for the worker pool answers the same way.
    let mut big = EntityStore::new();
    let last = OWNER_WALK_POOLED_FROM as u64 + 100;
    for id in 1..=last {
        big.insert(make_entity(id));
        if id % 7 == 0 {
            big.change_owner(id, russians);
        }
    }
    big.remove(14);
    let here: Vec<u64> = big
        .values_of_owners(|_, owner| owner == russians)
        .map(GameEntity::stable_id)
        .collect();
    let pooled = big.par_filter_map_of_owners(|owner| owner == russians, |id, _| Some(id));
    assert_eq!(pooled, here);
    assert_eq!(pooled.len() as u64, last / 7 - 1);
}

/// A save writes the store as the former `BTreeMap` storage did, so the
/// snapshot format is unchanged, and a restore reads it back in order.
#[test]
fn saved_form_is_the_ordered_map_form() {
    let mut store = EntityStore::new();
    for id in [4, 9, 2, 7] {
        store.insert(make_entity(id));
    }
    store.remove(9);
    store.change_owner(7, crate::sim::intern::test_intern("Russians"));
    store.set_air_membership(4, Some(12), 30);
    store.set_air_membership(2, Some(12), 31);
    store.estimated_health_mut(4).unwrap().debit(17);
    store.last_fire_frame_mut(7).unwrap().set_for_test(99);
    let map: BTreeMap<u64, GameEntityWireRef<'_>> = [2, 4, 7]
        .into_iter()
        .map(|id| {
            (
                id,
                GameEntityWireRef::from_parts(
                    store.get(id).unwrap(),
                    store.hot_of(id).unwrap(),
                    0,
                ),
            )
        })
        .collect();
    let saved = crate::util::save_codec::serialize(&store).unwrap();
    assert_eq!(saved, crate::util::save_codec::serialize(&map).unwrap());
    let restored: EntityStore = crate::util::save_codec::deserialize(&saved).unwrap();
    assert_eq!(restored.keys_sorted(), [2, 4, 7]);
    assert_eq!(restored.cols.techno_registry, [2, 4, 7]);
    for id in [2, 4, 7] {
        assert_eq!(restored.owner_of(id), Some(store.get(id).unwrap().owner()));
        assert_eq!(restored.hot_of(id), store.hot_of(id));
    }
    let (americans, russians) = (
        crate::sim::intern::test_intern("Americans"),
        crate::sim::intern::test_intern("Russians"),
    );
    for copy in [&restored, &store.clone()] {
        assert_eq!(copy.owned_ids(americans, EntityCategory::Unit), [2, 4]);
        assert_eq!(copy.owned_ids(russians, EntityCategory::Unit), [7]);
    }
    let airborne: Vec<u64> = restored.airborne().map(GameEntity::stable_id).collect();
    assert_eq!(
        airborne,
        [4, 2],
        "tracked entities come back in enter order"
    );
    assert_eq!(
        crate::util::save_codec::serialize(&restored).unwrap(),
        saved
    );
}

#[test]
fn building_registry_tracks_class_replacement_removal_clone_and_restore() {
    let mut store = EntityStore::new();
    let mut building = make_entity(7);
    building.set_category_for_test(EntityCategory::Structure);
    store.insert(building);
    store.insert(make_entity(2));
    let mut earlier = make_entity(3);
    earlier.set_category_for_test(EntityCategory::Structure);
    store.insert(earlier);
    store
        .get_mut(3)
        .unwrap()
        .lifecycle
        .set_object_alive_for_test(false);
    assert_eq!(
        store.cols.building_registry,
        [3, 7],
        "UnInit does not remove a class row"
    );
    store.insert(make_entity(3));
    assert_eq!(store.cols.building_registry, [7]);
    let mut replacement = make_entity(2);
    replacement.set_category_for_test(EntityCategory::Structure);
    store.insert(replacement);
    assert_eq!(store.building_registry_at(0), Some(2));
    store.remove(2);
    assert_eq!(store.building_registry_at(0), Some(7));
    assert_eq!(store.building_registry_at(1), None);
    let restored: EntityStore = crate::util::save_codec::deserialize(
        &crate::util::save_codec::serialize(&store).unwrap(),
    )
    .unwrap();
    assert_eq!(
        restored.cols.building_registry,
        store.cols.building_registry
    );
    assert_eq!(
        store.clone().cols.building_registry,
        store.cols.building_registry
    );
}

#[test]
fn infantry_registry_retains_uninit_compacts_and_rebuilds_after_restore() {
    use crate::map::entities::EntityCategory;
    let mut store = EntityStore::new();
    for id in [1, 2, 3] {
        let mut e = make_entity(id);
        e.set_category_for_test(EntityCategory::Infantry);
        store.insert(e);
    }
    store
        .get_mut(1)
        .unwrap()
        .lifecycle
        .set_object_alive_for_test(false);
    store
        .get_mut(1)
        .unwrap()
        .lifecycle
        .set_in_limbo_for_test(true);
    assert_eq!(store.infantry_registry_at(0), Some(1));
    store.remove(1);
    // A caller that just visited index0 next reads index1, skipping2.
    assert_eq!(store.infantry_registry_at(1), Some(3));
    let mut appended = make_entity(4);
    appended.set_category_for_test(EntityCategory::Infantry);
    store.insert(appended);
    assert_eq!(store.infantry_registry_at(2), Some(4));
    // Replacement through the store updates category membership too.
    store.insert(make_entity(3));
    assert_eq!(store.cols.infantry_registry, [2, 4]);
    let restored: EntityStore =
        serde_json::from_str(&serde_json::to_string(&store).unwrap()).unwrap();
    assert_eq!(restored.cols.infantry_registry, [2, 4]);
    assert_eq!(restored.infantry_registry_at(2), None);
    assert_eq!(store.cols.foot_registry, [2, 3, 4]);
    assert_eq!(restored.cols.foot_registry, store.cols.foot_registry);
    let mut building = make_entity(3);
    building.set_category_for_test(EntityCategory::Structure);
    store.insert(building);
    assert_eq!(store.cols.foot_registry, [2, 4]);
}

/// The store's saved form.
fn save(store: &EntityStore) -> Vec<u8> {
    crate::util::save_codec::serialize(store).unwrap()
}

/// A store of `ids`, each a tank standing at its own x.
fn store_of(ids: impl IntoIterator<Item = u64>) -> EntityStore {
    let mut store = EntityStore::new();
    for id in ids {
        let mut entity = make_entity(id);
        entity.position.set_rx_for_test(id as u16);
        store.insert(entity);
    }
    store
}

/// What `store` reads by id for each of `ids`: the entity's slot,
/// saved cold record, hot SoA row, and sleep cell's marks.
fn reads(store: &EntityStore, ids: &[u64]) -> Vec<Option<(usize, String, HotRow, [u32; 5])>> {
    ids.iter()
        .map(|&id| {
            let (slot, entity) = store.get_in_slot(id)?;
            assert!(std::ptr::eq(store.get(id)?, entity));
            let hot = store.hot_of(id)?;
            let cell = store.cell(id)?;
            let marks = [
                cell.wake_at,
                cell.owed,
                cell.note.into(),
                cell.fit_until,
                cell.marks.into(),
            ];
            Some((slot, serde_json::to_string(entity).unwrap(), hot, marks))
        })
        .collect()
}

/// What `store`'s walks read: each entity's id, x and AI counter, by
/// every walk, and the sleep cells' tallies.
fn walks(store: &EntityStore) -> Vec<String> {
    let fact = |entity: &GameEntity| {
        format!(
            "{}:{}:{}",
            entity.stable_id(),
            entity.position.rx(),
            entity.mission.ai_counter()
        )
    };
    vec![
        store.values().map(fact).collect::<Vec<_>>().join(" "),
        store
            .iter_sorted()
            .rev()
            .map(|(_, entity)| fact(entity))
            .collect::<Vec<_>>()
            .join(" "),
        store
            .values_of_category(EntityCategory::Unit)
            .map(fact)
            .collect::<Vec<_>>()
            .join(" "),
        store
            .values_of_owners(|_, _| true)
            .map(fact)
            .collect::<Vec<_>>()
            .join(" "),
        store.par_map(|_, entity| fact(entity)).join(" "),
        store
            .par_filter_map(|_, entity| Some(fact(entity)))
            .join(" "),
        store
            .par_filter_map_of_owners(|_| true, |_, entity| Some(fact(entity)))
            .join(" "),
        format!(
            "{:?} {:?} {}",
            store.par_select(|_, entity| entity.position.rx() % 2 == 0),
            store.owed_in_value_order(),
            store.sleeping_count()
        ),
    ]
}

/// A reader's take of each touch log and of the look log, as sets.
fn logged(store: &mut EntityStore) -> [BTreeSet<u64>; 3] {
    let set = |touched| match touched {
        Touched::Ids(ids) => ids.into_iter().collect(),
        Touched::All => panic!("a log of ids"),
    };
    [
        set(store.take_touched(TouchReader::BlockerPlane)),
        set(store.take_touched(TouchReader::ExpiryListeners)),
        set(store.take_looks()),
    ]
}

/// A fork reads as an ordinary copy making the same writes does, through
/// its focused entry and the others alike, while its base and a sibling
/// fork read as before; committed to the unshared base, its writes leave
/// the base as that copy: the same saved form, reads and touch and look
/// logs, a log narrowed to buildings included.
#[test]
#[ignore = "slow; CI runs it"]
fn a_fork_reads_and_commits_as_a_copy_making_its_writes() {
    let ids = [2, 3, 5, 8, 13, 21, 34];
    let mut base = store_of([2, 3, 5, 8, 13, 21]);
    base.insert(GameEntity::test_default_of_category(
        34,
        "GAPOWR",
        "Americans",
        10,
        10,
        EntityCategory::Structure,
    ));
    base.sleep_until(5, 50, 1);
    base.owe_visit(5);
    base.owe_visit(5);
    base.set_quiet(8);
    let mut copy = base.clone();
    // A new store's logs and a clone's report everything: empty them.
    for store in [&mut base, &mut copy] {
        store.take_touched(TouchReader::BlockerPlane);
        store.take_touched(TouchReader::ExpiryListeners);
        store.take_looks();
        store.narrow_touched(TouchReader::BlockerPlane, true);
    }
    let before = (reads(&base, &ids), walks(&base));
    base.share();
    let mut fork = base.fork();
    let sibling = base.fork();
    fn worker_safe<T: Send + Sync>(_: &T) {}
    worker_safe(&fork);
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound as u64) as usize
    };
    for step in 0..400_u32 {
        let id = ids[next(ids.len())];
        let op = next(13);
        let x = step as u16;
        for store in [&mut fork, &mut copy] {
            match op {
                0 => store.focus(id),
                1 => {
                    if let Some(entity) = store.get_mut(id) {
                        entity.position.set_rx_for_test(x);
                    }
                }
                2 => {
                    if let Some(entity) =
                        store.get_mut_if(id, |entity| entity.position.rx() % 2 == 0)
                    {
                        entity.position.set_rx_for_test(x + 1);
                    }
                }
                3 => store.for_each_entry_mut(
                    |_| true,
                    |entry| {
                        if entry.id() == id && entry.get().position.rx() != x {
                            entry.into_mut().position.set_rx_for_test(x);
                        }
                    },
                ),
                4 => store.count_mission_ai_visit(id),
                5 => {
                    if let Some(entity) = store.unlogged_mut(id) {
                        entity.position.set_rx_for_test(x + 2);
                    }
                }
                6 => store.sleep_until(id, 60 + step, 2),
                7 => {
                    store.owe_visit(id);
                    store.fit_to_sleep(id, step % 3);
                }
                8 => store.set_quiet(id),
                9 => store.wake(id),
                10 => {
                    if let Some(counter) = store.body_frame_counter_mut(id) {
                        counter.set_for_test(step);
                    }
                }
                11 => {
                    if let Some((_, scan)) = store.get_mut_with_passive_scan(id) {
                        scan.arm_timer(step, 10);
                    }
                }
                _ => store.note_look(id),
            }
        }
        assert_eq!(reads(&fork, &ids), reads(&copy, &ids), "step {step}");
    }
    assert_eq!(walks(&fork), walks(&copy));
    assert_eq!(
        (reads(&base, &ids), walks(&base)),
        before,
        "the base reads as before"
    );
    assert_eq!(
        (reads(&sibling, &ids), walks(&sibling)),
        before,
        "and so does a sibling fork"
    );
    let writes = fork.take_fork_writes();
    assert!(!writes.structural());
    drop((fork, sibling));
    base.unshare();
    base.commit_writes(writes);
    assert_eq!(save(&base), save(&copy));
    assert_eq!(
        (reads(&base, &ids), walks(&base)),
        (reads(&copy, &ids), walks(&copy))
    );
    let logs = logged(&mut copy);
    assert_eq!(logs[0], BTreeSet::from([34]), "the narrowed log");
    assert!(logs[1].len() > 1 && !logs[2].is_empty());
    assert_eq!(logged(&mut base), logs);
}

/// A structural write gives the fork a store of its own: it reads what it
/// wrote before and after, through every index, and its writes cannot be
/// merged; the base never sees them, and a take returns the fork there.
#[test]
fn a_structural_write_keeps_the_fork_a_store_of_its_own() {
    let mut base = store_of([1, 2, 3]);
    let saved = save(&base);
    let russians = crate::sim::intern::test_intern("Russians");
    base.share();
    let mut fork = base.fork();
    fork.focus(2);
    fork.get_mut(2).unwrap().position.set_rx_for_test(77);
    fork.insert(make_entity(9));
    fork.remove(1);
    fork.change_owner(3, russians);
    fork.get_mut(9).unwrap().position.set_rx_for_test(78);
    assert_eq!(fork.keys_sorted(), [2, 3, 9]);
    assert_eq!(
        [2, 9].map(|id| fork.get(id).unwrap().position.rx()),
        [77, 78]
    );
    assert_eq!(fork.owned_ids(russians, EntityCategory::Unit), [3]);
    assert_eq!(fork.cols.techno_registry, [2, 3, 9]);
    let writes = fork.take_fork_writes();
    assert!(writes.structural() && writes.ids().next().is_none());
    assert_eq!(save(&fork), saved, "a taken fork reads its base");
    drop(fork);
    assert_eq!(save(&base), saved);
    base.unshare();
    assert_eq!(save(&base), saved);
}

/// Only a store no fork reads can own its columns again.
#[test]
#[should_panic(expected = "fork still alive")]
fn unsharing_with_a_live_fork_panics() {
    let mut store = store_of([1]);
    store.share();
    let _fork = store.fork();
    store.unshare();
}

/// `written_this_pass` is false before a pass's first write of an entity
/// and true after a hand-out, a sleep-mark write or a commit of it, until
/// the next pass begins; a clone or a load starts unstamped.
#[test]
fn written_this_pass_follows_hand_outs_and_commits() {
    let mut store = store_of([1, 2, 3]);
    store.get_mut(1);
    store.begin_pass();
    assert!(!store.written_this_pass(1), "written before the pass");
    store.get_mut(1);
    store.set_quiet(3);
    assert_eq!(
        [1, 2, 3].map(|id| store.written_this_pass(id)),
        [true, false, true]
    );
    store.share();
    let [first, second] = [store.fork(), store.fork()].map(|mut fork| {
        fork.get_mut(2);
        fork.take_fork_writes()
    });
    store.unshare();
    assert!(!store.written_this_pass(2));
    store.commit_writes(first);
    assert!(store.written_this_pass(2), "a commit stamps what it writes");
    assert!(
        second.ids().any(|id| store.written_this_pass(id)),
        "so the second turn's write of 2 meets a stamp"
    );
    let loaded: EntityStore = crate::util::save_codec::deserialize(&save(&store)).unwrap();
    for copy in [store.clone(), loaded] {
        assert!(!copy.written_this_pass(1), "a copy starts unstamped");
    }
    store.begin_pass();
    assert_eq!([1, 2, 3].map(|id| store.written_this_pass(id)), [false; 3]);
}

/// A shot's debit of its target's estimated health wakes the target as
/// every write does, but leaves the pass's stamp as it found it.
#[test]
fn an_estimate_debit_wakes_its_object_and_keeps_its_stamp() {
    let mut store = store_of([1, 2]);
    for id in [1, 2] {
        *store.estimated_health_mut(id).unwrap() = EstimatedHealth::from_raw(77);
    }
    store.sleep_until(1, 30, 0);
    store.begin_pass();
    store.get_mut(2);
    assert_eq!(store.sleeping_count(), 1);
    for id in [1, 2] {
        store.debit_estimated_health(id, 7);
    }
    assert_eq!(store.sleeping_count(), 0, "the debit wakes its object");
    assert_eq!(
        [1, 2].map(|id| store.written_this_pass(id)),
        [false, true],
        "and keeps its stamp"
    );
    assert_eq!(
        store.estimated_health(1),
        Some(EstimatedHealth::from_raw(70))
    );
}

/// Sharing moves the columns without changing what the store holds: its
/// saved form, and a fork's, are the ordinary store's before and after.
#[test]
fn a_share_and_unshare_leave_the_saved_form_as_it_was() {
    let mut store = store_of([4, 9, 2]);
    store.sleep_until(9, 30, 0);
    store.owe_visit(9);
    let saved = save(&store);
    store.share();
    assert_eq!(save(&store), saved);
    assert_eq!(save(&store.fork()), saved);
    store.unshare();
    assert_eq!(save(&store), saved);
}

/// Hot SoA component columns stay aligned across insert, mutation, sleep
/// wake, share/fork/commit, remove + compact, and snapshot wire round-trip.
#[test]
fn hot_soa_columns_track_insert_compact_fork_and_wire_roundtrip() {
    let mut store = store_of([1, 2, 3]);
    store.body_frame_counter_mut(1).unwrap().set_for_test(11);
    store.unit_firing_counter_mut(1).unwrap().set_for_test(5);
    store.unit_death_counter_mut(1).unwrap().set_for_test(3);
    *store.estimated_health_mut(1).unwrap() = EstimatedHealth::from_raw(77);
    store
        .turret_rotation_latch_mut(1)
        .unwrap()
        .set_for_test(true);
    store.last_fire_frame_mut(1).unwrap().set_for_test(99);
    store
        .turret_rotate_latch_mut(1)
        .unwrap()
        .set_for_test(false);
    store.airstrike_tint_mut(1).unwrap().start(10, 50);
    store
        .mover_facts_mut(1)
        .unwrap()
        .set_regular_crusher_for_test(true);
    *store.move_sound_mut(1).unwrap() = MoveSoundState::from_raw_for_test(true, 4);
    store.passive_scan_mut(1).unwrap().arm_timer(12, 18);
    store.produce_cash_mut(1).unwrap().arm_for_test(20, 40);
    store.turret_anim_frame_mut(1).unwrap().set_for_test(6);
    store.cached_spatial_threat_mut(1).unwrap().publish(42);

    // Mutating a hot column on a sleeping slot wakes it and stamps the pass.
    store.sleep_until(2, 50, 0);
    store.begin_pass();
    assert!(!store.written_this_pass(2));
    store.body_frame_counter_mut(2).unwrap().set_for_test(22);
    assert!(store.written_this_pass(2));
    assert!(store.sleeps_until(2).is_none());

    // Fork writes isolate hot columns across focus switches, sleeping
    // slots with owed visits, and dual entity+hot mutators until
    // commit_writes merges them back.
    store.sleep_until(3, 80, 1);
    store.owe_visit(3);
    store.owe_visit(3);
    let visits_before = store.get(3).unwrap().mission.ai_counter();
    store.share();
    let mut fork = store.fork();
    fork.focus(3);
    fork.body_frame_counter_mut(3).unwrap().set_for_test(33);
    fork.last_fire_frame_mut(3).unwrap().set_for_test(333);
    fork.suspend_foot_occupation(3);
    fork.lift_by_ion_blast(3, -6);
    fork.flashing_mut(3).unwrap().start(11);
    assert!(fork.sleeps_until(3).is_none());
    assert_eq!(fork.owed_visits(3), 0);
    assert_eq!(fork.get(3).unwrap().mission.ai_counter(), visits_before + 2);
    fork.focus(1);
    assert_eq!(fork.body_frame_counter(3).unwrap().get(), 33);
    assert!(!fork.foot_occupation_enabled(3));
    assert_eq!(fork.ion_blast_lift_pixels(3), -6);
    assert_eq!(fork.flashing(3).unwrap().frames(), 11);
    assert_eq!(store.body_frame_counter(3).unwrap().get(), 0);
    assert!(store.foot_occupation_enabled(3));
    assert_eq!(store.ion_blast_lift_pixels(3), 0);
    assert_eq!(store.flashing(3).unwrap().frames(), 0);
    assert_eq!(store.owed_visits(3), 2);
    {
        let (entity, cash) = fork.get_mut_with_produce_cash(1).unwrap();
        entity.position.set_rx_for_test(19);
        cash.arm_for_test(25, 45);
    }
    {
        let (entity, flashing) = fork.get_mut_with_flashing(1).unwrap();
        entity.set_emp_remaining_for_test(42);
        entity.begin_bomb_fall();
        entity.retain_behind_anim(777);
        flashing.start(5);
    }
    {
        let (_, scan) = fork.get_mut_with_passive_scan(3).unwrap();
        scan.arm_timer(30, 15);
    }
    // A sibling fork that performs a hot write then a structural write
    // (`materialise`) preserves the hot write locally without leaking it.
    let mut structural_fork = store.fork();
    structural_fork
        .body_frame_counter_mut(3)
        .unwrap()
        .set_for_test(77);
    structural_fork.insert(make_entity(99));
    assert_eq!(structural_fork.body_frame_counter(3).unwrap().get(), 77);
    assert_eq!(store.body_frame_counter(3).unwrap().get(), 0);
    drop(structural_fork);

    let writes = fork.take_fork_writes();
    drop(fork);
    store.unshare();
    store.commit_writes(writes);
    assert_eq!(store.body_frame_counter(3).unwrap().get(), 33);
    assert_eq!(store.last_fire_frame(3).unwrap().frame(), 333);
    assert!(!store.foot_occupation_enabled(3));
    assert_eq!(store.ion_blast_lift_pixels(3), -6);
    assert_eq!(store.flashing(3).unwrap().frames(), 11);
    assert_eq!(store.flashing(1).unwrap().frames(), 5);
    assert_eq!(store.get(1).unwrap().emp_remaining(), 42);
    assert!(store.get(1).unwrap().was_dropped_as_bomb());
    assert_eq!(store.get(1).unwrap().behind_anim(), Some(777));
    assert!(store.sleeps_until(3).is_none());
    assert_eq!(store.owed_visits(3), 0);
    assert_eq!(
        store.get(3).unwrap().mission.ai_counter(),
        visits_before + 2
    );
    assert_eq!(store.get(1).unwrap().position.rx(), 19);
    assert_eq!(store.produce_cash(1).unwrap().timer().start_frame(), 25);
    assert_eq!(store.passive_scan(3).unwrap().timer().start_frame(), 30);

    // Removing an entity and compacting preserves surviving hot rows.
    let expected_1 = store.hot_of(1).unwrap();
    let expected_3 = store.hot_of(3).unwrap();
    store.remove(2);
    store.compact();
    assert_eq!(store.hot_of(1), Some(expected_1));
    assert_eq!(store.hot_of(2), None);
    assert_eq!(store.hot_of(3), Some(expected_3));

    // Wire round-trip preserves every extracted hot column and boxed cold field identically.
    let bytes = save(&store);
    let loaded: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(loaded.hot_of(1), Some(expected_1));
    assert_eq!(loaded.hot_of(3), Some(expected_3));
    assert_eq!(loaded.get(1).unwrap().emp_remaining(), 42);
    assert!(loaded.get(1).unwrap().was_dropped_as_bomb());
    assert_eq!(loaded.get(1).unwrap().behind_anim(), Some(777));
    assert_eq!(loaded.get(3).unwrap().emp_remaining(), 0);
    assert_eq!(loaded.get(3).unwrap().air_spatial_enter_order(), 3);
}

#[test]
fn direct_slot_methods_handle_fork_and_stale_compacted_slots() {
    let mut store = EntityStore::new();
    for id in [10u64, 20, 30] {
        store.insert(GameEntity::test_default(id, "MTNK", "Americans", 5, 5));
    }
    let slot30_before = store.get_in_hot_slot(30).expect("slot 30").0;

    // Removing 10 and compacting shifts entity 20 and entity 30 to lower slot indices.
    store.remove(10);
    store.compact();
    let slot20 = store.get_in_hot_slot(20).expect("slot 20 compacted").0;
    let slot30_after = store.get_in_hot_slot(30).expect("slot 30 compacted").0;
    assert_ne!(slot30_before, slot30_after);

    // Stale slot for 30 still resolves safely via get_at_slot fallback, and
    // mutating through the stale slot updates the compacted entity cleanly.
    let (resolved_slot, entity) = store
        .get_at_slot(slot30_before, 30)
        .expect("stale slot resolves");
    assert_eq!(resolved_slot, slot30_after);
    assert_eq!(entity.stable_id(), 30);

    store.count_mission_ai_visit_at_slot(slot30_before, 30);
    assert_eq!(store.get(30).unwrap().mission.ai_counter(), 1);
    store.advance_turret_anim_frame_at_slot(slot30_before, 30);
    assert_eq!(store.turret_anim_frame_at(slot30_after).frame(), 1);
    store.publish_resting_marks_at_slot(slot30_before, 30, Some(true), true);
    assert!(store.is_quiet_at(slot30_after));
    assert!(store.is_steady_at(slot30_after));
    assert!(store.is_locomotor_resting_at(slot30_after));

    // Direct-slot reads and writes on a forked store respect overlays and
    // commit cleanly without mutating the shared base.
    store.share();
    let mut fork = store.fork();
    let fork_slot = fork.get_in_hot_slot(20).expect("fork slot 20").0;
    assert_eq!(fork_slot, slot20);
    fork.count_mission_ai_visit_at_slot(fork_slot, 20);
    fork.advance_turret_anim_frame_at_slot(fork_slot, 20);
    assert_eq!(fork.get(20).unwrap().mission.ai_counter(), 1);
    assert_eq!(fork.turret_anim_frame_at(fork_slot).frame(), 1);
    assert_eq!(store.get(20).unwrap().mission.ai_counter(), 0);
    assert_eq!(store.turret_anim_frame_at(slot20).frame(), 0);

    let writes = fork.take_fork_writes();
    drop(fork);
    store.unshare();
    store.commit_writes(writes);
    assert_eq!(store.get(20).unwrap().mission.ai_counter(), 1);
    assert_eq!(store.turret_anim_frame_at(slot20).frame(), 1);
}

/// A touch log names each handed-out id once until its reader takes it,
/// in the order of first hand-outs, and again after the take. Slots that
/// compaction moves hide no hand-out: over random hand-outs, inserts and
/// removals each take names exactly the ids written since the last.
#[test]
fn touch_logs_name_each_handed_out_id_once_per_take() {
    let mut store = store_of(1..=8);
    store.take_touched(TouchReader::BlockerPlane);
    store.take_touched(TouchReader::ExpiryListeners);
    for id in [3, 5, 3, 3, 8, 5, 3] {
        store.get_mut(id);
    }
    assert_eq!(
        store.take_touched(TouchReader::ExpiryListeners),
        Touched::Ids(vec![3, 5, 8])
    );
    assert_eq!(
        store.take_touched(TouchReader::BlockerPlane),
        Touched::Ids(vec![3, 5, 8])
    );
    for id in [5, 3, 5] {
        store.get_mut(id);
    }
    assert_eq!(
        store.take_touched(TouchReader::ExpiryListeners),
        Touched::Ids(vec![5, 3])
    );

    let mut store = store_of(1..=300);
    store.take_touched(TouchReader::ExpiryListeners);
    let mut written = BTreeSet::new();
    let mut next_id = 301;
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |bound: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % bound
    };
    for step in 0..6000 {
        match next(10) {
            0..=5 => {
                let id = 1 + next(next_id - 1);
                if store.get_mut(id).is_some() {
                    written.insert(id);
                }
            }
            6 | 7 => {
                let id = 1 + next(next_id - 1);
                if store.remove(id).is_some() {
                    written.insert(id);
                }
            }
            8 => {
                store.insert(make_entity(next_id));
                written.insert(next_id);
                next_id += 1;
            }
            _ => {
                let Touched::Ids(ids) = store.take_touched(TouchReader::ExpiryListeners) else {
                    panic!("step {step}: a log of ids");
                };
                let logged: BTreeSet<u64> = ids.iter().copied().collect();
                assert_eq!(logged, written, "step {step}");
                written.clear();
            }
        }
    }
}

/// Warming by slot is a hint (`util::prefetch`): it hands nothing out, wakes
/// nothing, looks nothing up and notes nothing in the logs, so the store reads
/// and saves as before, its sleeper, owed visits and marks included. A slot
/// whose object is gone, or one past the end, warms nothing.
#[test]
fn warming_by_slot_reads_and_wakes_nothing() {
    let ids = [2, 3, 5, 8];
    let mut store = store_of(ids);
    store.sleep_until(5, 50, 1);
    store.owe_visit(5);
    store.set_quiet(8);
    store.take_touched(TouchReader::BlockerPlane);
    store.take_touched(TouchReader::ExpiryListeners);
    store.take_looks();
    let slots: Vec<_> = ids
        .iter()
        .map(|&id| store.get_in_hot_slot(id).unwrap().0)
        .collect();
    let before = (reads(&store, &ids), save(&store));
    let counts = (store.hand_outs(), store.lookups());
    fn warm_all(store: &EntityStore, slots: &[EntitySlot]) {
        for &slot in slots {
            store.warm_at_slot(slot);
            store.warm_movement_at(slot);
            store.warm_steady_count_at(slot, false);
            store.warm_steady_count_at(slot, true);
        }
    }
    warm_all(&store, &slots);
    assert_eq!((store.hand_outs(), store.lookups()), counts);
    assert_eq!((reads(&store, &ids), save(&store)), before);
    assert_eq!(logged(&mut store), <[BTreeSet<u64>; 3]>::default());

    assert!(store.remove(3).is_some());
    logged(&mut store);
    let left = [2, 5, 8];
    let before = (reads(&store, &left), save(&store));
    let counts = (store.hand_outs(), store.lookups());
    warm_all(&store, &[slots[1], EntitySlot::from_raw(u32::MAX)]);
    assert_eq!((store.hand_outs(), store.lookups()), counts);
    assert_eq!((reads(&store, &left), save(&store)), before);
    assert_eq!(logged(&mut store), <[BTreeSet<u64>; 3]>::default());
}

/// One hand-out for a visit's counter step and stage tick leaves the
/// store as the two calls did: the entities, owed visits settled, sleep
/// cells and their stamps, and the touch logs.
#[test]
fn counting_a_visit_and_ticking_its_stage_at_once_matches_the_two_calls() {
    let ids = [2, 3, 5, 8, 34];
    for stage in [None, Some(7)] {
        let mut apart = store_of(ids);
        apart.sleep_until(5, 50, 1);
        apart.owe_visit(5);
        apart.owe_visit(5);
        apart.set_quiet(8);
        let mut once = apart.clone();
        for store in [&mut apart, &mut once] {
            store.take_touched(TouchReader::BlockerPlane);
            store.take_touched(TouchReader::ExpiryListeners);
            store.take_looks();
            store.begin_pass();
        }
        let hand_outs = (apart.hand_outs(), once.hand_outs());
        for id in ids {
            let slot = apart.get_in_hot_slot(id).unwrap().0;
            apart.count_mission_ai_visit_at_slot(slot, id);
            if let Some(now) = stage {
                apart.tick_native_stage_at_slot(slot, id, now);
            }
            once.count_visit_and_tick_stage_at_slot(slot, id, stage);
        }
        assert_eq!(reads(&once, &ids), reads(&apart, &ids), "stage {stage:?}");
        assert_eq!(save(&once), save(&apart), "stage {stage:?}");
        for id in ids {
            assert_eq!(once.written_this_pass(id), apart.written_this_pass(id));
        }
        assert_eq!(
            once.hand_outs() - hand_outs.1,
            apart.hand_outs() - hand_outs.0,
            "stage {stage:?}"
        );
        assert_eq!(logged(&mut once), logged(&mut apart), "stage {stage:?}");
    }
}
