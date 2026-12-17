//! Techno's paired candidates/scores (+458/+440) and fired history (+470).
//! Native709550 selects without RNG;707BCE..707CA4 removes first occurrences.
//! Shared scoring, class target assignment and pointer broadcast remain with
//! their existing owners. Native executable controls: distributed_fire.json.

use std::hash::{Hash, Hasher};

use super::GameEntity;
use crate::sim::combat::TargetKind;

pub(crate) use vera20k_sim_world::sim::game_entity::distributed_fire_state::DistributedFireCandidate;
pub(super) use vera20k_sim_world::sim::game_entity::distributed_fire_state::DistributedFireState;

impl GameEntity {
    pub(crate) fn distributed_fire_candidates(&self) -> &[DistributedFireCandidate] {
        &self.seldom.distributed_fire.candidates()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn distributed_fire_history(&self) -> &[Option<TargetKind>] {
        &self.seldom.distributed_fire.history()
    }

    /// GreatestThreat6F8F80..6F8FA5 replaces only candidates/scores, never history.
    pub(crate) fn replace_distributed_fire_candidates(
        &mut self,
        candidates: Vec<DistributedFireCandidate>,
    ) {
        let _ = self.note_names();
        self.seldom.distributed_fire.replace_candidates(candidates);
    }

    pub(crate) fn select_distributed_fire_target(&mut self) -> Option<Option<TargetKind>> {
        self.seldom.distributed_fire.select()
    }

    /// FireAt6FF872..6FF8EB appends its argument before the class null setter.
    pub(crate) fn remember_distributed_fire_target(&mut self, target: TargetKind) {
        let _ = self.note_names();
        self.seldom.distributed_fire.remember(target);
    }

    /// Outside PointerExpired's control/sensor gate, after the Techno forwards.
    pub(crate) fn distributed_fire_pointer_expired(&mut self, expired: u64) {
        self.seldom
            .distributed_fire
            .pointer_expired(Some(TargetKind::Entity(expired)));
    }

    pub(crate) fn distributed_fire_references(&self) -> impl Iterator<Item = u64> + '_ {
        self.seldom
            .distributed_fire
            .candidates()
            .iter()
            .map(|entry| entry.target)
            .chain(self.seldom.distributed_fire.history().iter().copied())
            .filter_map(|target| match target {
                Some(TargetKind::Entity(id)) => Some(id),
                _ => None,
            })
    }

    /// Successful Unit74451C/Aircraft41B4DC/Infantry521A0C/Building453ECF
    /// Load calls NoInit -> Techno6F43AB..6F4410, constructing empty vectors.
    /// Raw saved vector headers have no element swizzles. Clear BEFORE strong
    /// reference restoration; mechanical serde/Clone does not call this.
    pub(crate) fn clear_distributed_fire_after_load(&mut self) {
        self.seldom.distributed_fire = crate::util::sparse::Sparse::default();
    }

    /// Native CRC70C51A..70C599 includes paired order/scores and fired history.
    pub(crate) fn hash_distributed_fire(&self, hasher: &mut impl Hasher) {
        // Preserve existing idle streams; nonempty runtime state is independent.
        if !self.seldom.distributed_fire.candidates().is_empty()
            || !self.seldom.distributed_fire.history().is_empty()
        {
            0x0070_9550u32.hash(hasher);
            self.seldom.distributed_fire.candidates().hash(hasher);
            self.seldom.distributed_fire.history().hash(hasher);
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use serde_json::Value;

    fn target(value: &Value) -> Option<TargetKind> {
        let id = value.as_u64().unwrap();
        (id != 0).then_some(TargetKind::Entity(id))
    }

    #[test]
    fn sparse_distributed_fire_avoids_default_storage_and_roundtrips() {
        let mut state = crate::util::sparse::Sparse::<DistributedFireState>::default();
        assert!(!state.is_stored());
        let bytes = crate::util::save_codec::serialize(&state).unwrap();
        assert_eq!(
            bytes,
            crate::util::save_codec::serialize(&DistributedFireState::default()).unwrap()
        );

        state
            .candidates_mut_for_test()
            .push(DistributedFireCandidate {
                target: Some(TargetKind::Entity(7)),
                score: 3,
            });
        state
            .history_mut_for_test()
            .push(Some(TargetKind::Entity(7)));
        assert!(state.is_stored());
        let bytes = crate::util::save_codec::serialize(&state).unwrap();
        let loaded: crate::util::sparse::Sparse<DistributedFireState> =
            crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(loaded.is_stored());
        assert_eq!(*loaded, *state);
    }

    /// Full original selector plus bounded expiry tail. The six artificial
    /// allocator/setter-memory mutations exercise supplied harness callbacks,
    /// not gameplay allocators or the real class setter, and are excluded.
    #[test]
    fn distributed_fire_selection_and_first_expiry_match_native() {
        let corpus: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/distributed_fire.json",
        ))
        .unwrap();
        let mut counts = [0, 0, 0];
        for row in corpus["rows"].as_array().unwrap() {
            let name = row["input"]["name"].as_str().unwrap();
            if name.starts_with("setter_mutation_") || name.starts_with("allocation_") {
                counts[2] += 1;
                continue;
            }
            let before = &row["before"];
            let mut state = DistributedFireState::from_raw_for_test(
                before["candidates"]["values"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .zip(before["scores"]["values"].as_array().unwrap())
                    .map(|(id, score)| DistributedFireCandidate {
                        target: target(id),
                        score: score.as_i64().unwrap() as i32,
                    })
                    .collect(),
                before["history"]["values"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(target)
                    .collect(),
            );
            let mut current = target(&before["current_target"]);
            match row["input"]["entry"].as_str().unwrap() {
                "select" => {
                    counts[0] += 1;
                    let assignment = state.select();
                    let events: Vec<_> = row["events"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|event| event["name"] == "assign_target")
                        .collect();
                    assert_eq!(assignment.is_some(), !events.is_empty(), "{name}");
                    if let Some(assigned) = assignment {
                        assert_eq!(assigned, target(&events[0]["args"][0]), "{name}");
                        current = assigned;
                    }
                }
                "expiry" => {
                    counts[1] += 1;
                    state.pointer_expired(target(&row["input"]["expired"]));
                }
                other => panic!("unexpected entry {other}"),
            }
            let after = &row["after"];
            let expected: Vec<_> = after["candidates"]["values"]
                .as_array()
                .unwrap()
                .iter()
                .zip(after["scores"]["values"].as_array().unwrap())
                .map(|(id, score)| DistributedFireCandidate {
                    target: target(id),
                    score: score.as_i64().unwrap() as i32,
                })
                .collect();
            assert_eq!(*state.candidates(), expected, "{name}");
            assert_eq!(
                *state.history(),
                after["history"]["values"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(target)
                    .collect::<Vec<_>>(),
                "{name}"
            );
            assert_eq!(current, target(&after["current_target"]), "{name}");
        }
        assert_eq!(counts, [120, 25, 6]);
    }
}
