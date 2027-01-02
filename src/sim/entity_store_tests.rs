//! Tests for the entity store: its walks, columns, sleep and pass stamps.

use super::{EntitySlot, EntityStore, HotRow, RestDecision, RestState};
use crate::map::entities::EntityCategory;
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::game_entity_state::GameEntity;
use crate::sim::game_entity_state::GameEntityWireRef;
use crate::sim::touch_log::Touched;
use crate::sim::world::move_sound_state::MoveSoundState;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn selection_membership_follows_live_slots_and_never_wakes_an_actor() {
    let mut store = store_of([8, 2, 5, 11]);
    assert_eq!(store.first_selected_id(), None);
    store.take_looks();
    store.take_expiry_touches_for_test();
    let marks = store.sleep_marks_for_test(8);
    assert_eq!(store.set_selected_without_waking(42, true), None);
    assert_eq!(store.set_selected_without_waking(8, true), Some(true));
    assert_eq!(store.set_selected_without_waking(8, true), Some(false));
    assert_eq!(store.first_selected_id(), Some(8));
    store.set_selected_for_test(2, true);
    store.set_selected_for_test(5, true);
    assert_eq!(store.first_selected_id(), Some(2));
    let mut removed = Vec::new();
    store.deselect_where_without_waking(|id| id == 5, |id| removed.push(id));
    assert_eq!(removed, [2, 8]);
    assert_eq!(store.first_selected_id(), Some(5));
    store.clear_selection_without_waking();
    store.clear_selection_without_waking();
    assert!(store.selected_ids().next().is_none());
    assert_eq!(store.first_selected_id(), None);
    store.set_selected_for_test(5, true);
    assert_eq!(store.first_selected_id(), Some(5));
    assert_eq!(store.sleep_marks_for_test(8), marks);
    assert_eq!(store.take_looks(), Touched::Ids(Vec::new()));
    assert_eq!(
        store.take_expiry_touches_for_test(),
        Touched::Ids(Vec::new())
    );

    store.set_selected_for_test(11, true);
    store.remove(5);
    assert!(!store.is_selected(5));
    assert!(store.selected_ids().eq([11]));
    assert_eq!(store.first_selected_id(), Some(11));
    store.insert(make_entity(5));
    assert!(!store.is_selected(5));
    store.insert(make_entity(3));
    store.set_selected_for_test(3, true);
    store.remove(2);
    store.compact();
    assert!(store.selected_ids().eq([3, 11]));
    assert_eq!(store.first_selected_id(), Some(3));
    assert!(store.hot_of(3).unwrap().is_selected());
    assert!(store.hot_of(11).unwrap().is_selected());
    store.insert(make_entity(11));
    assert!(store.selected_ids().eq([3]));
    let mut restored: EntityStore = crate::util::save_codec::deserialize(&save(&store)).unwrap();
    assert!(restored.selected_ids().eq([3]));
    assert_eq!(restored.first_selected_id(), Some(3));
    restored.insert(make_entity(3));
    assert_eq!(restored.first_selected_id(), None);
    let mut hot = HotRow::constructed(0, 100);
    hot.set_selected_for_test(true);
    restored.insert_pair((make_entity(1), hot));
    assert_eq!(restored.first_selected_id(), Some(1));
}

#[test]
fn picture_records_and_their_index_share_live_slots_across_holes() {
    let mut store = EntityStore::new();
    for id in (1..=12).rev() {
        let entity = GameEntity::test_default(id, "MTNK", "Americans", 5, 5);
        store.insert_pair((entity, HotRow::constructed(id as u32, 100 + id as i32)));
    }
    let mut picture = (Vec::new(), Vec::new());
    for removed in [None, Some(4), Some(9)] {
        if let Some(id) = removed {
            store.remove(id);
        }
        picture = store.par_map(picture, |id, entity, hot| ((entity.stable_id(), *hot), id));
        let (records, index) = &picture;
        let expected = store
            .iter_with_hot()
            .map(|(id, _, row)| (id, row))
            .collect::<Vec<_>>();
        assert_eq!(records, &expected);
        assert!(index.iter().copied().eq(records.iter().map(|&(id, _)| id)));
    }
}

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
    let mut cursor = EntityStore::descending_ids(|category| category.is_unit());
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
    assert!(
        store.slot_ids().len() < 100,
        "the walk crossed a compaction"
    );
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
        // The control gives the tracking span. The live grid also holds index zero.
        let (width, height) = point("map_extent");
        let extent = (width + 1, height + 1);
        let radius = input["radius_cells"].as_i64().unwrap() as i32;
        let actual: Vec<_> = crate::sim::occupancy_buckets::air_spatial_query_bucket_order(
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
                store.insert(make_entity(id));
                store.with_air_spatial_membership_for_test(
                    id,
                    Some(bucket["bucket"].as_u64().unwrap() as u16),
                    order,
                );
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
                    &crate::sim::sim_geo::CellRef::Real(&cell),
                    radius,
                    extent,
                    false,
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

#[test]
fn resting_decisions_follow_live_rows_and_recheck_only_pending_or_woken_work() {
    let mut store = store_of([1, 2, 3]);
    store.insert(GameEntity::test_default_of_category(
        4,
        "GI",
        "Americans",
        5,
        6,
        EntityCategory::Infantry,
    ));
    store.insert(GameEntity::test_default_of_category(
        5,
        "TOWER",
        "Americans",
        6,
        6,
        EntityCategory::Structure,
    ));
    store.remove(2);
    store.refresh_resting_marks(false, |rows, slot, quiet, steady| {
        assert!(quiet && !steady);
        let quiet = match rows.id_at_slot(slot).unwrap() {
            1 => RestState::Ready(true),
            3 => RestState::Blocked,
            other => panic!("unexpected quiet check for {other}"),
        };
        Some(RestDecision {
            quiet,
            ..Default::default()
        })
    });
    assert!(store.is_locomotor_resting(1));
    assert!(!store.is_quiet(3));

    store.compact();
    store.refresh_resting_marks(true, |rows, slot, quiet, steady| {
        assert!(steady && !quiet);
        match rows.id_at_slot(slot).unwrap() {
            1 | 4 => Some(RestDecision::STEADY),
            3 => None,
            other => panic!("unexpected steady check for {other}"),
        }
    });
    assert!(store.is_quiet(1) && store.is_steady(1));
    assert!(store.is_steady(4) && !store.is_quiet(4));
    assert!(!store.is_steady(3));
    store.refresh_resting_marks(true, |rows, slot, quiet, steady| {
        assert_eq!(
            (rows.id_at_slot(slot), quiet, steady),
            (Some(3), false, true)
        );
        Some(RestDecision {
            steady: RestState::Blocked,
            ..Default::default()
        })
    });
    store.refresh_resting_marks(true, |_, _, _, _| panic!("every decision is cached"));
    store.wake(3);
    store.refresh_resting_marks(true, |rows, slot, quiet, steady| {
        assert_eq!(
            (rows.id_at_slot(slot), quiet, steady),
            (Some(3), true, true)
        );
        Some(RestDecision {
            quiet: RestState::Ready(false),
            ..RestDecision::STEADY
        })
    });
    assert!(store.is_quiet(3) && store.is_steady(3) && !store.is_locomotor_resting(3));
}

#[test]
fn sparse_and_paged_ids_survive_slot_moves_and_removal() {
    let mut store = EntityStore::new();
    let ids = [1, 63, 64, 65, 128, 1 << 24, (1 << 32) + 1, u64::MAX];
    for id in ids.into_iter().rev() {
        store.insert(make_entity(id));
    }
    let old = store.slot_of(65).unwrap();
    for id in ids {
        store.insert(make_entity(id));
    }
    assert_eq!(store.len(), ids.len());
    assert_ne!(store.slot_of(65), Some(old));
    let mut twin = store.clone();
    for id in [63, 64, 65, 1 << 24, u64::MAX] {
        assert!(store.remove(id).is_some());
        assert!(!store.contains(id));
        assert!(twin.contains(id));
    }
    store.compact();
    store.insert(make_entity(64));
    for id in [1, 64, 128, (1 << 32) + 1] {
        assert_eq!(store.get(id).unwrap().stable_id(), id);
    }
    for id in ids {
        twin.remove(id);
    }
    assert!(twin.is_empty());
    assert_eq!(store.len(), 4);
}

/// The owner column used by the commander's sight check sees ownership
/// changes and skips removed entities.
#[test]
fn live_slots_track_owner_changes_and_removals() {
    let mut store = EntityStore::new();
    let russians = crate::sim::intern::test_intern("Russians");
    for id in 1..=4_200 {
        store.insert(make_entity(id));
        if id % 7 == 0 {
            store.change_owner(id, russians);
        }
    }
    store.remove(14);
    let ids = store
        .live_slots()
        .filter(|row| row.owner() == russians)
        .map(|row| row.id());
    assert!(ids.eq((7..=4_200).step_by(7).filter(|&id| id != 14)));
}

#[test]
fn owned_building_ids_follow_capture_replacement_and_restore() {
    use crate::sim::intern::test_intern;

    let (us, ru, hq) = (
        test_intern("Americans"),
        test_intern("Russians"),
        test_intern("AMRADR"),
    );
    let building = |id, kind| {
        GameEntity::test_default_of_category(id, kind, "Americans", 5, 5, EntityCategory::Structure)
    };
    let mut store = EntityStore::new();
    for id in [8, 2, 6, 4] {
        store.insert(building(id, "AMRADR"));
    }
    store.insert(GameEntity::test_default(3, "AMRADR", "Americans", 5, 5));
    assert_eq!(store.owned_building_ids(us, hq), [2, 4, 6, 8]);
    store.change_owner(4, ru);
    store.insert(building(2, "GAPOWR"));
    store.remove(6);
    store.compact();
    let restored: EntityStore = crate::util::save_codec::deserialize(&save(&store)).unwrap();
    for copy in [&store, &restored] {
        assert_eq!(copy.owned_building_ids(us, hq), [8]);
        assert_eq!(copy.owned_building_ids(ru, hq), [4]);
        assert_eq!(copy.owned_building_ids(us, test_intern("GAPOWR")), [2]);
        assert_eq!(copy.owned_ids(us, EntityCategory::Structure), [2, 8]);
    }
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
    store.set_selected_for_test(4, true);
    let map: BTreeMap<u64, GameEntityWireRef<'_>> = [2, 4, 7]
        .into_iter()
        .map(|id| {
            (
                id,
                GameEntityWireRef::from_parts(
                    store.get(id).unwrap(),
                    store.hot_of(id).unwrap(),
                    store.cloak(id),
                    // This store never lit a damage fire.
                    &crate::util::sparse::Sparse::EMPTY,
                    // This store never installed voxel recoil.
                    None,
                    // This store never installed rocking.
                    None,
                    // This store never installed berserk.
                    crate::sim::combat::BerserkState::CALM,
                    // This store never installed low-bridge tube state.
                    None,
                    // This store never installed gattling.
                    &crate::util::sparse::Sparse::EMPTY,
                    // This store never pitched an actor.
                    crate::sim::movement::fly_height::FlightAttitude::LEVEL,
                    // This store never installed kratos aircraft attitude.
                    None,
                    // This store never installed rare links.
                    &crate::util::sparse::Sparse::EMPTY,
                    // This store never installed invulnerability.
                    None,
                    // Foot air, as stored.
                    store.foot_air(id),
                    // This store never installed parasite state.
                    store.parasite(id),
                    // This store never installed a production start price.
                    store.production_start_price(id),
                    // This store never marked a nominal survivor.
                    store.nominal_survivor(id),
                ),
            )
        })
        .collect();
    let saved = crate::util::save_codec::serialize(&store).unwrap();
    assert_eq!(saved, crate::util::save_codec::serialize(&map).unwrap());
    let restored: EntityStore = crate::util::save_codec::deserialize(&saved).unwrap();
    assert_eq!(restored.keys_sorted(), [2, 4, 7]);
    assert!(restored.selected_ids().eq([4]));
    assert_eq!(
        registry_ids(&restored, EntityStore::techno_registry_at),
        [2, 4, 7]
    );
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
fn cloak_column_follows_rows_across_removal_compaction_and_replacement() {
    use crate::sim::cloak_disguise_state::CloakRuntime;

    let mut store = EntityStore::new();
    for id in [4, 9, 2, 7] {
        store.insert(make_entity(id));
    }
    for (id, depth) in [(4, 40), (2, 20), (7, 70)] {
        let mut cloak = CloakRuntime::new(id as i32);
        cloak.set_state_for_test(2);
        cloak.set_depth_for_test(depth);
        store.install_cloak_record(id, cloak);
    }
    store.remove(9);
    store.remove(4);
    store.compact();

    assert!(store.cloak(4).is_none());
    assert!(store.cloak(9).is_none());
    assert_eq!(store.cloak(2).unwrap().depth(), 20);
    assert_eq!(store.cloak(7).unwrap().depth(), 70);
    let copy = store.clone();
    assert_eq!(copy.cloak(2).unwrap().depth(), 20);
    assert_eq!(copy.cloak(7).unwrap().depth(), 70);

    store.insert(make_entity(2));
    assert!(store.cloak(2).is_none());
}

fn registry_ids(store: &EntityStore, at: fn(&EntityStore, usize) -> Option<u64>) -> Vec<u64> {
    (0..=store.len()).map_while(|i| at(store, i)).collect()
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
        .status_mut_for_test(3)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(false);
    assert_eq!(
        registry_ids(&store, EntityStore::building_registry_at),
        [3, 7],
        "UnInit does not remove a class row"
    );
    store.insert(make_entity(3));
    assert_eq!(registry_ids(&store, EntityStore::building_registry_at), [7]);
    let mut replacement = make_entity(2);
    replacement.set_category_for_test(EntityCategory::Structure);
    store.insert(replacement);
    assert_eq!(store.building_registry_at(0), Some(2));
    store.remove(2);
    assert_eq!(store.building_registry_at(0), Some(7));
    assert_eq!(store.building_registry_at(1), None);
    let restored: EntityStore =
        crate::util::save_codec::deserialize(&crate::util::save_codec::serialize(&store).unwrap())
            .unwrap();
    assert_eq!(
        registry_ids(&restored, EntityStore::building_registry_at),
        registry_ids(&store, EntityStore::building_registry_at)
    );
    assert_eq!(
        registry_ids(&store.clone(), EntityStore::building_registry_at),
        registry_ids(&store, EntityStore::building_registry_at)
    );
}

#[test]
fn infantry_registry_retains_uninit_compacts_and_rebuilds_after_restore() {
    let mut store = EntityStore::new();
    for id in [1, 2, 3] {
        let mut e = make_entity(id);
        e.set_category_for_test(EntityCategory::Infantry);
        store.insert(e);
    }
    store
        .status_mut_for_test(1)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(false);
    store
        .status_mut_for_test(1)
        .unwrap()
        .lifecycle_mut_for_test()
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
    assert_eq!(
        registry_ids(&store, EntityStore::infantry_registry_at),
        [2, 4]
    );
    let restored: EntityStore =
        serde_json::from_str(&serde_json::to_string(&store).unwrap()).unwrap();
    assert_eq!(
        registry_ids(&restored, EntityStore::infantry_registry_at),
        [2, 4]
    );
    assert_eq!(restored.infantry_registry_at(2), None);
    assert_eq!(
        registry_ids(&store, EntityStore::foot_registry_at),
        [2, 3, 4]
    );
    assert_eq!(
        registry_ids(&restored, EntityStore::foot_registry_at),
        registry_ids(&store, EntityStore::foot_registry_at)
    );
    let mut building = make_entity(3);
    building.set_category_for_test(EntityCategory::Structure);
    store.insert(building);
    assert_eq!(registry_ids(&store, EntityStore::foot_registry_at), [2, 4]);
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
fn reads(store: &EntityStore, ids: &[u64]) -> Vec<Option<(usize, String, HotRow, [u32; 4])>> {
    ids.iter()
        .map(|&id| {
            let (slot, entity) = store.get_in_slot(id)?;
            assert!(std::ptr::eq(store.get(id)?, entity));
            let hot = store.hot_of(id)?;
            let marks = store.sleep_marks_for_test(id)?;
            Some((slot, serde_json::to_string(entity).unwrap(), hot, marks))
        })
        .collect()
}

/// A reader's take of each touch log and of the look log, as sets.
fn logged(store: &mut EntityStore) -> [BTreeSet<u64>; 3] {
    let set = |touched| match touched {
        Touched::Ids(ids) => ids.into_iter().collect(),
        Touched::All => panic!("a log of ids"),
    };
    [
        set(store.take_blocker_sources(false)),
        set(store.take_expiry_touches_for_test()),
        set(store.take_looks()),
    ]
}

/// `written_this_pass` is false before a pass's first write of an entity
/// and true after a hand-out or a sleep-mark write of it, until the next
/// pass begins; a clone or a load starts unstamped.
#[test]
fn written_this_pass_follows_hand_outs_and_marks() {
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

/// Hot SoA component columns stay aligned across insert, mutation, sleep
/// wake, remove + compact, and snapshot wire round-trip.
#[test]
fn hot_soa_columns_track_insert_compact_and_wire_roundtrip() {
    let mut store = store_of([1, 2, 3]);
    store.body_frame_counter_mut(1).unwrap().set_for_test(11);
    store.unit_firing_counter_mut(1).unwrap().set_for_test(5);
    store.unit_death_counter_mut(1).unwrap().set_for_test(3);
    *store.estimated_health_mut(1).unwrap() = EstimatedHealth::from_raw(77);
    store
        .turret_rotation_latch_mut_for_test(1)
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

    // A counter started during sleep remains visible across unrelated writes.
    store.sleep_until(3, 80, 1);
    let visits_before = store.mission(3).unwrap().ai_counter();
    store.count_mission_ai_visit(3);
    store.count_mission_ai_visit(3);
    assert_eq!(store.mission(3).unwrap().ai_counter(), visits_before + 2);
    store.focus(3);
    store.body_frame_counter_mut(3).unwrap().set_for_test(33);
    store.last_fire_frame_mut(3).unwrap().set_for_test(333);
    store.suspend_foot_occupation(3);
    store.lift_by_ion_blast(3, -6);
    store.flashing_mut(3).unwrap().start(11);
    assert!(store.sleeps_until(3).is_none());
    assert_eq!(store.mission(3).unwrap().ai_counter(), visits_before + 2);
    store.focus(1);
    {
        let (entity, cash) = store.get_mut_with_produce_cash(1).unwrap();
        entity.position.set_rx_for_test(19);
        cash.arm_for_test(25, 45);
    }
    {
        let (entity, flashing) = store.get_mut_with_flashing(1).unwrap();
        entity.set_emp_remaining_for_test(42);
        entity.begin_bomb_fall();
        flashing.start(5);
    }
    store.retain_behind_anim(1, 777);
    {
        let (_, scan) = store.get_mut_with_passive_scan(3).unwrap();
        scan.arm_timer(30, 15);
    }

    assert_eq!(store.body_frame_counter(3).unwrap().get(), 33);
    assert_eq!(store.last_fire_frame(3).unwrap().frame(), 333);
    assert!(!store.foot_occupation_enabled(3));
    assert_eq!(store.ion_blast_lift_pixels(3), -6);
    assert_eq!(store.flashing(3).unwrap().frames(), 11);
    assert_eq!(store.flashing(1).unwrap().frames(), 5);
    assert_eq!(store.get(1).unwrap().emp_remaining(), 42);
    assert!(store.get(1).unwrap().was_dropped_as_bomb());
    assert_eq!(store.rare_links(1).behind_anim, Some(777));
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
    assert_eq!(loaded.rare_links(1).behind_anim, Some(777));
    assert_eq!(loaded.get(3).unwrap().emp_remaining(), 0);
    assert_eq!(loaded.air_spatial_enter_order(3), 3);
}

#[test]
fn generational_slots_reject_removal_replacement_compaction_and_reuse() {
    let mut store = EntityStore::new();
    for id in [10u64, 20, 30] {
        store.insert(GameEntity::test_default(id, "MTNK", "Americans", 5, 5));
    }
    let slot10 = store.slot_of(10).expect("slot 10");
    let slot20_before = store.slot_of(20).expect("slot 20");
    let slot30_before = store.slot_of(30).expect("slot 30");
    assert!(store.is_live_slot(slot10));
    assert_eq!(store.id_at_slot(slot30_before), Some(30));
    assert_eq!(store.get_slot(slot30_before).unwrap().stable_id(), 30);

    // Removing 10 immediately invalidates slot10 without touching slot30.
    store.remove(10);
    assert!(!store.is_live_slot(slot10));
    assert_eq!(store.id_at_slot(slot10), None);
    assert!(store.get_slot(slot10).is_none());
    assert!(store.get_slot_mut(slot10).is_none());
    assert!(store.is_live_slot(slot30_before));

    // Compacting shifts 20 -> index 0 and 30 -> index 1. All stale slots are
    // rejected, including slot10 whose index (0) now holds entity 20!
    store.compact();
    let slot20_after = store.slot_of(20).expect("slot 20 compacted");
    let slot30_after = store.slot_of(30).expect("slot 30 compacted");
    assert_eq!(slot20_after.index(), 0);
    assert_eq!(slot30_after.index(), 1);
    assert_ne!(slot30_before, slot30_after);
    assert!(
        !store.is_live_slot(slot10),
        "reused index 0 must not match removed 10"
    );
    assert!(
        !store.is_live_slot(slot20_before),
        "shifted index 1 now holds 30, not 20"
    );
    assert!(
        !store.is_live_slot(slot30_before),
        "compacted index 2 is out of bounds"
    );

    // Inserting 40 reuses index 2 (formerly 30's index): slot30_before must still
    // be rejected by pure slot lookups, never aliasing entity 40.
    store.insert(GameEntity::test_default(40, "MTNK", "Americans", 5, 5));
    let slot40 = store.slot_of(40).expect("slot 40");
    assert_eq!(slot40.index(), slot30_before.index());
    assert_ne!(slot40.generation(), slot30_before.generation());
    assert!(!store.is_live_slot(slot30_before));
    assert!(store.get_slot(slot30_before).is_none());
    assert!(store.get_slot_mut(slot30_before).is_none());
    assert_eq!(store.get_slot(slot40).unwrap().stable_id(), 40);

    // In-place replacement of the same stable_id at the same index allocates a
    // fresh generation and invalidates the old handle.
    let mut replacement = GameEntity::test_default(20, "MTNK", "Americans", 9, 9);
    replacement.position.set_rx_for_test(99);
    store.insert(replacement);
    let slot20_replaced = store.slot_of(20).expect("slot 20 replaced");
    assert_eq!(slot20_replaced.index(), slot20_after.index());
    assert_ne!(slot20_replaced.generation(), slot20_after.generation());
    assert!(!store.is_live_slot(slot20_after));
    assert!(store.get_slot(slot20_after).is_none());
    assert_eq!(store.get_slot(slot20_replaced).unwrap().position.rx(), 99);

    // Direct-slot fallback helpers still resolve stale slot30_before safely by
    // falling back to stable_id 30 (never mutating entity 40 at index 2).
    let (resolved_slot, entity) = store
        .get_at_slot(slot30_before, 30)
        .expect("stale slot resolves");
    assert_eq!(resolved_slot, slot30_after);
    assert_eq!(entity.stable_id(), 30);

    store.count_mission_ai_visit_at_slot(slot30_before, 30);
    assert_eq!(store.mission_ai_counter(30), Some(1));
    assert_eq!(store.mission_ai_counter(40), Some(0));
    store.advance_turret_anim_frame_at_slot(slot30_before, 30);
    assert_eq!(store.turret_anim_frame_at(slot30_after).frame(), 1);
    assert_eq!(store.turret_anim_frame_at(slot40).frame(), 0);
    store.publish_resting_marks_at_slot(
        slot30_before,
        30,
        RestDecision {
            quiet: RestState::Ready(true),
            ..RestDecision::STEADY
        },
    );
    assert!(store.is_quiet_at(slot30_after));
    assert!(store.is_steady_at(slot30_after));
    assert!(store.is_locomotor_resting_at(slot30_after));
    assert!(!store.is_quiet_at(slot40));

    // Mutable access via pure slot updates the live entity and notes touch logs.
    store
        .get_slot_mut(slot40)
        .unwrap()
        .position
        .set_rx_for_test(44);
    assert_eq!(store.get(40).unwrap().position.rx(), 44);
    assert!(!store.is_quiet_at(slot40));

    // Re-inserting a removed id into its uncompacted tombstone assigns a fresh
    // generation so the pre-removal handle stays invalid.
    store.remove(30);
    assert!(!store.is_live_slot(slot30_after));
    store.insert(GameEntity::test_default(30, "MTNK", "Americans", 7, 7));
    let slot30_reborn = store.slot_of(30).expect("slot 30 reborn");
    assert_eq!(slot30_reborn.index(), slot30_after.index());
    assert_ne!(slot30_reborn.generation(), slot30_after.generation());
    assert!(!store.is_live_slot(slot30_after));
    assert!(store.get_slot(slot30_after).is_none());
    assert_eq!(store.get_slot(slot30_reborn).unwrap().stable_id(), 30);

    // Out-of-order insertion below existing ids shifts higher slots right and
    // invalidates their pre-shift handles while keeping lower slots valid.
    let slot20_before_shift = store.slot_of(20).expect("slot 20 before shift");
    let slot40_before_shift = store.slot_of(40).expect("slot 40 before shift");
    store.insert(GameEntity::test_default(25, "MTNK", "Americans", 8, 8));
    let slot25 = store.slot_of(25).expect("slot 25");
    let slot40_after_shift = store.slot_of(40).expect("slot 40 after shift");
    assert!(store.is_live_slot(slot20_before_shift));
    assert!(!store.is_live_slot(slot40_before_shift));
    assert_eq!(slot40_after_shift.index(), slot40_before_shift.index() + 1);
    assert_eq!(store.get_slot(slot25).unwrap().stable_id(), 25);
    assert_eq!(store.get_slot(slot40_after_shift).unwrap().stable_id(), 40);

    // `focus_slot` and `focused_slot` stay in sync across stale handles,
    // replacement, removal, and compaction.
    store.focus_slot(slot40_before_shift, 40);
    assert_eq!(store.slot_of(40), Some(slot40_after_shift));
    store.focus_slot(slot25, 25);
    assert_eq!(store.slot_of(25), Some(slot25));
    store.insert(GameEntity::test_default(25, "MTNK", "Americans", 9, 9));
    let slot25_replaced = store.slot_of(25).expect("focused replaced 25");
    assert_ne!(slot25_replaced, slot25);
    store.remove(25);
    assert_eq!(store.slot_of(25), None);

    // `Clone` and `Deserialize` both yield valid generational handles.
    let cloned = store.clone();
    assert_eq!(cloned.get_slot(slot40_after_shift).unwrap().stable_id(), 40);
    let restored: EntityStore = crate::util::save_codec::deserialize(&save(&store)).unwrap();
    let restored40 = restored.slot_of(40).expect("restored 40");
    assert_eq!(restored.get_slot(restored40).unwrap().stable_id(), 40);
}

/// A touch log names each handed-out id once until its reader takes it,
/// in the order of first hand-outs, and again after the take. Slots that
/// compaction moves hide no hand-out: over random hand-outs, inserts and
/// removals each take names exactly the ids written since the last.
#[test]
fn touch_logs_name_each_handed_out_id_once_per_take() {
    let mut store = store_of(1..=8);
    store.take_blocker_sources(false);
    store.take_expiry_touches_for_test();
    for id in [3, 5, 3, 3, 8, 5, 3] {
        store.get_mut(id);
    }
    assert_eq!(
        store.take_expiry_touches_for_test(),
        Touched::Ids(vec![3, 5, 8])
    );
    assert_eq!(
        store.take_blocker_sources(false),
        Touched::Ids(vec![3, 5, 8])
    );
    for id in [5, 3, 5] {
        store.get_mut(id);
    }
    assert_eq!(
        store.take_expiry_touches_for_test(),
        Touched::Ids(vec![5, 3])
    );

    let mut store = store_of(1..=300);
    store.take_expiry_touches_for_test();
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
                let Touched::Ids(ids) = store.take_expiry_touches_for_test() else {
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
/// and saves as before, its sleeper, visit count and marks included. A slot
/// whose object is gone, or one past the end, warms nothing.
#[test]
fn warming_by_slot_reads_and_wakes_nothing() {
    let ids = [2, 3, 5, 8];
    let mut store = store_of(ids);
    store.sleep_until(5, 50, 1);
    store.count_mission_ai_visit(5);
    store.set_quiet(8);
    store.take_blocker_sources(false);
    store.take_expiry_touches_for_test();
    store.take_looks();
    let slots: Vec<_> = ids
        .iter()
        .map(|&id| store.get_in_hot_slot(id).unwrap().0)
        .collect();
    let before = (reads(&store, &ids), save(&store));
    let counts = (store.hand_outs(), store.lookups_for_test());
    fn warm_all(store: &EntityStore, slots: &[EntitySlot]) {
        for &slot in slots {
            store.warm_at_slot(slot);
            store.warm_movement_at(slot);
            store.warm_with_slot_hint(Some(slot), store.id_at_slot(slot).unwrap_or(5));
            store.warm_with_slot_hint(None, 8);
        }
    }
    warm_all(&store, &slots);
    assert_eq!((store.hand_outs(), store.lookups_for_test()), counts);
    assert_eq!((reads(&store, &ids), save(&store)), before);
    assert_eq!(logged(&mut store), <[BTreeSet<u64>; 3]>::default());

    assert!(store.remove(3).is_some());
    logged(&mut store);
    let left = [2, 5, 8];
    let before = (reads(&store, &left), save(&store));
    let counts = (store.hand_outs(), store.lookups_for_test());
    warm_all(&store, &[slots[1], store_of(1..=5).slot_of(5).unwrap()]);
    assert_eq!((store.hand_outs(), store.lookups_for_test()), counts);
    assert_eq!((reads(&store, &left), save(&store)), before);
    assert_eq!(logged(&mut store), <[BTreeSet<u64>; 3]>::default());
}

/// One hand-out for a visit's counter step and stage tick leaves the
/// store as the two calls did: the entities, visits counted, sleep
/// cells and their stamps, and the touch logs.
#[test]
fn counting_a_visit_and_ticking_its_stage_at_once_matches_the_two_calls() {
    let ids = [2, 3, 5, 8, 34];
    for stage in [None, Some(7)] {
        let mut apart = store_of(ids);
        apart.sleep_until(5, 50, 1);
        apart.count_mission_ai_visit(5);
        apart.count_mission_ai_visit(5);
        apart.set_quiet(8);
        let mut once = apart.clone();
        for store in [&mut apart, &mut once] {
            store.take_blocker_sources(false);
            store.take_expiry_touches_for_test();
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

#[test]
fn slot_hint_helpers_validate_removal_replacement_shift_and_compaction() {
    let mut store = EntityStore::new();
    for id in [10u64, 20, 30] {
        let entity = GameEntity::test_default(id, "MTNK", "Americans", id as u16, 0);
        store.insert(entity);
    }
    let s20 = store.slot_of(20).unwrap();
    let owner20 = store.owner_of(20).unwrap();

    // Valid hint hits directly without id-index hashing.
    assert_eq!(store.resolve_slot(Some(s20), 20), Some(s20));
    assert_eq!(store.owner_with_slot_hint(Some(s20), 20), Some(owner20));
    assert_eq!(
        store
            .get_with_slot_hint(Some(s20), 20)
            .map(|(s, e)| (s, e.stable_id())),
        Some((s20, 20))
    );
    // `None` hint falls back cleanly.
    assert_eq!(store.resolve_slot(None, 20), Some(s20));
    assert_eq!(store.owner_with_slot_hint(None, 20), Some(owner20));

    // Mid-insert of a lower stable_id shifts slot indices: stale hint falls back
    // to the new slot instead of aliasing the entity that moved into `s20.index()`.
    store.insert(GameEntity::test_default(5, "MTNK", "Soviets", 5, 0));
    let s20_shifted = store.slot_of(20).unwrap();
    assert_ne!(s20_shifted, s20);
    assert_eq!(store.resolve_slot(Some(s20), 20), Some(s20_shifted));
    assert_eq!(store.owner_with_slot_hint(Some(s20), 20), Some(owner20));
    assert_eq!(
        store
            .get_with_slot_hint(Some(s20), 20)
            .map(|(s, e)| (s, e.stable_id())),
        Some((s20_shifted, 20))
    );

    // Same-id replacement bumps generation: old hint resolves to new generation.
    store.insert(GameEntity::test_default(20, "HTNK", "Libya", 20, 0));
    let s20_replaced = store.slot_of(20).unwrap();
    let new_owner20 = store.owner_of(20).unwrap();
    assert_ne!(s20_replaced, s20_shifted);
    assert_eq!(
        store.resolve_slot(Some(s20_shifted), 20),
        Some(s20_replaced)
    );
    assert_eq!(
        store.owner_with_slot_hint(Some(s20_shifted), 20),
        Some(new_owner20)
    );

    // Compaction shifts remaining slots: old hint for surviving entity 30 falls
    // back to its compacted slot, and removed entity 20 returns `None`.
    let s30_before = store.slot_of(30).unwrap();
    assert!(store.remove(5).is_some());
    assert!(store.remove(10).is_some());
    assert!(store.remove(20).is_some());
    store.compact();
    let s30_after = store.slot_of(30).unwrap();
    assert_ne!(s30_after.index(), s30_before.index());
    assert_eq!(store.resolve_slot(Some(s20_replaced), 20), None);
    assert_eq!(store.owner_with_slot_hint(Some(s20_replaced), 20), None);
    assert!(store.get_with_slot_hint(Some(s20_replaced), 20).is_none());
    assert_eq!(store.resolve_slot(Some(s30_before), 30), Some(s30_after));
    assert_eq!(
        store
            .get_with_slot_hint(Some(s30_before), 30)
            .map(|(s, e)| (s, e.stable_id())),
        Some((s30_after, 30))
    );
}

#[test]
fn mission_visits_are_current_through_sleep_save_compaction_and_wake() {
    let mut store = store_of([10, 20, 30]);
    let s10 = store.slot_of(10).unwrap();
    store.restart_native_stage(20, 4, 12, 3);
    let s20 = store.slot_of(20).unwrap();
    let hand_outs_before = store.hand_outs();

    // Pure dense steady commit counts visits and ticks stage without
    // handing out or waking the cold GameEntity.
    store.count_visit_and_tick_stage_at_slot(s20, 20, Some(15));
    store.count_visit_and_tick_stage_at_slot(s20, 20, Some(18));
    assert_eq!(store.hand_outs(), hand_outs_before);
    assert_eq!(store.mission_ai_counter(20), Some(2));
    assert_eq!(store.mission(20).unwrap().ai_counter(), 2);
    assert_eq!(store.stage(20).unwrap().value(), 6);

    // Reverting one visit updates the counter before any cold wake.
    store.undo_probe_visit(20);
    assert_eq!(store.mission_ai_counter(20), Some(1));

    // Serialization preserves both the dense stage and current ai_counter.
    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.stage(20), store.stage(20));
    assert_eq!(restored.mission_ai_counter(20), Some(1));
    assert_eq!(restored.mission(20).unwrap().ai_counter(), 1);

    // Compaction keeps the dense stage aligned with the shifted slot.
    store.remove(10);
    store.compact();
    let s20_after = store.slot_of(20).unwrap();
    assert_ne!(s20_after.index(), s20.index());
    assert_eq!(store.stage_at(s20_after).value(), 6);

    // Waking via get_mut preserves the dense mission count.
    let _ = store.get_mut(20).unwrap();
    assert_eq!(store.mission(20).unwrap().ai_counter(), 1);
    assert_eq!(store.mission_ai_counter(20), Some(1));

    // Direct-slot estimated health recovery works with valid and stale slots.
    store.debit_estimated_health(20, 25);
    assert_eq!(store.estimated_health(20).unwrap().get(), 75);
    store.debit_estimated_health(30, 20);
    let other = store.estimated_health(30);
    assert!(store.recover_estimated_health(20, Some(s20), 4));
    assert_eq!(store.estimated_health(20).unwrap().get(), 76);
    assert!(!store.recover_estimated_health(20, Some(s20_after), 8));
    assert!(store.recover_estimated_health(20, None, 12));
    assert_eq!(store.estimated_health(20).unwrap().get(), 77);
    assert!(!store.recover_estimated_health(10, Some(s10), 12));
    assert_eq!(store.estimated_health(20).unwrap().get(), 77);
    assert_eq!(store.estimated_health(30), other);

    // Wakes caused by either a stage tick or a mutable handout leave the
    // visited mission count untouched.
    let s30 = store.slot_of(30).unwrap();
    store.count_visit_and_tick_stage_at_slot(s30, 30, None);
    store.record_sleep_after_turn_at_slot(s30, 30, 50, Some((100, 7)));
    assert_eq!(store.fit_until_for_test(30), 51);
    assert!(store.sleeps_until(30).is_none());
    store.record_sleep_after_turn_at_slot(s30, 30, 51, Some((100, 7)));
    store.count_mission_ai_visit(30);
    store.count_mission_ai_visit(30);
    assert_eq!(store.sleeps_until_at(s30), Some((100, 7)));
    assert_eq!(store.mission_ai_counter(30), Some(3));
    store.tick_native_stage_at_slot(s30, 30, 10);
    assert_eq!(store.sleeps_until_at(s30), None);
    assert_eq!(store.fit_until_for_test(30), 0);
    assert_eq!(store.mission_ai_counter(30), Some(3));
    assert_eq!(store.mission(30).unwrap().ai_counter(), 3);
    // While awake (wake_at == 0), fit_until is preserved when a cold wake
    // preserves the count.
    store.record_sleep_after_turn_at_slot(s30, 30, 120, Some((200, 1)));
    let _ = store.get_mut(30).unwrap();
    assert_eq!(store.mission(30).unwrap().ai_counter(), 3);
    assert_eq!(store.fit_until_for_test(30), 121);
}

#[test]
fn non_expiry_slot_mutations_notify_blocker_plane_without_flooding_expiry_listeners() {
    let mut store = EntityStore::new();
    store.insert(GameEntity::test_default(10, "MTNK", "Americans", 2, 2));
    store.insert(GameEntity::test_default(20, "E1", "Americans", 3, 3));
    let _ = store.take_blocker_sources(false);
    let _ = store.take_expiry_touches_for_test();

    let s10 = store.slot_of(10).unwrap();
    let s20 = store.slot_of(20).unwrap();
    store.with_non_expiry_mut_at_slot(s10, 10, |e| {
        e.position.set_rx_for_test(5);
    });
    store.apply_pure_infantry_turn_at_slot(s20, 20, 10, false, true, None, None);

    assert_eq!(
        store.take_blocker_sources(false),
        Touched::Ids(vec![10, 20])
    );
    assert_eq!(
        store.take_expiry_touches_for_test(),
        Touched::Ids(Vec::new())
    );

    // Ordinary get_mut still notifies ExpiryListeners.
    let _ = store.get_mut(10).unwrap();
    assert_eq!(store.take_expiry_touches_for_test(), Touched::Ids(vec![10]));
}

#[test]
fn in_place_replacement_across_categories_updates_all_registries_and_layout_version() {
    let mut store = EntityStore::new();
    let v0 = store.slot_layout_version();
    store.insert(GameEntity::test_default_of_category(
        10,
        "GAPOWR",
        "Americans",
        2,
        2,
        EntityCategory::Structure,
    ));
    assert_eq!(store.building_registry_len(), 1);
    assert_eq!(store.foot_registry_len(), 0);
    assert_eq!(store.infantry_registry_len(), 0);
    assert_eq!(store.techno_registry_len(), 1);

    // Replace Structure -> Infantry in place.
    let v1 = store.slot_layout_version();
    store.insert(GameEntity::test_default_of_category(
        10,
        "E1",
        "Americans",
        2,
        2,
        EntityCategory::Infantry,
    ));
    assert!(store.slot_layout_version() > v1);
    assert_eq!(store.building_registry_len(), 0);
    assert_eq!(store.foot_registry_len(), 1);
    assert_eq!(store.infantry_registry_len(), 1);
    assert_eq!(store.techno_registry_len(), 1);

    // Replace Infantry -> Unit in place.
    let v2 = store.slot_layout_version();
    store.insert(GameEntity::test_default_of_category(
        10,
        "MTNK",
        "Americans",
        2,
        2,
        EntityCategory::Unit,
    ));
    assert!(store.slot_layout_version() > v2);
    assert_eq!(store.building_registry_len(), 0);
    assert_eq!(store.foot_registry_len(), 1);
    assert_eq!(store.infantry_registry_len(), 0);
    assert_eq!(store.techno_registry_len(), 1);

    // Replace Unit -> Structure in place.
    let v3 = store.slot_layout_version();
    store.insert(GameEntity::test_default_of_category(
        10,
        "GAPOWR",
        "Americans",
        2,
        2,
        EntityCategory::Structure,
    ));
    assert!(store.slot_layout_version() > v3);
    assert!(v3 > v0);
    assert_eq!(store.building_registry_len(), 1);
    assert_eq!(store.foot_registry_len(), 0);
    assert_eq!(store.infantry_registry_len(), 0);
    assert_eq!(store.techno_registry_len(), 1);
}

#[test]
fn movement_keeps_resting_marks_and_reads_the_current_pose() {
    let mut store = EntityStore::new();
    let entity = GameEntity::test_default(10, "MTNK", "Americans", 2, 2);
    store.insert(entity);
    store.health_mut_for_test(10).unwrap().set_for_test(300);

    let slot = store.slot_of(10).unwrap();
    assert_eq!(store.health_at(slot).current(), 300);
    assert!(!store.status_at(slot).on_bridge());
    store.publish_resting_marks_at_slot(
        slot,
        10,
        RestDecision {
            quiet: RestState::Ready(true),
            ..RestDecision::STEADY
        },
    );
    assert!(store.is_steady_at(slot));
    assert!(store.is_quiet_at(slot));

    store.count_visit_and_tick_stage_at_slot(slot, 10, Some(5));
    assert!(store.is_steady_at(slot));
    assert!(!store.is_quiet_at(slot));

    // A scan deadline and a mission deadline advance independently.
    store.begin_pass();
    store.complete_steady_scan(slot, 10, 10, 7, false);
    assert_eq!(store.passive_scan_at(slot).last_scan_frame(), 10);
    assert!(!store.passive_scan_at(slot).timer().due(16));
    assert!(store.passive_scan_at(slot).timer().due(17));
    assert!(store.written_this_pass_at(slot));

    store.write_steady_dispatch_epilogue_at_slot(slot, 10, 12, 15);
    assert!(store.is_steady_at(slot));
    let deadline = store.mission_at(slot).dispatch_timer();
    assert!(!deadline.due(26));
    assert!(deadline.due(27));

    store.edit_movement(slot, 10, true, |_, mut hot| {
        hot.on_bridge_mut().store(true);
    });
    assert!(store.is_steady_at(slot));
    assert!(store.status_at(slot).on_bridge());
    store.edit_movement(slot, 10, false, |_, _| {});
    assert!(!store.is_steady_at(slot));
    store.publish_resting_marks_at_slot(slot, 10, RestDecision::STEADY);
    assert!(store.is_steady_at(slot));
    store.wake_all();
    assert!(!store.is_steady_at(slot));
}

#[test]
fn entity_store_round_trips_seldom_door_and_boxed_rocking_and_low_bridge_tube() {
    use crate::map::tube_facts::TubeId;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::state::LowBridgeTubeMovementState;
    use crate::sim::rocking::rocking_state::RockingState;
    use crate::util::native_x87::NativeF32Bits;

    let mut store = EntityStore::new();
    let mut entity = GameEntity::test_default(42, "MTNK", "Americans", 3, 4);
    entity.open_door(10, 50);
    store.insert(entity);
    // Low-bridge tube state and rocking live in store columns, not on
    // the record; only the door legitimately materialises
    // `Attachments`.
    store.set_low_bridge_tube_state(
        42,
        Some(LowBridgeTubeMovementState::for_test(
            TubeId(2),
            3,
            DriveCoord::cell(5, 6, 0),
        )),
    );
    assert!(store.set_rocking_for_test(
        42,
        Some(RockingState::from_native_for_test(
            NativeF32Bits::from_bits(0.25f32.to_bits()),
            NativeF32Bits::from_bits((-0.5f32).to_bits()),
            NativeF32Bits::POSITIVE_ZERO,
            NativeF32Bits::POSITIVE_ZERO,
        )),
    ));

    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    let orig = store.get(42).unwrap();
    let got = restored.get(42).unwrap();
    assert_eq!(got.door_timer_fields(), orig.door_timer_fields());
    assert_eq!(restored.rocking(42), store.rocking(42));
    assert_eq!(
        restored.rocking_angles_native(42),
        store.rocking_angles_native(42)
    );
    assert_eq!(
        restored.low_bridge_tube_state(42),
        store.low_bridge_tube_state(42)
    );
    assert_eq!(save(&restored), bytes);
}

#[test]
fn animation_survives_replacement_holes_compaction_and_restore() {
    use crate::rules::animation_sequence::SequenceKind;
    use crate::sim::animation_state::Animation;
    let mut store = store_of([1, 21, 100, 8, 41]);
    let mut animation = Animation::new(SequenceKind::Attack);
    animation.set_frame_index_for_test(3);
    animation.set_elapsed_frames_for_test(15);
    store.set_animation_for_test(100, Some(animation));
    store.set_animation_for_test(41, Some(Animation::new(SequenceKind::Stand)));
    store.insert(make_entity(41));
    store.remove(8);
    store.insert(make_entity(4));
    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(save(&restored), bytes);
    store.compact();
    assert_eq!(save(&store), bytes);
    for copy in [&store, &restored] {
        let saved = copy.hot_of(100).unwrap().animation().unwrap();
        assert_eq!(saved.sequence(), SequenceKind::Attack);
        assert_eq!(saved.frame_index(), 3);
        assert_eq!(saved.elapsed_frames(), 15);
        assert!(copy.hot_of(41).unwrap().animation().is_none());
    }
}

#[test]
fn conditional_clock_edits_look_up_once_and_leave_refused_rows_asleep() {
    let mut store = store_of([1, 2]);
    for id in [1, 2] {
        store.sleep_until(id, 50, 0);
    }
    store.begin_pass();
    store.take_blocker_sources(false);
    store.take_expiry_touches_for_test();
    let count = store.lookups_for_test().0;
    assert!(store.airstrike_tint_mut_if(1, |_| false).is_none());
    assert!(store.unit_firing_counter_mut_if(2, |_| true).is_some());
    assert_eq!(store.lookups_for_test().0 - count, 2);
    assert_eq!(store.sleeping_count(), 1);
    assert!(!store.written_this_pass(1));
    assert!(store.written_this_pass(2));
    for changes in [
        store.take_blocker_sources(false),
        store.take_expiry_touches_for_test(),
    ] {
        assert_eq!(changes, Touched::Ids(vec![]));
    }

    assert!(store.get_mut_with_health(1).is_some());
    assert_eq!(store.sleeping_count(), 0);
    for changes in [
        store.take_blocker_sources(false),
        store.take_expiry_touches_for_test(),
    ] {
        assert_eq!(changes, Touched::Ids(vec![1]));
    }
}

#[test]
fn pass_wrap_clears_stamps_and_new_rows_inherit_the_current_pass() {
    let mut store = store_of([1, 3]);
    store.begin_pass();
    store.get_mut(1);
    assert!(store.written_this_pass(1));
    for _ in 1..=u16::MAX {
        store.begin_pass();
    }
    assert_eq!(store.current_pass(), 1);
    assert!(store.unchanged_in_pass(1));
    store.insert(make_entity(2));
    assert!(store.written_this_pass(2));
    store.remove(1);
    store.compact();
    assert!(store.written_this_pass(2));
    assert!(store.unchanged_in_pass(3));
    assert_eq!(store.clone().current_pass(), 0);
}

#[test]
fn the_blocker_filter_never_filters_pointer_expiry_or_unclassified_edits() {
    let mut store = EntityStore::new();
    store.insert(GameEntity::test_default(3, "MTNK", "Americans", 2, 2));
    store.insert(GameEntity::test_default_of_category(
        5,
        "GAPOWR",
        "Americans",
        2,
        3,
        EntityCategory::Structure,
    ));
    assert_eq!(store.take_blocker_sources(true), Touched::All);
    assert_eq!(store.take_expiry_touches_for_test(), Touched::All);
    let before = store.hand_outs();
    for id in [3, 5, 3] {
        let _ = store.get_mut(id).unwrap();
    }
    assert_eq!(store.hand_outs() - before, 3);
    assert_eq!(store.take_blocker_sources(false), Touched::Ids(vec![5]));
    assert_eq!(
        store.take_expiry_touches_for_test(),
        Touched::Ids(vec![3, 5])
    );
    let _ = store.get_mut(3).unwrap();
    assert_eq!(store.take_blocker_sources(true), Touched::Ids(vec![3]));
    store.remove(3);
    assert_eq!(store.take_blocker_sources(true), Touched::Ids(vec![3]));
    assert_eq!(store.take_expiry_touches_for_test(), Touched::Ids(vec![3]));
}

#[test]
fn damage_fires_absent_reads_default_and_never_allocates_or_wakes() {
    let mut store = store_of([1, 2]);
    assert!(!store.damage_fires(42).is_active());
    assert_eq!(store.damage_fires(42).anim_ids(), &[None; 8]);
    assert!(!store.damage_fires_is_stored(42));
    assert!(!store.damage_fires_is_stored(1));
    assert_eq!(store.damage_fire_slot_id(42, 0), None);
    assert_eq!(store.damage_fire_slot_id(1, 0), None);
    assert_eq!(store.damage_fire_slot_id(1, 8), None);
    assert!(store.damage_fires_stored_mut(42).is_none());
    assert!(store.damage_fires_stored_mut(1).is_none());
    let slot = store.slot_of(1).unwrap();
    assert!(!store.damage_fires_at(slot).is_active());
    assert!(!store.damage_fires_at_slot_is_stored(slot));
    assert!(store.get(1).unwrap().has_attachments() == false);

    store.sleep_until(1, 50, 0);
    let hand_outs = store.hand_outs();
    let _ = store.damage_fires(1);
    let _ = store.damage_fires_at(slot);
    let _ = store.damage_fires_is_stored(1);
    let _ = store.damage_fire_slot_id(1, 3);
    assert!(store.damage_fires_stored_mut(1).is_none());
    assert_eq!(
        store.hand_outs(),
        hand_outs,
        "reads and stored-mut no-ops hand nothing out"
    );
    assert_eq!(store.sleeps_until(1), Some((50, 0)), "reads never wake");

    // The hand-out that may write wakes and stores.
    assert!(store.damage_fires_mut(1).is_some());
    assert!(store.damage_fires_is_stored(1));
    assert!(store.sleeps_until(1).is_none());
}

#[test]
fn damage_fires_helpers_fill_clear_and_transition() {
    let mut store = store_of([1, 2]);
    store.store_damage_fire_transition(1, false);
    assert!(
        !store.damage_fires_is_stored(1),
        "inactive store on an absent row allocates nothing"
    );
    store.store_damage_fire_transition(1, true);
    assert!(store.damage_fires_is_stored(1));
    assert!(store.damage_fires(1).is_active());

    store.fill_damage_fire_slot(1, 0, 77);
    store.fill_damage_fire_slot(1, 2, 78);
    store.fill_damage_fire_slot(1, 8, 79);
    assert_eq!(store.damage_fire_slot_id(1, 0), Some(77));
    assert_eq!(store.damage_fire_slot_id(1, 2), Some(78));
    assert_eq!(store.damage_fire_slot_id(1, 1), None);
    store.fill_damage_fire_slot(42, 0, 80);
    assert!(!store.contains(42));

    store.clear_damage_fire_slot_if_stored(1, 0);
    store.clear_damage_fire_slot_if_stored(1, 0);
    assert_eq!(store.damage_fire_slot_id(1, 0), None);
    assert_eq!(store.damage_fire_slot_id(1, 2), Some(78));
    store.clear_damage_fire_slot_if_stored(2, 0);
    assert!(
        !store.damage_fires_is_stored(2),
        "clearing an absent row allocates nothing"
    );

    store.store_damage_fire_transition(1, false);
    assert!(
        store.damage_fires_is_stored(1),
        "a stored row keeps storage when cleared to default"
    );
    assert!(!store.damage_fires(1).is_active());
    assert_eq!(store.damage_fire_slot_id(1, 2), Some(78));
}

#[test]
fn damage_fires_follow_replace_remove_reinsert_and_holes() {
    let mut store = EntityStore::new();
    for id in [1, 2, 3, 4, 5] {
        store.insert(make_entity(id));
    }
    store.fill_damage_fire_slot(3, 1, 31);
    store.fill_damage_fire_slot(5, 0, 51);
    store.store_damage_fire_transition(3, true);

    // Replacing a row resets the column to empty.
    store.insert(make_entity(3));
    assert!(!store.damage_fires_is_stored(3));
    assert_eq!(store.damage_fire_slot_id(3, 1), None);
    assert_eq!(
        store.damage_fire_slot_id(5, 0),
        Some(51),
        "neighbours untouched by a replace"
    );

    store.fill_damage_fire_slot(3, 1, 31);
    store.remove(2);
    store.remove(4);
    assert_eq!(
        store.damage_fire_slot_id(3, 1),
        Some(31),
        "holes keep live rows aligned"
    );
    assert_eq!(store.damage_fire_slot_id(5, 0), Some(51));
    assert!(!store.contains(2));
    store.compact();
    assert_eq!(
        store.damage_fire_slot_id(3, 1),
        Some(31),
        "compaction moves the column by value"
    );
    assert_eq!(store.damage_fire_slot_id(5, 0), Some(51));
    assert_eq!(store.damage_fire_slot_id(1, 0), None);
    assert_eq!(store.damage_fires(1).anim_ids(), &[None; 8]);

    // Re-inserting a removed id starts empty.
    store.insert(make_entity(2));
    assert!(!store.damage_fires_is_stored(2));
    assert_eq!(store.damage_fire_slot_id(2, 0), None);
    assert_eq!(store.damage_fire_slot_id(3, 1), Some(31));
}

#[test]
fn damage_fires_shift_with_out_of_order_insert() {
    let mut store = EntityStore::new();
    store.insert(make_entity(3));
    store.fill_damage_fire_slot(3, 4, 34);
    store.insert(make_entity(1));
    assert_eq!(
        store.damage_fire_slot_id(3, 4),
        Some(34),
        "insert shifting rows keeps the column aligned"
    );
    assert_eq!(store.damage_fire_slot_id(1, 4), None);
    assert!(!store.damage_fires_is_stored(1));
}

#[test]
fn damage_fires_clone_is_independent() {
    let mut store = store_of([1, 2]);
    store.fill_damage_fire_slot(1, 0, 11);
    store.store_damage_fire_transition(1, true);
    let mut clone = store.clone();
    clone.clear_damage_fire_slot_if_stored(1, 0);
    clone.store_damage_fire_transition(1, false);
    clone.fill_damage_fire_slot(2, 1, 22);
    assert_eq!(store.damage_fire_slot_id(1, 0), Some(11));
    assert!(store.damage_fires(1).is_active());
    assert_eq!(store.damage_fire_slot_id(2, 1), None);
    assert_eq!(clone.damage_fire_slot_id(1, 0), None);
    assert!(!clone.damage_fires(1).is_active());
    assert_eq!(clone.damage_fire_slot_id(2, 1), Some(22));
}

#[test]
fn damage_fires_round_trip_through_the_store_without_materializing_attachments() {
    let mut store = store_of([1, 2, 3]);
    store.fill_damage_fire_slot(2, 3, 23);
    store.store_damage_fire_transition(2, true);
    store.body_frame_counter_mut(1).unwrap().set_for_test(9);
    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.damage_fire_slot_id(2, 3), Some(23));
    assert!(restored.damage_fires(2).is_active());
    assert!(restored.damage_fires_is_stored(2));
    assert!(!restored.damage_fires_is_stored(1));
    assert_eq!(restored.damage_fire_slot_id(1, 3), None);
    assert_eq!(restored.body_frame_counter(1), store.body_frame_counter(1));
    // A fire-only load transfers the column, not an Attachments box.
    assert!(!restored.get(2).unwrap().has_attachments());
    assert_eq!(save(&restored), bytes);
}

#[test]
fn damage_fires_writes_leave_other_components_untouched() {
    let mut store = store_of([1, 2]);
    store.body_frame_counter_mut(1).unwrap().set_for_test(12);
    let hot_before = store.hot_of(1).unwrap();
    let position_before = store.get(1).unwrap().position.rx();
    store.fill_damage_fire_slot(1, 0, 99);
    store.store_damage_fire_transition(1, true);
    assert_eq!(store.hot_of(1), Some(hot_before));
    assert_eq!(store.get(1).unwrap().position.rx(), position_before);
}

fn recoil_for_test() -> Option<Box<crate::sim::game_entity::voxel_recoil_state::VoxelRecoil>> {
    use crate::rules::recoil::RecoilControl;
    use crate::sim::game_entity::voxel_recoil_state::{Recoil, VoxelRecoil};
    Some(Box::new(VoxelRecoil::new([
        Recoil::new(RecoilControl::default()),
        Recoil::new(RecoilControl::default()),
    ])))
}

fn insert_with_recoil(
    store: &mut EntityStore,
    id: u64,
    recoil: Option<Box<crate::sim::game_entity::voxel_recoil_state::VoxelRecoil>>,
) {
    store.insert_with_hot_and_voxel_recoil(
        make_entity(id),
        HotRow::constructed(0, 100),
        recoil,
        None,
        crate::sim::combat::parasite_state::FootParasite::UNLINKED,
    );
}

#[test]
fn voxel_recoil_interleaved_some_and_none_and_middle_insert() {
    let mut store = EntityStore::new();
    insert_with_recoil(&mut store, 1, recoil_for_test());
    insert_with_recoil(&mut store, 5, None);
    assert!(store.voxel_recoil_is_present(1));
    assert!(!store.voxel_recoil_is_present(5));
    assert!(!store.voxel_recoil_is_present(42));
    assert_eq!(store.voxel_recoil(42), ([0.0; 2], false));
    assert!(!store.voxel_recoil_moves(42));

    // Middle-row insert shifts the `None` row right, keeping alignment.
    insert_with_recoil(&mut store, 3, recoil_for_test());
    assert!(store.voxel_recoil_is_present(1));
    assert!(store.voxel_recoil_is_present(3));
    assert!(!store.voxel_recoil_is_present(5));
    assert_eq!(store.voxel_recoil(1), ([0.0; 2], false));
    assert_eq!(store.voxel_recoil(3), ([0.0; 2], false));
    assert_eq!(store.voxel_recoil(5), ([0.0; 2], false));
    let slot = store.slot_of(3).unwrap();
    assert_eq!(store.voxel_recoil_at(slot), ([0.0; 2], false));
    assert!(!store.voxel_recoil_moves_at(slot));
    assert_eq!(store.slot_ids(), [1, 3, 5]);
}

#[test]
fn voxel_recoil_replace_and_disabled_insert_stay_none() {
    let mut store = EntityStore::new();
    insert_with_recoil(&mut store, 2, recoil_for_test());
    store.fire_voxel_recoil(2, true);
    assert!(store.voxel_recoil_moves(2));

    // Replacement overwrites the column wholesale.
    insert_with_recoil(&mut store, 2, None);
    assert!(!store.voxel_recoil_is_present(2));
    assert!(!store.voxel_recoil_moves(2));
    insert_with_recoil(&mut store, 2, recoil_for_test());
    assert!(store.voxel_recoil_is_present(2));
    assert!(!store.voxel_recoil_moves(2));

    // `insert_with_hot` (no staged recoil) always passes `None`.
    store.insert(make_entity(2));
    assert!(!store.voxel_recoil_is_present(2));
    store.insert(make_entity(4));
    assert!(!store.voxel_recoil_is_present(4));
    assert_eq!(store.voxel_recoil(4), ([0.0; 2], false));
}

#[test]
fn voxel_recoil_remove_deferred_compaction_and_reinsert() {
    let mut store = EntityStore::new();
    for id in [1, 2, 3, 4] {
        insert_with_recoil(
            &mut store,
            id,
            if id % 2 == 0 { recoil_for_test() } else { None },
        );
    }
    store.set_defer_compaction(true);
    assert!(store.remove(2).is_some());
    assert!(!store.voxel_recoil_is_present(2));
    assert_eq!(store.voxel_recoil(2), ([0.0; 2], false));
    // Neighbours keep their rows in the hole.
    assert!(store.voxel_recoil_is_present(4));
    assert!(!store.voxel_recoil_is_present(3));
    assert!(
        store.slot_ids().contains(&2),
        "deferred hole stays in slot_ids"
    );

    store.set_defer_compaction(false);
    store.compact();
    assert!(!store.voxel_recoil_is_present(2));
    assert!(store.voxel_recoil_is_present(4));
    assert_eq!(store.slot_ids(), [1, 3, 4]);

    // Re-inserting a removed id starts from the staged value, not the hole.
    insert_with_recoil(&mut store, 2, None);
    assert!(!store.voxel_recoil_is_present(2));
    insert_with_recoil(&mut store, 2, recoil_for_test());
    assert!(store.voxel_recoil_is_present(2));
}

#[test]
fn voxel_recoil_clone_is_independent() {
    let mut store = EntityStore::new();
    insert_with_recoil(&mut store, 1, recoil_for_test());
    insert_with_recoil(&mut store, 2, None);
    let mut clone = store.clone();
    clone.fire_voxel_recoil(1, true);
    assert!(clone.voxel_recoil_moves(1));
    assert!(!store.voxel_recoil_moves(1));
    assert_eq!(store.voxel_recoil(1), ([0.0; 2], false));
    assert!(!store.voxel_recoil_is_present(2));
}

#[test]
fn voxel_recoil_round_trip_some_zeroed_some_active_and_none_without_attachments() {
    let mut store = EntityStore::new();
    insert_with_recoil(&mut store, 1, recoil_for_test()); // Some(zeroed)
    insert_with_recoil(&mut store, 2, recoil_for_test()); // Some(active)
    insert_with_recoil(&mut store, 3, None);
    store.fire_voxel_recoil(2, true);
    assert!(store.update_voxel_recoil_if_moving(2));
    assert_eq!(store.voxel_recoil(2), ([2.0; 2], true));

    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.voxel_recoil(1), ([0.0; 2], false));
    assert!(restored.voxel_recoil_is_present(1));
    assert_eq!(restored.voxel_recoil(2), ([2.0; 2], true));
    assert!(restored.voxel_recoil_is_present(2));
    assert_eq!(restored.voxel_recoil(3), ([0.0; 2], false));
    assert!(!restored.voxel_recoil_is_present(3));
    // A recoil-only load materialises no Attachments box.
    for id in [1, 2, 3] {
        assert!(!restored.get(id).unwrap().has_attachments(), "id {id}");
        assert!(!store.get(id).unwrap().has_attachments(), "id {id}");
    }
    assert_eq!(save(&restored), bytes);
}

#[test]
fn voxel_recoil_update_no_wake_at_rest_and_wake_when_moving() {
    let mut store = EntityStore::new();
    insert_with_recoil(&mut store, 1, recoil_for_test());
    insert_with_recoil(&mut store, 2, None);

    store.sleep_until(1, 50, 0);
    let hand_outs = store.hand_outs();
    assert!(!store.update_voxel_recoil_if_moving(1), "at rest");
    assert!(!store.update_voxel_recoil_if_moving(2), "None row");
    assert!(!store.update_voxel_recoil_if_moving(42), "absent");
    assert_eq!(
        store.hand_outs(),
        hand_outs,
        "refused updates hand nothing out"
    );
    assert_eq!(
        store.sleeps_until(1),
        Some((50, 0)),
        "at-rest update does not wake"
    );

    store.fire_voxel_recoil(1, true);
    assert!(store.voxel_recoil_moves(1));
    store.sleep_until(1, 50, 0);
    assert!(store.update_voxel_recoil_if_moving(1));
    assert!(store.sleeps_until(1).is_none(), "moving update wakes");
    assert_eq!(store.voxel_recoil(1), ([2.0; 2], true));
}

#[test]
fn voxel_recoil_fire_wakes_once_and_respects_has_turret() {
    let mut store = EntityStore::new();
    insert_with_recoil(&mut store, 1, recoil_for_test());
    insert_with_recoil(&mut store, 2, None);

    // `!has_turret` wakes (the old hand-out did) but does not arm.
    store.sleep_until(1, 50, 0);
    let hand_outs = store.hand_outs();
    store.fire_voxel_recoil(1, false);
    assert_eq!(store.hand_outs(), hand_outs + 1, "fire wakes exactly once");
    assert!(store.sleeps_until(1).is_none());
    assert!(!store.voxel_recoil_moves(1));

    // A `None` row also wakes and stays `None`.
    store.sleep_until(2, 50, 0);
    store.fire_voxel_recoil(2, true);
    assert!(store.sleeps_until(2).is_none());
    assert!(!store.voxel_recoil_is_present(2));

    // Absent id: no wake, no allocation, no panic.
    store.fire_voxel_recoil(42, true);
    assert!(!store.contains(42));

    store.fire_voxel_recoil(1, true);
    assert!(store.voxel_recoil_moves(1));
}

#[test]
fn voxel_recoil_phobos_zeroes_then_arms_and_stock_refire_preserves_travel() {
    let mut store = EntityStore::new();
    insert_with_recoil(&mut store, 1, recoil_for_test());
    insert_with_recoil(&mut store, 2, recoil_for_test());

    // Stock: fire, advance into recovery (travel 2), refire preserves it.
    store.fire_voxel_recoil(1, true);
    assert!(store.update_voxel_recoil_if_moving(1));
    assert_eq!(store.voxel_recoil(1), ([2.0; 2], true));
    store.fire_voxel_recoil(1, true);
    assert_eq!(
        store.voxel_recoil(1),
        ([2.0; 2], true),
        "stock refire preserves travel"
    );

    // Phobos: zero travel, then arm.
    store.fire_voxel_recoil(2, true);
    assert!(store.update_voxel_recoil_if_moving(2));
    assert_eq!(store.voxel_recoil(2), ([2.0; 2], true));
    store.record_phobos_voxel_recoil(2, true);
    assert_eq!(
        store.voxel_recoil(2),
        ([0.0; 2], true),
        "Phobos zeroes before arming"
    );
    assert!(store.update_voxel_recoil_if_moving(2));
    assert_eq!(store.voxel_recoil(2), ([2.0; 2], true));

    // `!has_turret` Phobos wakes but neither zeroes nor arms.
    store.record_phobos_voxel_recoil(2, false);
    assert_eq!(store.voxel_recoil(2), ([2.0; 2], true));
}

fn rocking_state_for_test(
    angle_sideways: f32,
    angle_forwards: f32,
    vel_sideways: f32,
    vel_forwards: f32,
) -> crate::sim::rocking::rocking_state::RockingState {
    use crate::util::native_x87::NativeF32Bits;
    crate::sim::rocking::rocking_state::RockingState::from_native_for_test(
        NativeF32Bits::from_bits(angle_sideways.to_bits()),
        NativeF32Bits::from_bits(angle_forwards.to_bits()),
        NativeF32Bits::from_bits(vel_sideways.to_bits()),
        NativeF32Bits::from_bits(vel_forwards.to_bits()),
    )
}

fn rocking_object_type() -> crate::rules::object_type::ObjectType {
    let ini = crate::rules::ini_parser::IniFile::from_str("[TEST]\n");
    let mut object = crate::rules::object_type::ObjectType::from_ini_section(
        "TEST",
        ini.section_or_empty("TEST"),
        crate::rules::object_type::ObjectCategory::Vehicle,
    );
    object.balloon_hover = false;
    object
}

#[test]
fn rocking_interleaved_some_and_none_and_middle_insert() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(5));
    assert!(store.rocking(1).is_none());
    assert!(store.rocking(5).is_none());
    assert!(store.rocking(42).is_none());
    assert_eq!(store.rocking_angles_native(42), [0.0; 2]);
    assert!(!store.rocking_updates(1));
    assert!(store.set_rocking_for_test(1, Some(rocking_state_for_test(0.25, 0.0, 0.0, 0.0))));
    assert_eq!(store.rocking_angles_native(1), [0.25, 0.0]);
    assert_eq!(store.rocking_angles_native(5), [0.0; 2]);

    // Middle-row insert keeps the column aligned.
    store.insert(make_entity(3));
    assert!(store.set_rocking_for_test(3, Some(rocking_state_for_test(0.0, -0.5, 0.0, 0.0))));
    assert_eq!(store.rocking_angles_native(1), [0.25, 0.0]);
    assert_eq!(store.rocking_angles_native(3), [0.0, -0.5]);
    assert_eq!(store.rocking_angles_native(5), [0.0; 2]);
    let slot = store.slot_of(3).unwrap();
    assert_eq!(store.rocking_at(slot).unwrap().angles_native(), [0.0, -0.5]);
    assert_eq!(store.rocking_angles_native_at(slot), [0.0, -0.5]);
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    // `LiveSlot` delegates to the same column.
    let live = store.live_slot(1).unwrap();
    assert_eq!(live.id(), 3);
    assert_eq!(live.rocking().unwrap().angles_native(), [0.0, -0.5]);
}

#[test]
fn rocking_replace_resets_and_remove_deferred_compaction() {
    let mut store = EntityStore::new();
    for id in [1, 2, 3, 4] {
        store.insert(make_entity(id));
    }
    assert!(store.set_rocking_for_test(2, Some(rocking_state_for_test(0.25, 0.0, 0.0, 0.0))));
    assert!(store.set_rocking_for_test(4, Some(rocking_state_for_test(0.0, 0.5, 0.0, 0.0))));
    assert!(store.rocking(2).is_some());

    // Replacement overwrites the column wholesale.
    store.insert(make_entity(2));
    assert!(store.rocking(2).is_none(), "replace resets rocking to None");

    store.set_defer_compaction(true);
    assert!(store.remove(4).is_some());
    assert!(store.rocking(4).is_none());
    assert!(
        store.slot_ids().contains(&4),
        "deferred hole stays in slot_ids"
    );
    assert!(store.rocking(1).is_none());
    assert!(store.rocking(3).is_none());

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 2, 3]);
    assert!(store.rocking(4).is_none());

    // Re-inserting a removed id starts from `None`, not the hole.
    store.insert(make_entity(4));
    assert!(store.rocking(4).is_none());
}

#[test]
fn rocking_follows_live_rows_through_holes_and_compaction() {
    let third = rocking_state_for_test(0.25, -0.125, 0.0, 0.5);
    let fifth = rocking_state_for_test(0.0, 0.5, -0.25, 0.0);
    let mut store = store_of([1, 2, 3, 4, 5]);
    assert!(store.set_rocking_for_test(3, Some(third)));
    assert!(store.set_rocking_for_test(5, Some(fifth)));

    store.set_defer_compaction(true);
    assert!(store.remove(2).is_some());
    assert!(store.remove(4).is_some());
    assert_eq!(
        store.rocking(3),
        Some(&third),
        "holes keep live rows aligned"
    );
    assert_eq!(store.rocking(5), Some(&fifth));

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    assert!(store.rocking(1).is_none());
    assert_eq!(
        store.rocking(3),
        Some(&third),
        "compaction moves the column with its row"
    );
    assert_eq!(store.rocking(5), Some(&fifth));
}

#[test]
fn rocking_clone_is_independent() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    assert!(store.set_rocking_for_test(1, Some(rocking_state_for_test(0.25, 0.0, 0.0, 0.0))));
    let mut clone = store.clone();
    clone.set_vel_sideways_native(
        1,
        crate::util::native_x87::NativeF32Bits::from_bits(0.5f32.to_bits()),
    );
    assert_eq!(store.rocking(1).unwrap().angles_native(), [0.25, 0.0]);
    assert_ne!(clone.rocking(1), store.rocking(1));
    assert!(clone.rocking(1).is_some());
    assert!(store.rocking(2).is_none());
    assert!(clone.rocking(2).is_none());
}

#[test]
fn rocking_round_trip_some_default_some_active_and_none_without_attachments() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.insert(make_entity(3));
    assert!(store.set_rocking_for_test(
        1,
        Some(crate::sim::rocking::rocking_state::RockingState::default())
    ));
    assert!(store.set_rocking_for_test(2, Some(rocking_state_for_test(0.25, -0.5, 0.1, -0.2)),));
    // 3 stays None.

    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(
        restored.rocking(1),
        Some(&crate::sim::rocking::rocking_state::RockingState::default())
    );
    assert_eq!(restored.rocking_angles_native(1), [0.0, 0.0]);
    assert_eq!(restored.rocking_angles_native(2), [0.25, -0.5]);
    assert!(restored.rocking(3).is_none());
    // A rocking-only load materialises no Attachments box.
    for id in [1, 2, 3] {
        assert!(!restored.get(id).unwrap().has_attachments(), "id {id}");
        assert!(!store.get(id).unwrap().has_attachments(), "id {id}");
    }
    assert_eq!(save(&restored), bytes);
}

#[test]
fn rocking_rejected_impulse_and_ion_allocate_nothing_but_wake() {
    use crate::sim::rocking::impulse::RockerImpulse;
    use crate::util::fixed_math::SimFixed;
    use crate::util::native_x87::NativeF32Bits;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    // Pre-existing state on 2 must survive a rejected impulse.
    assert!(store.set_rocking_for_test(2, Some(rocking_state_for_test(0.25, 0.0, 0.1, 0.0))));
    let hand_outs = store.hand_outs();
    let rejected = RockerImpulse {
        position: [0, 0, 0],
        origin: [0, 0, 0],
        body_facing: 0,
        force: NativeF32Bits::from_bits(0x3fc0_0000),
        weight: SimFixed::ONE,
        no_dampen: false,
        has_loaded_voxel: false,
    };
    assert!(!store.apply_rocker_impulse(1, rejected));
    assert!(
        store.rocking(1).is_none(),
        "rejected impulse allocates nothing"
    );
    assert_eq!(
        store.hand_outs(),
        hand_outs + 1,
        "rejected impulse wakes first"
    );
    assert!(!store.apply_rocker_impulse(2, rejected));
    assert_eq!(store.rocking_angles_native(2), [0.25, 0.0]);

    // Distance gate: identical origin/position.
    let zero_distance = RockerImpulse {
        has_loaded_voxel: true,
        ..rejected
    };
    assert!(!store.apply_rocker_impulse(1, zero_distance));
    assert!(store.rocking(1).is_none());

    // Ion distance gate: origin == position.
    let hand_outs = store.hand_outs();
    assert!(!store.apply_ion_blast_rocking(1, [0, 0, 0], [0, 0, 0], 0, 0));
    assert!(store.rocking(1).is_none(), "rejected ion allocates nothing");
    assert_eq!(store.hand_outs(), hand_outs + 1, "rejected ion wakes first");
    assert!(
        !store.apply_rocker_impulse(42, rejected),
        "absent id: no wake, no panic"
    );
}

#[test]
fn rocking_update_no_wake_at_rest_and_wake_when_moving() {
    use crate::util::fixed_math::SimFixed;
    use crate::util::native_x87::NativeF32Bits;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    assert!(store.set_rocking_for_test(
        1,
        Some(crate::sim::rocking::rocking_state::RockingState::default())
    ));
    let object = rocking_object_type();
    store.sleep_until(1, 50, 0);
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();
    assert!(
        !store.update_rocking(1, &object, SimFixed::ONE, 0),
        "Some(default) at rest"
    );
    assert!(
        !store.update_rocking(2, &object, SimFixed::ONE, 0),
        "None row"
    );
    assert!(
        !store.update_rocking(42, &object, SimFixed::ONE, 0),
        "absent"
    );
    assert_eq!(
        store.hand_outs(),
        hand_outs,
        "refused updates hand nothing out"
    );
    assert_eq!(
        store.sleeps_until(1),
        Some((50, 0)),
        "at-rest update does not wake"
    );
    assert_eq!(store.sleeps_until(2), Some((50, 0)));

    store.set_vel_sideways_native(1, NativeF32Bits::from_bits(0.1f32.to_bits()));
    assert!(store.rocking_updates(1));
    store.sleep_until(1, 50, 0);
    // Admitted (wakes), but the small angle requests no damage.
    assert!(!store.update_rocking(1, &object, SimFixed::ONE, 0));
    assert!(store.sleeps_until(1).is_none(), "moving update wakes");
    assert!(store.rocking(1).is_some());
}

#[test]
fn rocking_update_sinking_materialises_and_returns_no_damage() {
    use crate::util::fixed_math::SimFixed;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    {
        let entity = store.get_mut_for_test(1).unwrap();
        *entity.sinking_mut() = crate::sim::world::sinking_state::SinkingState::active_for_test();
    }
    assert!(store.rocking(1).is_none());
    assert!(store.rocking_updates(1), "sinking admits a visit");
    store.sleep_until(1, 50, 0);
    let object = rocking_object_type();
    assert!(!store.update_rocking(1, &object, SimFixed::ONE, 0));
    assert!(
        store.rocking(1).is_some(),
        "sinking materialises the zero state"
    );
    assert!(store.sleeps_until(1).is_none(), "sinking visit wakes");
}

#[test]
fn rocking_materialising_writers_and_stored_only_angle() {
    use crate::util::fixed_math::SimFixed;
    use crate::util::native_x87::NativeF32Bits;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    // tilt_after_unit_crush creates the state, and a new one takes the rate.
    store.tilt_after_unit_crush(1, NativeF32Bits::from_bits((-0.05f32).to_bits()), false);
    assert!(store.rocking(1).is_some());
    assert_eq!(
        store.rocking(1).unwrap().native_bits()[3],
        (-0.05f32).to_bits()
    );
    // Stored-only writer leaves a None row unwritten.
    store.set_angle_sideways_if_stored(2, SimFixed::from_num(0.5));
    assert!(store.rocking(2).is_none());
    store.set_angle_sideways(2, SimFixed::from_num(0.5));
    assert_eq!(store.rocking_angles_native(2), [0.5, 0.0]);
    store.set_angle_sideways_if_stored(2, SimFixed::ZERO);
    assert_eq!(store.rocking_angles_native(2), [0.0, 0.0]);
    // spin_for_crash always materialises (exact I16F16 rates).
    store.spin_for_crash(1, SimFixed::from_num(0.25), SimFixed::from_num(-0.5));
    assert_eq!(
        store.rocking(1).unwrap().native_bits()[2],
        0.25f32.to_bits()
    );
    assert_eq!(
        store.rocking(1).unwrap().native_bits()[3],
        (-0.5f32).to_bits()
    );
    // Absent ids do nothing.
    store.set_vel_forwards_native(42, NativeF32Bits::POSITIVE_ZERO);
    assert!(!store.contains(42));
}

#[test]
fn berserk_interleaved_calm_active_inactive_nonzero_and_middle_insert() {
    use crate::sim::combat::BerserkState;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(5));
    assert_eq!(store.berserk(1), BerserkState::CALM);
    assert_eq!(store.berserk(5), BerserkState::CALM);
    assert_eq!(
        store.berserk(42),
        BerserkState::CALM,
        "absent reads as CALM"
    );
    assert!(!store.berserk_is_active(1));
    assert!(!store.berserk_is_active(42));
    assert!(!store.set_berserk_for_test(42, BerserkState::for_test(true, 1)));

    assert!(store.set_berserk_for_test(1, BerserkState::for_test(true, 10)));
    assert!(store.set_berserk_for_test(5, BerserkState::for_test(false, -5)));
    assert_eq!(store.berserk(1), BerserkState::for_test(true, 10));
    assert!(store.berserk_is_active(1));
    assert_eq!(store.berserk(5), BerserkState::for_test(false, -5));
    assert_ne!(
        store.berserk(5),
        BerserkState::CALM,
        "inactive nonzero is not CALM"
    );
    assert!(!store.berserk_is_active(5));

    // Middle-row insert keeps the column aligned.
    store.insert(make_entity(3));
    assert!(store.set_berserk_for_test(3, BerserkState::for_test(true, 3)));
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    assert_eq!(store.berserk(1), BerserkState::for_test(true, 10));
    assert_eq!(store.berserk(3), BerserkState::for_test(true, 3));
    assert_eq!(store.berserk(5), BerserkState::for_test(false, -5));
    let slot = store.slot_of(3).unwrap();
    assert_eq!(store.berserk_at(slot), BerserkState::for_test(true, 3));
    assert!(store.berserk_is_active_at(slot));
    assert!(!store.berserk_is_active_at(store.slot_of(5).unwrap()));
    // `LiveSlot` delegates to the same column.
    let live = store.live_slot(1).unwrap();
    assert_eq!(live.id(), 3);
    assert_eq!(live.berserk(), BerserkState::for_test(true, 3));
}

#[test]
fn berserk_replace_resets_and_remove_deferred_compaction() {
    use crate::sim::combat::BerserkState;

    let mut store = EntityStore::new();
    for id in [1, 2, 3, 4] {
        store.insert(make_entity(id));
    }
    assert!(store.set_berserk_for_test(1, BerserkState::for_test(true, 10)));
    assert!(store.set_berserk_for_test(2, BerserkState::for_test(true, 20)));
    assert!(store.set_berserk_for_test(3, BerserkState::for_test(false, -7)));
    assert!(store.set_berserk_for_test(4, BerserkState::for_test(true, 40)));

    // Replacement overwrites the column wholesale.
    store.insert(make_entity(2));
    assert_eq!(
        store.berserk(2),
        BerserkState::CALM,
        "replace resets to CALM"
    );
    assert_eq!(store.berserk(1), BerserkState::for_test(true, 10));
    assert_eq!(store.berserk(3), BerserkState::for_test(false, -7));

    // Leave a hole before both a dormant timer and an active effect.
    assert!(store.apply_psychedelic(2, 7, true));
    store.set_defer_compaction(true);
    assert!(store.remove(2).is_some());
    assert_eq!(store.berserk(2), BerserkState::CALM);
    assert!(store.slot_ids().contains(&2));
    assert_eq!(store.berserk(3), BerserkState::for_test(false, -7));
    assert_eq!(store.berserk(4), BerserkState::for_test(true, 40));

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 3, 4]);
    assert_eq!(store.berserk(1), BerserkState::for_test(true, 10));
    assert_eq!(store.berserk(3), BerserkState::for_test(false, -7));
    assert_eq!(store.berserk(4), BerserkState::for_test(true, 40));

    store.insert(make_entity(2));
    assert_eq!(store.berserk(2), BerserkState::CALM);
    assert_eq!(store.berserk(3), BerserkState::for_test(false, -7));
    assert_eq!(store.berserk(4), BerserkState::for_test(true, 40));
}

#[test]
fn berserk_clone_is_independent() {
    use crate::sim::combat::BerserkState;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    assert!(store.set_berserk_for_test(1, BerserkState::for_test(true, 10)));
    let mut clone = store.clone();
    assert!(clone.set_berserk_for_test(1, BerserkState::for_test(false, -4)));
    assert_eq!(store.berserk(1), BerserkState::for_test(true, 10));
    assert_eq!(clone.berserk(1), BerserkState::for_test(false, -4));
    assert_eq!(store.berserk(2), BerserkState::CALM);
    assert_eq!(clone.berserk(2), BerserkState::CALM);
}

#[test]
fn berserk_round_trip_calm_active_inactive_nonzero_without_attachments() {
    use crate::sim::combat::BerserkState;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.insert(make_entity(3));
    // 1 stays CALM.
    assert!(store.set_berserk_for_test(2, BerserkState::for_test(true, 30)));
    assert!(store.set_berserk_for_test(3, BerserkState::for_test(false, -17)));

    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.berserk(1), BerserkState::CALM);
    assert_eq!(restored.berserk(2), BerserkState::for_test(true, 30));
    assert_eq!(restored.berserk(3), BerserkState::for_test(false, -17));
    assert_ne!(restored.berserk(3), BerserkState::CALM);
    // A berserk-only load materialises no Attachments box.
    for id in [1, 2, 3] {
        assert!(!restored.get(id).unwrap().has_attachments(), "id {id}");
        assert!(!store.get(id).unwrap().has_attachments(), "id {id}");
    }
    assert_eq!(save(&restored), bytes);
}

#[test]
fn berserk_apply_psychedelic_wakes_on_calm_write() {
    use crate::sim::combat::BerserkState;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.sleep_until(1, 50, 0);
    let hand_outs = store.hand_outs();

    // A write that leaves CALM still wakes, like the old get_mut hand-out.
    assert!(store.apply_psychedelic(1, 0, false));
    assert_eq!(store.berserk(1), BerserkState::CALM);
    assert_eq!(store.hand_outs(), hand_outs + 1);
    assert_eq!(store.sleeps_until(1), None);

    let hand_outs = store.hand_outs();
    assert!(!store.apply_psychedelic(42, 10, true), "absent id: no wake");
    assert_eq!(store.hand_outs(), hand_outs);

    assert!(store.apply_psychedelic(1, 10, true));
    assert_eq!(store.berserk(1), BerserkState::for_test(true, 10));
    assert!(store.berserk_is_active(1));
}

#[test]
fn berserk_phobos_nonpositive_write_keeps_active_flag() {
    use crate::sim::combat::BerserkState;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));

    // Inactive actor acquires a nonzero timer; `active` stays false.
    assert!(store.apply_psychedelic(1, -5, false));
    assert_eq!(store.berserk(1), BerserkState::for_test(false, -5));
    assert!(!store.berserk_is_active(1));

    // An already-active actor keeps its flag on a nonpositive write.
    assert!(store.set_berserk_for_test(2, BerserkState::for_test(true, 10)));
    assert!(store.apply_psychedelic(2, -3, false));
    assert_eq!(store.berserk(2), BerserkState::for_test(true, -3));
    assert!(store.berserk_is_active(2));
    assert!(store.apply_psychedelic(2, 0, false));
    assert_eq!(store.berserk(2), BerserkState::for_test(true, 0));
}

#[test]
fn berserk_refresh_replaces_the_timer_and_nonpositive_active_timers_expire() {
    use crate::sim::combat::BerserkState;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    assert!(store.apply_psychedelic(1, 8, true));
    assert!(store.apply_psychedelic(1, 2, true));
    assert!(!store.count_down_berserk(1));
    assert_eq!(store.berserk(1), BerserkState::for_test(true, 1));
    assert!(store.count_down_berserk(1));
    for timer in [0, -3] {
        assert!(store.apply_psychedelic(1, 8, true));
        assert!(store.apply_psychedelic(1, timer, false));
        assert!(store.count_down_berserk(1));
        assert_eq!(store.berserk(1), BerserkState::CALM);
    }
    assert!(!store.get(1).unwrap().has_attachments());
}

#[test]
fn berserk_count_down_no_wake_inactive_wake_active_and_expiry_resets() {
    use crate::sim::combat::BerserkState;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.insert(make_entity(3));

    // Inactive (including inactive-nonzero) countdown wakes nothing.
    assert!(store.set_berserk_for_test(1, BerserkState::for_test(false, -5)));
    assert!(store.set_berserk_for_test(2, BerserkState::for_test(false, 9)));
    store.sleep_until(1, 50, 0);
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();
    assert!(!store.count_down_berserk(1));
    assert!(!store.count_down_berserk(2));
    assert!(!store.count_down_berserk(42), "absent: no wake");
    assert_eq!(
        store.hand_outs(),
        hand_outs,
        "inactive countdown hands nothing out"
    );
    assert_eq!(store.sleeps_until(1), Some((50, 0)));
    assert_eq!(store.sleeps_until(2), Some((50, 0)));
    assert_eq!(
        store.berserk(1),
        BerserkState::for_test(false, -5),
        "timer untouched"
    );
    assert_eq!(
        store.berserk(2),
        BerserkState::for_test(false, 9),
        "timer untouched"
    );

    // Active countdown wakes and decrements.
    assert!(store.set_berserk_for_test(3, BerserkState::for_test(true, 3)));
    store.sleep_until(3, 50, 0);
    let hand_outs = store.hand_outs();
    assert!(!store.count_down_berserk(3));
    assert_eq!(store.hand_outs(), hand_outs + 1);
    assert_eq!(store.sleeps_until(3), None);
    assert_eq!(store.berserk(3), BerserkState::for_test(true, 2));

    // Expiry resets to CALM.
    assert!(store.set_berserk_for_test(3, BerserkState::for_test(true, 1)));
    assert!(store.count_down_berserk(3));
    assert_eq!(store.berserk(3), BerserkState::CALM);
}

fn low_bridge_tube_state_for_test(
    tube_id: u16,
    cursor: u8,
) -> crate::sim::movement::state::LowBridgeTubeMovementState {
    use crate::map::tube_facts::TubeId;
    use crate::sim::components::DriveCoord;
    crate::sim::movement::state::LowBridgeTubeMovementState::for_test(
        TubeId(tube_id),
        cursor,
        DriveCoord::cell(5, 6, 0),
    )
}

#[test]
fn low_bridge_tube_interleaved_some_and_none_and_middle_insert() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(5));
    assert!(store.low_bridge_tube_state(1).is_none());
    assert!(store.low_bridge_tube_state(5).is_none());
    assert!(store.low_bridge_tube_state(42).is_none());
    assert!(store.active_tube(1).is_none());
    assert!(store.active_tube(42).is_none());

    store.set_low_bridge_tube_state(1, Some(low_bridge_tube_state_for_test(2, 0)));
    store.set_low_bridge_tube_state(5, None);
    assert_eq!(
        store.low_bridge_tube_state(1),
        Some(low_bridge_tube_state_for_test(2, 0))
    );
    assert_eq!(
        store.active_tube(1),
        Some(low_bridge_tube_state_for_test(2, 0))
    );
    assert!(store.low_bridge_tube_state(5).is_none());

    // Middle-row insert keeps the column aligned.
    store.insert(make_entity(3));
    store.set_low_bridge_tube_state(3, Some(low_bridge_tube_state_for_test(3, 1)));
    assert_eq!(
        store.low_bridge_tube_state(1),
        Some(low_bridge_tube_state_for_test(2, 0))
    );
    assert_eq!(
        store.low_bridge_tube_state(3),
        Some(low_bridge_tube_state_for_test(3, 1))
    );
    assert!(store.low_bridge_tube_state(5).is_none());
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    let slot = store.slot_of(3).unwrap();
    assert_eq!(
        store.low_bridge_tube_state_at(slot),
        Some(low_bridge_tube_state_for_test(3, 1))
    );
    assert_eq!(
        store.active_tube_at(slot),
        Some(low_bridge_tube_state_for_test(3, 1))
    );
    assert_eq!(
        store
            .low_bridge_tube_slot_at(slot)
            .as_deref()
            .map(|state| state.cursor()),
        Some(1)
    );
    // `LiveSlot` delegates to the same column.
    let live = store.live_slot(1).unwrap();
    assert_eq!(live.id(), 3);
    assert_eq!(
        live.low_bridge_tube_state(),
        Some(low_bridge_tube_state_for_test(3, 1))
    );
}

#[test]
fn low_bridge_tube_replace_resets_and_remove_deferred_compaction() {
    let mut store = EntityStore::new();
    for id in [1, 2, 3, 4] {
        store.insert(make_entity(id));
    }
    store.set_low_bridge_tube_state(2, Some(low_bridge_tube_state_for_test(2, 0)));
    store.set_low_bridge_tube_state(4, Some(low_bridge_tube_state_for_test(4, 0)));
    assert!(store.low_bridge_tube_state(2).is_some());

    // Replacement overwrites the column wholesale.
    store.insert(make_entity(2));
    assert!(
        store.low_bridge_tube_state(2).is_none(),
        "replace resets low-bridge tube state to None"
    );

    store.set_defer_compaction(true);
    assert!(store.remove(4).is_some());
    assert!(store.low_bridge_tube_state(4).is_none());
    assert!(
        store.slot_ids().contains(&4),
        "deferred hole stays in slot_ids"
    );
    assert!(store.low_bridge_tube_state(1).is_none());
    assert!(store.low_bridge_tube_state(3).is_none());

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 2, 3]);
    assert!(store.low_bridge_tube_state(4).is_none());

    // Re-inserting a removed id starts from `None`, not the hole.
    store.insert(make_entity(4));
    assert!(store.low_bridge_tube_state(4).is_none());
}

#[test]
fn low_bridge_tube_follows_live_rows_through_holes_and_compaction() {
    let third = low_bridge_tube_state_for_test(3, 1);
    let fifth = low_bridge_tube_state_for_test(5, 2);
    let mut store = store_of([1, 2, 3, 4, 5]);
    store.set_low_bridge_tube_state(3, Some(third));
    store.set_low_bridge_tube_state(5, Some(fifth));

    store.set_defer_compaction(true);
    assert!(store.remove(2).is_some());
    assert!(store.remove(4).is_some());
    assert_eq!(
        store.low_bridge_tube_state(3),
        Some(third),
        "holes keep live rows aligned"
    );
    assert_eq!(store.low_bridge_tube_state(5), Some(fifth));

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    assert!(store.low_bridge_tube_state(1).is_none());
    assert_eq!(
        store.low_bridge_tube_state(3),
        Some(third),
        "compaction moves the column with its row"
    );
    assert_eq!(store.low_bridge_tube_state(5), Some(fifth));
}

#[test]
fn low_bridge_tube_clone_is_independent() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.set_low_bridge_tube_state(1, Some(low_bridge_tube_state_for_test(2, 0)));
    let mut clone = store.clone();
    clone.set_low_bridge_tube_state(1, Some(low_bridge_tube_state_for_test(2, 7)));
    clone.set_low_bridge_tube_state(2, Some(low_bridge_tube_state_for_test(3, 0)));
    assert_eq!(
        store.low_bridge_tube_state(1),
        Some(low_bridge_tube_state_for_test(2, 0))
    );
    assert_eq!(
        clone.low_bridge_tube_state(1),
        Some(low_bridge_tube_state_for_test(2, 7))
    );
    assert!(store.low_bridge_tube_state(2).is_none());
    assert!(clone.low_bridge_tube_state(2).is_some());
}

#[test]
fn low_bridge_tube_round_trip_some_none_and_tube_only_load_without_attachments() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.insert(make_entity(3));
    // `Some` with `cursor: 0` is a real saved state, distinct from
    // `None`; 3 stays `None`.
    store.set_low_bridge_tube_state(1, Some(low_bridge_tube_state_for_test(2, 0)));
    store.set_low_bridge_tube_state(2, Some(low_bridge_tube_state_for_test(3, 4)));

    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    for id in [1, 2, 3] {
        assert_eq!(
            restored.low_bridge_tube_state(id),
            store.low_bridge_tube_state(id)
        );
        // A tube-only load materialises no `Attachments` box.
        assert!(!restored.get(id).unwrap().has_attachments(), "id {id}");
        assert!(!store.get(id).unwrap().has_attachments(), "id {id}");
    }
    assert_eq!(save(&restored), bytes);
}

#[test]
fn low_bridge_tube_write_wakes_and_exit_no_alloc_on_absent() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.sleep_until(1, 50, 0);
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();
    let slot = store.slot_of(1).unwrap();
    // Reads never wake, allocate or touch.
    assert!(store.low_bridge_tube_state(1).is_none());
    assert!(store.active_tube(1).is_none());
    assert!(store.low_bridge_tube_state_at(slot).is_none());
    assert!(store.active_tube_at(slot).is_none());
    assert_eq!(store.hand_outs(), hand_outs, "reads hand nothing out");
    assert_eq!(store.sleeps_until(1), Some((50, 0)), "reads never wake");

    // Clearing an already-`None` row wakes nothing.
    store.set_low_bridge_tube_state(1, None);
    assert_eq!(
        store.hand_outs(),
        hand_outs,
        "exit on an unwritten row hands nothing out"
    );
    assert_eq!(
        store.sleeps_until(1),
        Some((50, 0)),
        "exit on an unwritten row wakes nothing"
    );

    // Installing `Some` wakes unconditionally.
    store.set_low_bridge_tube_state(1, Some(low_bridge_tube_state_for_test(2, 0)));
    assert_eq!(store.hand_outs(), hand_outs + 1, "write wakes");
    assert!(store.sleeps_until(1).is_none());

    // Clearing a `Some` row wakes.
    store.set_low_bridge_tube_state(1, None);
    assert_eq!(
        store.hand_outs(),
        hand_outs + 2,
        "clearing a stored row wakes"
    );
    assert!(store.low_bridge_tube_state(1).is_none());

    // Absent ids are no-ops either way.
    store.set_low_bridge_tube_state(42, None);
    store.set_low_bridge_tube_state(42, Some(low_bridge_tube_state_for_test(2, 0)));
    assert_eq!(store.hand_outs(), hand_outs + 2, "absent ids do nothing");
    assert!(!store.contains(42));
}

#[test]
fn low_bridge_tube_some_vs_none_distinction_and_gated_vs_raw() {
    use crate::map::tube_facts::TubeId;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::state::LowBridgeTubeMovementState;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    // Raw presence, not the signed-byte gate: `TubeId(128)` is stored
    // but not active.
    store.set_low_bridge_tube_state(1, Some(low_bridge_tube_state_for_test(128, 0)));
    assert_eq!(
        store.low_bridge_tube_state(1),
        Some(low_bridge_tube_state_for_test(128, 0))
    );
    assert!(
        store.active_tube(1).is_none(),
        "128 exceeds the signed-byte gate"
    );
    let slot = store.slot_of(1).unwrap();
    assert!(store.active_tube_at(slot).is_none());
    store.set_low_bridge_tube_state(1, Some(low_bridge_tube_state_for_test(127, 0)));
    assert_eq!(
        store.active_tube(1),
        Some(low_bridge_tube_state_for_test(127, 0))
    );

    // The `Option` discriminant is saved: `Some` (even `cursor: 0`)
    // differs from `None` on the wire, as the hash fold requires.
    let some_bytes = save(&store);
    store.set_low_bridge_tube_state(1, None);
    assert_ne!(save(&store), some_bytes, "`None` vs `Some` must differ");
    // `entered()` yields `None` only on the `u8::MAX` byte.
    assert!(
        LowBridgeTubeMovementState::entered(TubeId(u16::from(u8::MAX)), DriveCoord::cell(5, 6, 0),)
            .is_none()
    );
}

fn kratos_aircraft_attitude_for_test(
    pitch: f32,
    target: f32,
    location: [i32; 3],
    type_ref: u32,
) -> crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude {
    crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude::from_radians(
        pitch, target, location, type_ref,
    )
}

#[test]
fn kratos_aircraft_attitude_interleaved_some_and_none_and_middle_insert() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(5));
    assert!(store.kratos_aircraft_attitude(1).is_none());
    assert!(store.kratos_aircraft_attitude(5).is_none());
    assert!(store.kratos_aircraft_attitude(42).is_none());
    assert_eq!(store.kratos_aircraft_pitch(1), 0.0);
    assert_eq!(store.kratos_aircraft_pitch(42), 0.0);

    store.set_kratos_aircraft_attitude(
        1,
        kratos_aircraft_attitude_for_test(-0.2, -0.3, [1, 2, 3], 4),
    );
    assert_eq!(
        store.kratos_aircraft_attitude(1),
        Some(kratos_aircraft_attitude_for_test(-0.2, -0.3, [1, 2, 3], 4))
    );
    assert_eq!(store.kratos_aircraft_pitch(1), -0.2);
    assert!(store.kratos_aircraft_attitude(5).is_none());

    // Middle-row insert keeps the column aligned.
    store.insert(make_entity(3));
    store
        .set_kratos_aircraft_attitude(3, kratos_aircraft_attitude_for_test(0.1, 0.2, [4, 5, 6], 7));
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    let slot = store.slot_of(3).unwrap();
    assert_eq!(
        store.kratos_aircraft_attitude_at(slot),
        Some(kratos_aircraft_attitude_for_test(0.1, 0.2, [4, 5, 6], 7))
    );
    assert_eq!(store.kratos_aircraft_pitch_at(slot), 0.1);
    assert_eq!(
        store
            .kratos_aircraft_attitude_slot_at(slot)
            .as_deref()
            .map(|state| state.pitch_radians()),
        Some(0.1)
    );
    // `LiveSlot` delegates to the same column.
    let live = store.live_slot(1).unwrap();
    assert_eq!(live.id(), 3);
    assert_eq!(
        live.kratos_aircraft_attitude(),
        Some(kratos_aircraft_attitude_for_test(0.1, 0.2, [4, 5, 6], 7))
    );
}

#[test]
fn repeated_kratos_attitude_updates_reuse_the_allocation() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    let first = kratos_aircraft_attitude_for_test(-0.2, -0.3, [1, 2, 3], 4);
    let second = kratos_aircraft_attitude_for_test(0.1, 0.2, [4, 5, 6], 7);
    store.set_kratos_aircraft_attitude(1, first);
    let slot = store.slot_of(1).unwrap();
    let at = |store: &EntityStore| {
        store
            .kratos_aircraft_attitude_slot_at(slot)
            .as_deref()
            .unwrap() as *const _
    };
    let before = at(&store);
    store.set_kratos_aircraft_attitude(1, second);
    assert_eq!(
        at(&store),
        before,
        "a pitched aircraft must not allocate every tick"
    );
    assert_eq!(store.kratos_aircraft_attitude(1), Some(second));
}

#[test]
fn kratos_aircraft_attitude_replace_resets_and_remove_deferred_compaction() {
    let mut store = EntityStore::new();
    for id in [1, 2, 3, 4] {
        store.insert(make_entity(id));
    }
    store.set_kratos_aircraft_attitude(
        2,
        kratos_aircraft_attitude_for_test(-0.2, -0.3, [1, 2, 3], 4),
    );
    store
        .set_kratos_aircraft_attitude(4, kratos_aircraft_attitude_for_test(0.4, 0.5, [4, 5, 6], 7));
    assert!(store.kratos_aircraft_attitude(2).is_some());

    // Replacement overwrites the column wholesale.
    store.insert(make_entity(2));
    assert!(
        store.kratos_aircraft_attitude(2).is_none(),
        "replace resets kratos aircraft attitude to None"
    );

    store.set_defer_compaction(true);
    assert!(store.remove(4).is_some());
    assert!(store.kratos_aircraft_attitude(4).is_none());
    assert!(
        store.slot_ids().contains(&4),
        "deferred hole stays in slot_ids"
    );

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 2, 3]);

    // Re-inserting a removed id starts from `None`, not the hole.
    store.insert(make_entity(4));
    assert!(store.kratos_aircraft_attitude(4).is_none());
}

#[test]
fn kratos_aircraft_attitude_follows_live_rows_through_holes_and_compaction() {
    let third = kratos_aircraft_attitude_for_test(0.1, 0.2, [4, 5, 6], 7);
    let fifth = kratos_aircraft_attitude_for_test(-0.3, -0.4, [7, 8, 9], 9);
    let mut store = store_of([1, 2, 3, 4, 5]);
    store.set_kratos_aircraft_attitude(3, third);
    store.set_kratos_aircraft_attitude(5, fifth);

    store.set_defer_compaction(true);
    assert!(store.remove(2).is_some());
    assert!(store.remove(4).is_some());
    assert_eq!(
        store.kratos_aircraft_attitude(3),
        Some(third),
        "holes keep live rows aligned"
    );
    assert_eq!(store.kratos_aircraft_attitude(5), Some(fifth));

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    assert!(store.kratos_aircraft_attitude(1).is_none());
    assert_eq!(
        store.kratos_aircraft_attitude(3),
        Some(third),
        "compaction moves the column with its row"
    );
    assert_eq!(store.kratos_aircraft_attitude(5), Some(fifth));
}

#[test]
fn kratos_aircraft_attitude_clone_is_independent() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.set_kratos_aircraft_attitude(
        1,
        kratos_aircraft_attitude_for_test(-0.2, -0.3, [1, 2, 3], 4),
    );
    let mut clone = store.clone();
    clone.set_kratos_aircraft_attitude(
        1,
        kratos_aircraft_attitude_for_test(-0.2, -0.3, [1, 2, 3], 8),
    );
    clone
        .set_kratos_aircraft_attitude(2, kratos_aircraft_attitude_for_test(0.1, 0.2, [4, 5, 6], 7));
    assert_eq!(
        store.kratos_aircraft_attitude(1),
        Some(kratos_aircraft_attitude_for_test(-0.2, -0.3, [1, 2, 3], 4))
    );
    assert_eq!(
        clone.kratos_aircraft_attitude(1),
        Some(kratos_aircraft_attitude_for_test(-0.2, -0.3, [1, 2, 3], 8))
    );
    assert!(store.kratos_aircraft_attitude(2).is_none());
    assert!(clone.kratos_aircraft_attitude(2).is_some());
}

#[test]
fn kratos_aircraft_attitude_round_trip_some_none_and_default_without_attachments() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.insert(make_entity(3));
    // `Some` with level pitch and target is a real saved state,
    // distinct from `None`; 3 stays `None`.
    store.set_kratos_aircraft_attitude(
        1,
        kratos_aircraft_attitude_for_test(0.25, -0.5, [11, 22, 33], 4),
    );
    store.set_kratos_aircraft_attitude(
        2,
        crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude::default(),
    );

    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    for id in [1, 2, 3] {
        assert_eq!(
            restored.kratos_aircraft_attitude(id),
            store.kratos_aircraft_attitude(id)
        );
        // A kratos-only load materialises no `Attachments` box.
        assert!(!restored.get(id).unwrap().has_attachments(), "id {id}");
        assert!(!store.get(id).unwrap().has_attachments(), "id {id}");
    }
    assert_eq!(save(&restored), bytes);
}

#[test]
fn kratos_aircraft_attitude_writes_wake_ungated_and_reads_do_not() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.sleep_until(1, 50, 0);
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();
    let slot = store.slot_of(1).unwrap();
    // Reads never wake, allocate or touch.
    assert!(store.kratos_aircraft_attitude(1).is_none());
    assert_eq!(store.kratos_aircraft_pitch(1), 0.0);
    assert!(store.kratos_aircraft_attitude_at(slot).is_none());
    assert_eq!(store.kratos_aircraft_pitch_at(slot), 0.0);
    assert_eq!(store.hand_outs(), hand_outs, "reads hand nothing out");
    assert_eq!(store.sleeps_until(1), Some((50, 0)), "reads never wake");

    // Clearing an already-`None` row wakes anyway: both writers are
    // ungated, like the old `get_mut` hand-out.
    store.clear_kratos_aircraft_attitude(1);
    assert_eq!(
        store.hand_outs(),
        hand_outs + 1,
        "clear on unwritten row wakes"
    );
    assert!(store.sleeps_until(1).is_none());

    store.sleep_until(1, 50, 0);
    let hand_outs = store.hand_outs();
    // Installing `Some` wakes unconditionally.
    store.set_kratos_aircraft_attitude(
        1,
        kratos_aircraft_attitude_for_test(-0.2, -0.3, [1, 2, 3], 4),
    );
    assert_eq!(store.hand_outs(), hand_outs + 1, "write wakes");
    assert!(store.sleeps_until(1).is_none());

    // Clearing a `Some` row wakes exactly once.
    store.clear_kratos_aircraft_attitude(1);
    assert_eq!(
        store.hand_outs(),
        hand_outs + 2,
        "clearing a stored row wakes"
    );
    assert!(store.kratos_aircraft_attitude(1).is_none());

    // Absent ids are no-ops either way.
    store.set_kratos_aircraft_attitude(
        42,
        kratos_aircraft_attitude_for_test(-0.2, -0.3, [1, 2, 3], 4),
    );
    store.clear_kratos_aircraft_attitude(42);
    assert_eq!(store.hand_outs(), hand_outs + 2, "absent ids do nothing");
    assert!(!store.contains(42));
}

fn invulnerability_for_test(
    start: i32,
    duration: i32,
    kind: crate::sim::superweapon::invulnerability_state::InvulnKind,
) -> crate::sim::superweapon::invulnerability_state::InvulnerabilityState {
    crate::sim::superweapon::invulnerability_state::InvulnerabilityState::new(
        crate::sim::timer::CdTimer::started(start, duration),
        kind,
    )
}

#[test]
fn invulnerability_interleaved_some_and_none_and_middle_insert() {
    use crate::sim::superweapon::invulnerability_state::InvulnKind;
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(5));
    assert!(store.invulnerability(1).is_none());
    assert!(store.invulnerability(5).is_none());
    assert!(store.invulnerability(42).is_none());

    let first = invulnerability_for_test(10, 100, InvulnKind::IronCurtain);
    store.set_invulnerability(1, Some(first));
    assert_eq!(store.invulnerability(1), Some(first));
    assert!(store.invulnerability(5).is_none());

    // Middle-row insert keeps the column aligned.
    store.insert(make_entity(3));
    let third = invulnerability_for_test(20, 200, InvulnKind::ForceShield);
    store.set_invulnerability(3, Some(third));
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    let slot = store.slot_of(3).unwrap();
    assert_eq!(store.invulnerability_at(slot), Some(third));
    assert_eq!(
        store.invulnerability_slot_at(slot).as_ref(),
        Some(&third)
    );
    assert_eq!(store.invulnerability(1), Some(first));
    assert!(store.invulnerability(5).is_none());
}

#[test]
fn invulnerability_replace_resets_and_remove_deferred_compaction() {
    use crate::sim::superweapon::invulnerability_state::InvulnKind;
    let mut store = EntityStore::new();
    for id in [1, 2, 3, 4] {
        store.insert(make_entity(id));
    }
    store.set_invulnerability(2, Some(invulnerability_for_test(10, 100, InvulnKind::IronCurtain)));
    store.set_invulnerability(4, Some(invulnerability_for_test(20, 200, InvulnKind::ForceShield)));
    assert!(store.invulnerability(2).is_some());

    // Replacement overwrites the column wholesale.
    store.insert(make_entity(2));
    assert!(
        store.invulnerability(2).is_none(),
        "replace resets invulnerability to None"
    );

    store.set_defer_compaction(true);
    assert!(store.remove(4).is_some());
    assert!(store.invulnerability(4).is_none());
    assert!(store.slot_ids().contains(&4), "deferred hole stays in slot_ids");

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 2, 3]);

    // Re-inserting a removed id starts from `None`, not the hole.
    store.insert(make_entity(4));
    assert!(store.invulnerability(4).is_none());
}

#[test]
fn invulnerability_clone_is_independent() {
    use crate::sim::superweapon::invulnerability_state::InvulnKind;
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.set_invulnerability(1, Some(invulnerability_for_test(10, 100, InvulnKind::IronCurtain)));
    let mut clone = store.clone();
    store.set_invulnerability(1, Some(invulnerability_for_test(20, 200, InvulnKind::ForceShield)));
    assert_eq!(
        clone.invulnerability(1),
        Some(invulnerability_for_test(10, 100, InvulnKind::IronCurtain))
    );
    assert!(clone.invulnerability(2).is_none());
    assert_eq!(
        store.invulnerability(1),
        Some(invulnerability_for_test(20, 200, InvulnKind::ForceShield))
    );
}

#[test]
fn invulnerability_round_trip_some_none_and_default_without_attachments() {
    use crate::sim::superweapon::invulnerability_state::InvulnKind;
    let mut store = EntityStore::new();
    for id in [1, 2, 3] {
        store.insert(make_entity(id));
    }
    store.set_invulnerability(1, Some(invulnerability_for_test(10, 100, InvulnKind::IronCurtain)));
    store.set_invulnerability(2, Some(invulnerability_for_test(20, 200, InvulnKind::ForceShield)));
    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    for id in [1, 2, 3] {
        assert_eq!(
            restored.invulnerability(id),
            store.invulnerability(id)
        );
        // An invulnerability-only load materialises no `Attachments` box.
        assert!(!restored.get(id).unwrap().has_attachments(), "id {id}");
        assert!(!store.get(id).unwrap().has_attachments(), "id {id}");
    }
    assert_eq!(save(&restored), bytes);
}

#[test]
fn invulnerability_writes_wake_ungated_and_reads_do_not() {
    use crate::sim::superweapon::invulnerability_state::InvulnKind;
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.sleep_until(1, 50, 0);
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();
    let slot = store.slot_of(1).unwrap();
    // Reads never wake, allocate or touch.
    assert!(store.invulnerability(1).is_none());
    assert!(store.invulnerability_at(slot).is_none());
    assert_eq!(store.hand_outs(), hand_outs, "reads hand nothing out");
    assert_eq!(store.sleeps_until(1), Some((50, 0)), "reads never wake");

    // Setting `None` on an already-`None` row wakes anyway.
    store.set_invulnerability(1, None);
    assert_eq!(store.hand_outs(), hand_outs + 1, "write wakes");
    assert!(store.sleeps_until(1).is_none());

    // The peek-gated tint step hands out only a curtain that updates.
    let frame = 10;
    let state = invulnerability_for_test(frame, 100, InvulnKind::IronCurtain);
    assert!(store.invulnerability_mut_if(1, frame).is_none());
    assert_eq!(store.hand_outs(), hand_outs + 1, "peek-gated miss wakes nothing");
    store.set_invulnerability(1, Some(state));
    let hand_outs = store.hand_outs();
    assert!(store.invulnerability_mut_if(1, frame).is_some());
    assert_eq!(store.hand_outs(), hand_outs + 1, "admitted tint step wakes once");

    // Absent ids are no-ops.
    store.set_invulnerability(42, Some(state));
    assert!(!store.contains(42));
}

#[test]
fn parasite_insert_defaults_unlinked_and_middle_insert() {
    use crate::sim::combat::parasite_state::FootParasite;
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(5));
    assert!(store.parasite(1).is_unlinked());
    assert!(store.parasite(5).is_unlinked());
    assert!(store.parasite(42).is_unlinked());
    assert_eq!(store.parasite(42).eater(), None);
    assert!(store.parasite(42).class().is_none());

    store
        .parasite_mut(1)
        .unwrap()
        .set_eater_for_test(Some(9));
    assert_eq!(store.parasite(1).eater(), Some(9));

    // Middle-row insert keeps the column aligned.
    store.insert(make_entity(3));
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    assert_eq!(store.parasite(1).eater(), Some(9));
    assert!(store.parasite(3).is_unlinked());
    let slot = store.slot_of(3).unwrap();
    assert_eq!(store.parasite_at(slot).eater(), None);
    // `LiveSlot` delegates to the same column.
    let live = store.live_slot(1).unwrap();
    assert_eq!(live.id(), 3);
    assert!(live.parasite().is_unlinked());
    assert_eq!(FootParasite::UNLINKED.eater(), None);
}

#[test]
fn parasite_replace_resets_and_remove_deferred_compaction() {
    let mut store = store_of([1, 2, 3, 4]);
    store.parasite_mut(3).unwrap().set_eater_for_test(Some(9));
    assert_eq!(store.parasite(3).eater(), Some(9));

    // Replacement overwrites the column wholesale.
    store.insert(make_entity(3));
    assert!(store.parasite(3).is_unlinked(), "replace resets to UNLINKED");

    store.set_defer_compaction(true);
    assert!(store.remove(2).is_some());
    assert!(store.parasite(2).is_unlinked(), "absent reads as UNLINKED");
    assert!(store.slot_ids().contains(&2), "deferred hole stays in slot_ids");

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 3, 4]);

    // Re-inserting a removed id starts from UNLINKED, not the hole.
    store.insert(make_entity(2));
    assert!(store.parasite(2).is_unlinked());
}

#[test]
fn parasite_clone_is_independent() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.parasite_mut(1).unwrap().set_eater_for_test(Some(9));
    let mut clone = store.clone();
    clone.parasite_mut(1).unwrap().set_eater_for_test(Some(7));
    clone.parasite_mut(2).unwrap().set_eater_for_test(Some(8));
    assert_eq!(store.parasite(1).eater(), Some(9));
    assert_eq!(clone.parasite(1).eater(), Some(7));
    assert!(store.parasite(2).is_unlinked());
    assert_eq!(clone.parasite(2).eater(), Some(8));
}

#[test]
fn parasite_round_trip_and_load_without_attachments() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.insert(make_entity(3));
    store.parasite_mut(1).unwrap().set_eater_for_test(Some(9));
    store.parasite_mut(2).unwrap().allocate_class(0);
    assert!(store.parasite(2).class().is_some());

    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    for id in [1, 2, 3] {
        assert_eq!(
            restored.parasite(id).eater(),
            store.parasite(id).eater(),
            "id {id}"
        );
        assert_eq!(
            restored.parasite(id).class().is_some(),
            store.parasite(id).class().is_some(),
            "id {id}"
        );
        // A parasite-only load materialises no `Attachments` box.
        assert!(!restored.get(id).unwrap().has_attachments(), "id {id}");
    }
    assert_eq!(save(&restored), bytes);
}

#[test]
fn parasite_allocate_class_via_insert_with_hot_and_voxel_recoil() {
    let mut parasite = crate::sim::combat::parasite_state::FootParasite::UNLINKED;
    parasite.allocate_class(0);
    parasite.set_eater_for_test(Some(9));
    let mut store = EntityStore::new();
    store.insert_with_hot_and_voxel_recoil(
        make_entity(7),
        HotRow::constructed(0, 100),
        None,
        None,
        parasite,
    );
    assert!(store.parasite(7).class().is_some());
    assert_eq!(store.parasite(7).eater(), Some(9));
}

#[test]
fn parasite_writes_wake_ungated_and_reads_do_not() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.sleep_until(1, 50, 0);
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();
    let slot = store.slot_of(1).unwrap();
    // Reads never wake, allocate or touch.
    assert!(store.parasite(1).is_unlinked());
    assert_eq!(store.parasite(42).eater(), None);
    assert_eq!(store.parasite_at(slot).eater(), None);
    assert_eq!(store.hand_outs(), hand_outs, "reads hand nothing out");
    assert_eq!(store.sleeps_until(1), Some((50, 0)), "reads never wake");

    // `parasite_mut` wakes unconditionally.
    store.parasite_mut(1).unwrap().set_eater_for_test(Some(9));
    assert_eq!(store.hand_outs(), hand_outs + 1, "write wakes");
    assert!(store.sleeps_until(1).is_none());

    // The stored peeks wake first too, even when they answer `None`.
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();
    assert!(store.parasite_if_stored_mut(2).is_none(), "UNLINKED is not stored");
    assert_eq!(store.hand_outs(), hand_outs + 1, "stored peek wakes first");
    assert!(store.sleeps_until(2).is_none());
    assert!(store.parasite_class_mut(2).is_none(), "no class yet");
    assert_eq!(store.hand_outs(), hand_outs + 2, "class peek wakes first");

    // Absent ids are no-ops.
    assert!(store.parasite_mut(42).is_none());
    assert!(store.parasite_if_stored_mut(42).is_none());
    assert!(store.parasite_class_mut(42).is_none());
    assert_eq!(store.hand_outs(), hand_outs + 2, "absent ids do nothing");
    assert!(!store.contains(42));
}

#[test]
fn parasite_begin_grapple_registers_held_anim_and_unlinked_answers_none() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.parasite_mut(1).unwrap().allocate_class(0);
    assert_eq!(store.begin_parasite_grapple(1, Some(77)), Some(()));
    assert_eq!(
        store
            .parasite(1)
            .class()
            .unwrap()
            .grapple_anim(),
        Some(77)
    );
    assert_eq!(store.take_anim_holders(77), vec![1]);

    // An `UNLINKED` row answers `None` after the wake, registering nothing.
    assert_eq!(store.begin_parasite_grapple(2, Some(88)), None);
    assert!(store.take_anim_holders(88).is_empty());
}

#[test]
fn nominal_survivor_insert_defaults_clear_and_middle_insert() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(5));
    assert!(!store.nominal_survivor(1));
    assert!(!store.nominal_survivor(5));
    assert!(!store.nominal_survivor(42));

    store.set_nominal_survivor_for_test(1, true);
    assert!(store.nominal_survivor(1));

    // Middle-row insert keeps the column aligned.
    store.insert(make_entity(3));
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    assert!(store.nominal_survivor(1));
    assert!(!store.nominal_survivor(3));
    let slot = store.slot_of(3).unwrap();
    assert!(!store.nominal_survivor_at(slot));
    // `LiveSlot` delegates to the same column.
    let live = store.live_slot(1).unwrap();
    assert_eq!(live.id(), 3);
    assert!(!live.nominal_survivor());
}

#[test]
fn nominal_survivor_replace_resets_and_remove_deferred_compaction() {
    let mut store = store_of([1, 2, 3, 4]);
    store.set_nominal_survivor_for_test(3, true);
    assert!(store.nominal_survivor(3));

    // Replacement overwrites the column wholesale.
    store.insert(make_entity(3));
    assert!(!store.nominal_survivor(3), "replace resets to clear");

    store.set_nominal_survivor_for_test(2, true);
    store.set_defer_compaction(true);
    assert!(store.remove(2).is_some());
    assert!(!store.nominal_survivor(2), "absent reads as clear");
    assert!(store.slot_ids().contains(&2), "deferred hole stays in slot_ids");

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 3, 4]);

    // Re-inserting a removed id starts clear, not from the hole.
    store.insert(make_entity(2));
    assert!(!store.nominal_survivor(2));
}

#[test]
fn nominal_survivor_clone_is_independent() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.set_nominal_survivor_for_test(1, true);
    let mut clone = store.clone();
    clone.set_nominal_survivor_for_test(1, false);
    clone.set_nominal_survivor_for_test(2, true);
    assert!(store.nominal_survivor(1));
    assert!(!store.nominal_survivor(2));
    assert!(!clone.nominal_survivor(1));
    assert!(clone.nominal_survivor(2));
}

#[test]
fn nominal_survivor_round_trip_and_load_without_attachments() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.insert(make_entity(3));
    store.set_nominal_survivor_for_test(1, true);
    store.set_nominal_survivor_for_test(3, true);

    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    for (id, expected) in [(1, true), (2, false), (3, true)] {
        assert_eq!(restored.nominal_survivor(id), expected, "id {id}");
        // A nominal-survivor-only load materialises no `Attachments` box.
        assert!(!restored.get(id).unwrap().has_attachments(), "id {id}");
    }
    assert_eq!(save(&restored), bytes);
}

#[test]
fn nominal_survivor_writer_wakes_ungated_and_reads_do_not() {
    let mut store = EntityStore::new();
    store.insert(GameEntity::test_default_of_category(
        1,
        "GI",
        "Americans",
        10,
        10,
        EntityCategory::Infantry,
    ));
    store.insert(make_entity(2));
    store.sleep_until(1, 50, 0);
    let hand_outs = store.hand_outs();
    let slot = store.slot_of(1).unwrap();
    // Reads never wake, allocate or touch.
    assert!(!store.nominal_survivor(1));
    assert!(!store.nominal_survivor(42));
    assert!(!store.nominal_survivor_at(slot));
    assert_eq!(store.hand_outs(), hand_outs, "reads hand nothing out");
    assert_eq!(store.sleeps_until(1), Some((50, 0)), "reads never wake");

    // The writer wakes unconditionally, even when marking again.
    assert!(store.mark_nominal_survivor(1));
    assert_eq!(store.hand_outs(), hand_outs + 1, "write wakes");
    assert!(store.sleeps_until(1).is_none());
    assert!(store.nominal_survivor(1));
    store.sleep_until(1, 50, 0);
    assert!(store.mark_nominal_survivor(1));
    assert_eq!(store.hand_outs(), hand_outs + 2, "re-marking wakes too");
    assert!(store.sleeps_until(1).is_none());

    // Absent ids are no-ops.
    assert!(!store.mark_nominal_survivor(42));
    assert_eq!(store.hand_outs(), hand_outs + 2, "absent ids do nothing");
    assert!(!store.contains(42));
}

#[test]
fn gattling_interleaved_stored_and_absent_and_middle_insert() {
    use crate::sim::combat::gattling_state::GattlingState;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(5));
    assert_eq!(store.gattling(1), &GattlingState::default());
    assert!(!store.gattling_is_stored(1));
    assert_eq!(store.gattling(42), &GattlingState::default());
    assert!(!store.gattling_is_stored(42));

    store.set_gattling(1, GattlingState::from_fields(2, 50, false));
    assert!(store.gattling_is_stored(1));
    assert_eq!(
        (store.gattling(1).stage(), store.gattling(1).value()),
        (2, 50)
    );
    // Storing the default frees storage.
    store.set_gattling(5, GattlingState::default());
    assert!(!store.gattling_is_stored(5));

    // Middle-row insert keeps the column aligned.
    store.insert(make_entity(3));
    store.set_gattling(3, GattlingState::from_fields(1, 10, true));
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    assert_eq!(
        (store.gattling(1).stage(), store.gattling(1).value()),
        (2, 50)
    );
    assert_eq!(
        (store.gattling(3).stage(), store.gattling(3).value()),
        (1, 10)
    );
    assert!(store.gattling(3).report_latched());
    assert_eq!(store.gattling(5), &GattlingState::default());
    let slot = store.slot_of(3).unwrap();
    assert_eq!(store.gattling_at(slot), store.gattling(3));

    // A materialising hand-out stores even a default value.
    store.gattling_mut(5).unwrap().set_stage(1);
    assert!(store.gattling_is_stored(5));
    assert_eq!(store.gattling(5).stage(), 1);
}

#[test]
fn gattling_replace_resets_and_remove_deferred_compaction() {
    use crate::sim::combat::gattling_state::GattlingState;

    let mut store = EntityStore::new();
    for id in [1, 2, 3, 4] {
        store.insert(make_entity(id));
    }
    store.set_gattling(2, GattlingState::from_fields(1, 20, false));
    store.set_gattling(4, GattlingState::from_fields(2, 40, true));

    // Replacement overwrites the column wholesale.
    store.insert(make_entity(2));
    assert_eq!(store.gattling(2), &GattlingState::default());
    assert!(!store.gattling_is_stored(2));
    assert_eq!(
        (store.gattling(4).stage(), store.gattling(4).value()),
        (2, 40)
    );

    store.set_defer_compaction(true);
    assert!(store.remove(4).is_some());
    assert_eq!(store.gattling(4), &GattlingState::default());
    assert!(!store.gattling_is_stored(4), "hole reset before compaction");
    assert!(
        store.slot_ids().contains(&4),
        "deferred hole stays in slot_ids"
    );

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 2, 3]);
    assert_eq!(store.gattling(4), &GattlingState::default());

    // Re-inserting a removed id starts from the default, not the hole.
    store.insert(make_entity(4));
    assert_eq!(store.gattling(4), &GattlingState::default());
    assert!(!store.gattling_is_stored(4));
}

#[test]
fn gattling_clone_is_independent() {
    use crate::sim::combat::gattling_state::GattlingState;

    let mut store = store_of([1, 2]);
    store.set_gattling(1, GattlingState::from_fields(2, 50, true));
    let mut clone = store.clone();
    clone.set_gattling(1, GattlingState::from_fields(0, 0, false));
    clone.set_gattling(2, GattlingState::from_fields(1, 10, false));
    assert_eq!(
        (store.gattling(1).stage(), store.gattling(1).value()),
        (2, 50)
    );
    assert!(store.gattling(1).report_latched());
    assert_eq!(clone.gattling(1), &GattlingState::default());
    assert!(!clone.gattling_is_stored(1));
    assert_eq!(
        (clone.gattling(2).stage(), clone.gattling(2).value()),
        (1, 10)
    );
}

#[test]
fn gattling_round_trips_stage_and_value_and_clears_latch_without_attachments() {
    use crate::sim::combat::gattling_state::GattlingState;

    let mut store = store_of([1, 2, 3]);
    store.set_gattling(2, GattlingState::from_fields(1, 321, true));
    store.set_gattling(3, GattlingState::from_fields(2, 50, false));
    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(
        (restored.gattling(2).stage(), restored.gattling(2).value()),
        (1, 321)
    );
    assert!(
        !restored.gattling(2).report_latched(),
        "serde skip clears the latch"
    );
    assert!(restored.gattling_is_stored(2));
    assert_eq!(
        (restored.gattling(3).stage(), restored.gattling(3).value()),
        (2, 50)
    );
    assert_eq!(restored.gattling(1), &GattlingState::default());
    assert!(!restored.gattling_is_stored(1));
    for id in [1, 2, 3] {
        assert!(!restored.get(id).unwrap().has_attachments(), "id {id}");
    }
    assert_eq!(save(&restored), bytes);
}

#[test]
fn gattling_set_wakes_on_nondefault_and_stored_mut_and_clears_on_absent_do_not() {
    use crate::sim::combat::gattling_state::GattlingState;

    let mut store = store_of([1, 2]);
    store.sleep_until(1, 50, 0);
    store.set_gattling(1, GattlingState::from_fields(1, 10, false));
    assert!(store.sleeps_until(1).is_none(), "set_gattling wakes");
    assert!(store.gattling_is_stored(1));

    let mut store = store_of([1, 2]);
    store.sleep_until(1, 50, 0);
    let hand_outs = store.hand_outs();
    assert!(store.gattling_stored_mut(1).is_none());
    assert!(store.gattling_mut(42).is_none());
    store.clear_gattling_stage(1);
    store.clear_gattling_stage_value(1);
    store.clear_gattling_stage(42);
    store.clear_gattling_stage_value(42);
    let _ = store.gattling(1);
    let _ = store.gattling_is_stored(1);
    assert_eq!(
        store.hand_outs(),
        hand_outs,
        "stored-only and absent ops hand nothing out"
    );
    assert_eq!(
        store.sleeps_until(1),
        Some((50, 0)),
        "no wake on absent rows"
    );
    assert!(!store.gattling_is_stored(1), "no allocation on absent rows");
    assert!(!store.contains(42));

    // A stored hand-out wakes and retains storage even at the default.
    store.set_gattling(1, GattlingState::from_fields(1, 10, false));
    store.sleep_until(1, 50, 0);
    let state = store.gattling_stored_mut(1).expect("stored row hands out");
    state.set_value(0);
    state.set_stage(0);
    assert!(store.sleeps_until(1).is_none(), "stored hand-out wakes");
    assert!(
        store.gattling_is_stored(1),
        "in-place edit retains storage at default"
    );
    assert_eq!(store.gattling(1), &GattlingState::default());
}

#[test]
fn gattling_clears_keep_latch_and_stage_clear_keeps_value() {
    use crate::sim::combat::gattling_state::GattlingState;

    let mut store = store_of([1, 2]);
    store.set_gattling(1, GattlingState::from_fields(2, 50, true));
    store.clear_gattling_stage(1);
    assert_eq!(
        (store.gattling(1).stage(), store.gattling(1).value()),
        (0, 50)
    );
    assert!(
        store.gattling(1).report_latched(),
        "stage clear leaves the latch"
    );
    assert!(store.gattling_is_stored(1));

    store.set_gattling(1, GattlingState::from_fields(2, 50, true));
    store.clear_gattling_stage_value(1);
    assert_eq!(store.gattling(1), &GattlingState::from_fields(0, 0, true));
    assert!(
        store.gattling(1).report_latched(),
        "stage+value clear leaves the latch"
    );
    assert!(store.gattling_is_stored(1));

    store.clear_gattling_stage(42);
    store.clear_gattling_stage_value(42);
    assert!(!store.contains(42));
    assert!(!store.gattling_is_stored(2));
}

#[test]
fn gattling_resume_rearms_latch_from_unwritten_and_default_but_stored_rows() {
    use crate::sim::combat::gattling_state::GattlingState;

    let mut store = store_of([1, 2, 3]);
    // Unwritten row: the latch makes the value non-default, so it stores.
    store.resume_gattling_report_loop(1);
    assert!(store.gattling_is_stored(1));
    assert_eq!(
        (store.gattling(1).stage(), store.gattling(1).value()),
        (0, 0)
    );
    assert!(store.gattling(1).report_latched());

    // A stored default (materialised by a hand-out) re-arms in place.
    store.gattling_mut(2).unwrap();
    assert!(store.gattling_is_stored(2));
    assert_eq!(store.gattling(2), &GattlingState::default());
    store.resume_gattling_report_loop(2);
    assert!(store.gattling(2).report_latched());
    assert!(store.gattling_is_stored(2));

    // Stage and value are kept when re-arming a latched row.
    store.set_gattling(3, GattlingState::from_fields(1, 321, false));
    store.resume_gattling_report_loop(3);
    assert_eq!(
        (store.gattling(3).stage(), store.gattling(3).value()),
        (1, 321)
    );
    assert!(store.gattling(3).report_latched());

    store.resume_gattling_report_loop(42);
    assert!(!store.contains(42));
}

#[test]
fn gattling_idle_decay_drops_stage_and_reports_positive_value() {
    use crate::rules::gattling_type::GattlingStages;
    use crate::sim::combat::gattling_state::GattlingState;

    let table =
        GattlingStages::from_fields(3, [50, 100, 150, 0, 0, 0], [50, 100, 150, 0, 0, 0], 10, 5);
    let mut store = store_of([1, 2, 3]);
    store.set_gattling(1, GattlingState::from_fields(1, 52, true));
    assert!(
        store.idle_decay_gattling(1, &table, false),
        "47 > 0 after decay"
    );
    assert_eq!(
        (store.gattling(1).stage(), store.gattling(1).value()),
        (0, 47)
    );
    assert!(store.gattling(1).report_latched(), "decay leaves the latch");

    store.set_gattling(2, GattlingState::from_fields(0, 3, false));
    assert!(
        !store.idle_decay_gattling(2, &table, false),
        "decays to zero"
    );
    assert_eq!(store.gattling(2), &GattlingState::default());
    assert!(
        store.gattling_is_stored(2),
        "stored row keeps storage at default"
    );

    assert!(
        !store.idle_decay_gattling(3, &table, false),
        "unwritten row is at zero"
    );
    assert!(
        !store.gattling_is_stored(3),
        "unwritten row allocates nothing"
    );
    assert!(!store.idle_decay_gattling(42, &table, false));
    assert!(!store.contains(42));
}

/// A `FlightAttitude` pitched to `angle`: `approach(0, 100, angle)`
/// caps the computed pitch at `angle`, so the row holds exactly it.
fn flight_attitude_at_pitch(angle: &str) -> crate::sim::movement::fly_height::FlightAttitude {
    use crate::sim::movement::fly_height::FlightAttitude;
    use crate::util::fixed_math::SimFixed;
    let mut attitude = FlightAttitude::LEVEL;
    attitude.approach(0, 100, SimFixed::lit(angle));
    attitude
}

#[test]
fn flight_attitude_interleaved_level_and_pitched_and_middle_insert() {
    use crate::sim::movement::fly_height::FlightAttitude;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(5));
    assert_eq!(store.flight_attitude(1), FlightAttitude::LEVEL);
    assert_eq!(store.flight_attitude(5), FlightAttitude::LEVEL);
    assert_eq!(store.flight_attitude(42), FlightAttitude::LEVEL, "absent reads as LEVEL");
    assert!(store.flight_attitude(1).is_level());
    assert!(!store.flight_attitude(1).blocks_landing());
    assert!(!store.set_flight_attitude_for_test(42, FlightAttitude::LEVEL));

    assert!(store.set_flight_attitude_for_test(1, flight_attitude_at_pitch("0.5")));
    assert!(store.set_flight_attitude_for_test(5, flight_attitude_at_pitch("0.1")));
    assert_eq!(store.flight_attitude(1), flight_attitude_at_pitch("0.5"));
    assert!(store.flight_attitude(1).blocks_landing());
    assert_eq!(store.flight_attitude(5), flight_attitude_at_pitch("0.1"));

    // Middle-row insert keeps the column aligned.
    store.insert(make_entity(3));
    assert_eq!(store.flight_attitude(3), FlightAttitude::LEVEL);
    assert!(store.set_flight_attitude_for_test(3, flight_attitude_at_pitch("0.25")));
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    assert_eq!(store.flight_attitude(1), flight_attitude_at_pitch("0.5"));
    assert_eq!(store.flight_attitude(3), flight_attitude_at_pitch("0.25"));
    assert_eq!(store.flight_attitude(5), flight_attitude_at_pitch("0.1"));
    let slot = store.slot_of(3).unwrap();
    assert_eq!(store.flight_attitude_at(slot), flight_attitude_at_pitch("0.25"));
    // `LiveSlot` delegates to the same column.
    let live = store.live_slot(1).unwrap();
    assert_eq!(live.id(), 3);
    assert_eq!(live.flight_attitude(), flight_attitude_at_pitch("0.25"));
}

#[test]
fn flight_attitude_replace_resets_and_remove_deferred_compaction() {
    use crate::sim::movement::fly_height::FlightAttitude;

    let mut store = EntityStore::new();
    for id in [1, 2, 3, 4] {
        store.insert(make_entity(id));
    }
    assert!(store.set_flight_attitude_for_test(2, flight_attitude_at_pitch("0.5")));
    assert!(store.set_flight_attitude_for_test(4, flight_attitude_at_pitch("0.25")));
    assert!(store.flight_attitude(2).blocks_landing());

    // Replacement overwrites the column wholesale.
    store.insert(make_entity(2));
    assert_eq!(store.flight_attitude(2), FlightAttitude::LEVEL, "replace resets to LEVEL");
    assert_eq!(store.flight_attitude(4), flight_attitude_at_pitch("0.25"));

    store.set_defer_compaction(true);
    assert!(store.remove(4).is_some());
    assert_eq!(store.flight_attitude(4), FlightAttitude::LEVEL, "hole reads as LEVEL");
    assert!(store.slot_ids().contains(&4), "deferred hole stays in slot_ids");
    assert_eq!(store.flight_attitude(1), FlightAttitude::LEVEL);
    assert_eq!(store.flight_attitude(3), FlightAttitude::LEVEL);

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 2, 3]);
    assert_eq!(store.flight_attitude(4), FlightAttitude::LEVEL);

    // Re-inserting a removed id starts from `LEVEL`, not the hole.
    store.insert(make_entity(4));
    assert_eq!(store.flight_attitude(4), FlightAttitude::LEVEL);
}

#[test]
fn flight_attitude_follows_live_rows_through_holes_and_compaction() {
    use crate::sim::movement::fly_height::FlightAttitude;

    let mut store = store_of([1, 2, 3, 4, 5]);
    assert!(store.set_flight_attitude_for_test(3, flight_attitude_at_pitch("0.5")));
    assert!(store.set_flight_attitude_for_test(5, flight_attitude_at_pitch("0.25")));

    store.set_defer_compaction(true);
    assert!(store.remove(2).is_some());
    assert!(store.remove(4).is_some());
    assert_eq!(store.flight_attitude(3), flight_attitude_at_pitch("0.5"), "holes keep live rows aligned");
    assert_eq!(store.flight_attitude(5), flight_attitude_at_pitch("0.25"));

    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 3, 5]);
    assert_eq!(store.flight_attitude(1), FlightAttitude::LEVEL);
    assert_eq!(store.flight_attitude(3), flight_attitude_at_pitch("0.5"), "compaction moves the column with its row");
    assert_eq!(store.flight_attitude(5), flight_attitude_at_pitch("0.25"));
}

#[test]
fn flight_attitude_clone_is_independent() {
    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    assert!(store.set_flight_attitude_for_test(1, flight_attitude_at_pitch("0.5")));
    let mut clone = store.clone();
    assert!(clone.set_flight_attitude_for_test(1, flight_attitude_at_pitch("0.25")));
    assert_eq!(store.flight_attitude(1), flight_attitude_at_pitch("0.5"));
    assert_eq!(clone.flight_attitude(1), flight_attitude_at_pitch("0.25"));
    assert!(store.flight_attitude(2).is_level());
    assert!(clone.flight_attitude(2).is_level());
}

#[test]
fn flight_attitude_round_trip_level_and_pitched_without_attachments() {
    use crate::sim::movement::fly_height::FlightAttitude;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.insert(make_entity(3));
    // 1 stays LEVEL.
    assert!(store.set_flight_attitude_for_test(2, flight_attitude_at_pitch("0.5")));
    assert!(store.set_flight_attitude_for_test(3, flight_attitude_at_pitch("0.1")));

    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.flight_attitude(1), FlightAttitude::LEVEL);
    assert_eq!(restored.flight_attitude(2), flight_attitude_at_pitch("0.5"));
    assert_eq!(restored.flight_attitude(3), flight_attitude_at_pitch("0.1"));
    assert!(restored.flight_attitude(2).blocks_landing());
    // A flight-attitude-only load materialises no Attachments box.
    for id in [1, 2, 3] {
        assert!(!restored.get(id).unwrap().has_attachments(), "id {id}");
        assert!(!store.get(id).unwrap().has_attachments(), "id {id}");
    }
    assert_eq!(save(&restored), bytes, "decode re-serialises byte-identically");
}

#[test]
fn flight_attitude_approach_wakes_on_no_op_and_applies_pitch() {
    use crate::sim::movement::fly_height::FlightAttitude;
    use crate::util::fixed_math::SimFixed;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    store.sleep_until(1, 50, 0);
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();

    // Reads wake nothing.
    let _ = store.flight_attitude(1);
    let _ = store.flight_attitude_at(store.slot_of(1).unwrap());
    assert_eq!(store.hand_outs(), hand_outs, "reads hand nothing out");
    assert_eq!(store.sleeps_until(1), Some((50, 0)));

    // A no-op approach (distance >= slowdown) still wakes, like the old
    // `hot_slot_mut` hand-out, and leaves the pitch unchanged.
    assert!(store.approach_flight_attitude(1, 100, 100, SimFixed::lit("0.5")));
    assert_eq!(store.flight_attitude(1), FlightAttitude::LEVEL);
    assert_eq!(store.hand_outs(), hand_outs + 1);
    assert_eq!(store.sleeps_until(1), None);

    // slowdown <= 0 wakes too.
    assert!(store.approach_flight_attitude(2, 0, 0, SimFixed::lit("0.5")));
    assert_eq!(store.flight_attitude(2), FlightAttitude::LEVEL);
    assert_eq!(store.sleeps_until(2), None);

    // Absent id: no wake.
    let hand_outs = store.hand_outs();
    assert!(!store.approach_flight_attitude(42, 0, 100, SimFixed::lit("0.5")));
    assert_eq!(store.hand_outs(), hand_outs);

    // A real approach pitches the row and allocates no Attachments.
    assert!(store.approach_flight_attitude(1, 0, 100, SimFixed::lit("0.5")));
    assert_eq!(store.flight_attitude(1), flight_attitude_at_pitch("0.5"));
    assert!(!store.get(1).unwrap().has_attachments());
}

#[test]
fn flight_attitude_settle_wakes_at_level_and_decrements_pitch() {
    use crate::sim::movement::fly_height::FlightAttitude;

    let mut store = EntityStore::new();
    store.insert(make_entity(1));
    store.insert(make_entity(2));
    assert!(store.set_flight_attitude_for_test(1, flight_attitude_at_pitch("0.5")));
    store.sleep_until(1, 50, 0);
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();

    // Settle at LEVEL wakes (the old `get_mut` ran before the
    // `if_stored` check) and changes nothing.
    assert!(store.settle_flight_attitude(2));
    assert_eq!(store.flight_attitude(2), FlightAttitude::LEVEL);
    assert_eq!(store.hand_outs(), hand_outs + 1);
    assert_eq!(store.sleeps_until(2), None);

    // Absent id: no wake.
    let hand_outs = store.hand_outs();
    assert!(!store.settle_flight_attitude(42));
    assert_eq!(store.hand_outs(), hand_outs);

    // A pitched row settles by one 0.02 step, still without Attachments.
    assert!(store.settle_flight_attitude(1));
    assert!(store.flight_attitude(1).blocks_landing());
    assert_ne!(store.flight_attitude(1), flight_attitude_at_pitch("0.5"));
    // A row pitched to exactly one settle step floors at LEVEL.
    let mut small = flight_attitude_at_pitch("0.02");
    small.settle();
    assert_eq!(small, FlightAttitude::LEVEL, "settle floors at zero");
    assert!(!store.get(1).unwrap().has_attachments());
}

/// Phobos `0x412B40` reads each bucket of the square once, clamped to the
/// 20 x 20 grid; the original's runs skip (3, 1) and its like.
#[test]
fn phobos_air_query_reads_the_whole_square_once() {
    use crate::sim::occupancy_buckets::{
        air_spatial_query_bucket_order, phobos_air_query_bucket_order,
    };
    // An extent of 10 makes a bucket one cell wide.
    let square: Vec<u16> = phobos_air_query_bucket_order((5, 5), 3, 10, 10).collect();
    let expected: Vec<u16> = (2..=8)
        .flat_map(|row| (2..=8).map(move |column| row * 20 + column))
        .collect();
    assert_eq!(square, expected);
    let stock: Vec<u16> = air_spatial_query_bucket_order(5, 5, 3, 10, 10).collect();
    assert!(!stock.contains(&(6 * 20 + 8)));
    assert!(square.contains(&(6 * 20 + 8)));
    let near_origin: Vec<u16> = phobos_air_query_bucket_order((-1, 0), 0, 10, 10).collect();
    assert_eq!(near_origin, [0, 20]);
    let far_corner: Vec<u16> = phobos_air_query_bucket_order((19, 19), 1, 21, 21).collect();
    assert_eq!(far_corner, [378, 379, 398, 399]);
}

fn rare_links_super_for_test() -> crate::sim::hunter_seeker_state::AttachedSuper {
    crate::sim::hunter_seeker_state::AttachedSuper {
        owner: crate::sim::intern::test_intern("Americans"),
        sw_type: crate::sim::intern::test_intern("AMRADR"),
    }
}

#[test]
fn rare_links_insert_reads_default_and_replace_resets_and_remove_deferred_compaction() {
    let mut store = store_of([1, 2, 3, 4]);
    assert!(!store.rare_links_is_stored(1));
    assert_eq!(store.rare_links(1).behind_anim, None);
    assert_eq!(store.rare_links(42).behind_anim, None);
    assert!(!store.rare_links_is_stored(42));

    store.set_ares_super_weapon(2, rare_links_super_for_test());
    store.retain_behind_anim(4, 777);
    assert!(store.rare_links_is_stored(2));
    assert_eq!(store.rare_links(2).ares_super_weapon, Some(rare_links_super_for_test()));
    assert_eq!(store.rare_links(4).behind_anim, Some(777));
    let slot = store.slot_of(4).unwrap();
    assert_eq!(store.rare_links_at(slot).behind_anim, Some(777));
    assert_eq!(store.live_slot(3).unwrap().rare_links().behind_anim, Some(777));

    // Replacement overwrites the column wholesale.
    store.insert(make_entity(2));
    assert!(!store.rare_links_is_stored(2));
    assert_eq!(store.rare_links(4).behind_anim, Some(777));

    store.set_defer_compaction(true);
    assert!(store.remove(4).is_some());
    assert_eq!(store.rare_links(4).behind_anim, None);
    assert!(!store.rare_links_is_stored(4), "hole reset before compaction");
    store.set_defer_compaction(false);
    store.compact();
    assert_eq!(store.slot_ids(), [1, 2, 3]);
    store.insert(make_entity(4));
    assert!(!store.rare_links_is_stored(4));
}

#[test]
fn a_survivor_keeps_its_curtain_and_links_across_a_middle_hole() {
    use crate::sim::superweapon::invulnerability_state::InvulnKind;

    let mut store = store_of([1, 2, 3, 4]);
    let shield = invulnerability_for_test(20, 200, InvulnKind::ForceShield);
    let weapon = rare_links_super_for_test();
    store.set_invulnerability(3, Some(shield));
    store.attach_ares_super_target(3, weapon, Some((7, 8)));
    store.retain_behind_anim(3, 777);
    store.set_defer_compaction(true);
    assert!(store.remove(2).is_some());
    store.set_defer_compaction(false);
    store.compact();

    assert_eq!(store.slot_ids(), [1, 3, 4]);
    let survivor = store.live_slot(1).unwrap();
    assert_eq!(survivor.invulnerability(), Some(shield));
    assert_eq!(survivor.rare_links().behind_anim, Some(777));
    assert_eq!(store.invulnerability(4), None);
    assert!(!store.rare_links_is_stored(4));

    // The animation callback must only clear the matching indicator.
    let (actor, links) = store.get_mut_with_rare_links(3).unwrap();
    actor.attached_anim_expired(778, links);
    assert_eq!(links.behind_anim, Some(777));
    actor.attached_anim_expired(777, links);
    assert_eq!(links.behind_anim, None);
    assert_eq!(links.ares_super_weapon, Some(weapon));
    assert_eq!(links.ares_super_target, Some((7, 8)));
    assert_eq!(store.invulnerability(3), Some(shield));
}

#[test]
fn rare_links_writes_wake_and_take_and_expire_peek_after_wake() {
    let mut store = store_of([1, 2]);
    store.sleep_until(1, 50, 0);
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();
    // Reads never wake.
    let _ = store.rare_links(1);
    let _ = store.rare_links_is_stored(1);
    assert_eq!(store.hand_outs(), hand_outs);
    assert_eq!(store.sleeps_until(1), Some((50, 0)));

    // Unconditional writers wake, even on an unwritten row.
    store.retain_behind_anim(1, 777);
    assert_eq!(store.hand_outs(), hand_outs + 1);
    assert!(store.sleeps_until(1).is_none());

    // `take_behind_anim` on an unwritten row wakes then no-ops.
    store.sleep_until(2, 50, 0);
    let hand_outs = store.hand_outs();
    assert_eq!(store.take_behind_anim(2), None);
    assert_eq!(store.hand_outs(), hand_outs + 1);
    assert!(store.sleeps_until(2).is_none());

    // Taking the last field frees storage.
    assert_eq!(store.take_behind_anim(1), Some(777));
    assert!(!store.rare_links_is_stored(1));

    // `expire_behind_anim` with a non-matching anim writes nothing.
    store.retain_behind_anim(1, 888);
    assert!(store.rare_links_is_stored(1));
    store.expire_behind_anim(1, 777);
    assert_eq!(store.rare_links(1).behind_anim, Some(888));
    assert!(store.rare_links_is_stored(1));
    store.expire_behind_anim(1, 888);
    assert_eq!(store.rare_links(1).behind_anim, None);
    assert!(!store.rare_links_is_stored(1), "clearing the last field frees the row");

    // Absent ids are no-ops.
    let hand_outs = store.hand_outs();
    store.set_ares_super_weapon(42, rare_links_super_for_test());
    store.attach_ares_super_target(42, rare_links_super_for_test(), Some((1, 2)));
    store.retain_behind_anim(42, 1);
    assert_eq!(store.take_behind_anim(42), None);
    store.expire_behind_anim(42, 1);
    assert_eq!(store.hand_outs(), hand_outs);
    assert!(!store.contains(42));
}

#[test]
fn rare_links_each_field_and_all_three_round_trip_without_attachments() {
    let cases: [(&str, fn(&mut EntityStore)); 3] = [
        ("ares weapon", |store| {
            store.set_ares_super_weapon(1, rare_links_super_for_test());
        }),
        ("ares target", |store| {
            store.attach_ares_super_target(1, rare_links_super_for_test(), Some((3, 4)));
        }),
        ("behind anim", |store| store.retain_behind_anim(1, 777)),
    ];
    for (name, write) in cases {
        let mut store = store_of([1, 2]);
        write(&mut store);
        let bytes = save(&store);
        let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored.rare_links(1), store.rare_links(1), "{name}");
        assert!(
            !restored.get(1).unwrap().has_attachments(),
            "{name}: a rare-links-only load installs no Attachments"
        );
        assert_eq!(save(&restored), bytes, "{name}");
    }

    // All three together, plus a second row with a target only.
    let mut store = store_of([1, 2]);
    store.attach_ares_super_target(1, rare_links_super_for_test(), Some((3, 4)));
    store.retain_behind_anim(1, 777);
    store.attach_ares_super_target(2, rare_links_super_for_test(), None);
    let bytes = save(&store);
    let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.rare_links(1), store.rare_links(1));
    assert_eq!(restored.rare_links(2), store.rare_links(2));
    assert_eq!(restored.rare_links(2).ares_super_target, None);
    assert!(restored.rare_links_is_stored(2));
    assert_eq!(save(&restored), bytes);
}

#[test]
fn rare_links_validate_ares_compatibility_rejects_rare_only_loads() {
    let mut store = store_of([1, 2]);
    assert!(store.validate_ares_compatibility(false).is_ok());
    assert!(store.validate_ares_compatibility(true).is_ok());

    // A delivery base override, kept on the actor (Structure only).
    let mut store = EntityStore::new();
    store.insert(GameEntity::test_default_of_category(
        1,
        "YARD",
        "Americans",
        20,
        20,
        crate::map::entities::EntityCategory::Structure,
    ));
    store
        .get_mut_for_test(1)
        .unwrap()
        .set_unit_delivery_base_normal(false);
    assert_eq!(
        store.validate_ares_compatibility(false),
        Err("delivery base overrides require a game Ares plays in")
    );
    assert!(store.validate_ares_compatibility(true).is_ok());

    let mut store = store_of([1]);
    store.attach_ares_super_target(1, rare_links_super_for_test(), Some((3, 4)));
    assert_eq!(
        store.validate_ares_compatibility(false),
        Err("attached superweapons require a game Ares plays in")
    );
    assert!(store.validate_ares_compatibility(true).is_ok());
}
