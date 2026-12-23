//! State that `game_entity::distributed_fire` owns.

use crate::sim::combat::TargetKind;
use std::collections::HashSet;
use std::hash::Hash;

/// One accepted EvaluateCandidate result, before GreatestThreat's best keep.
/// The optional identity preserves native NULL controls; actual scanners
/// append represented entities and FireAt can remember a Cell target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DistributedFireCandidate {
    pub target: Option<TargetKind>,
    pub score: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DistributedFireState {
    candidates: Vec<DistributedFireCandidate>,
    history: Vec<Option<TargetKind>>,
}

impl crate::util::sparse::SparseDefault for DistributedFireState {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<DistributedFireState> =
            std::sync::LazyLock::new(DistributedFireState::default);
        &DEFAULT
    }
}

impl DistributedFireState {
    /// GreatestThreat replaces the candidates and scores, never the history.
    pub fn replace_candidates(&mut self, candidates: Vec<DistributedFireCandidate>) {
        self.candidates = candidates;
    }

    /// FireAt appends its target to the history.
    pub fn remember(&mut self, target: TargetKind) {
        self.history.push(Some(target));
    }

    /// `history`.
    pub fn history(&self) -> &Vec<Option<TargetKind>> {
        &self.history
    }

    /// `candidates`.
    pub fn candidates(&self) -> &Vec<DistributedFireCandidate> {
        &self.candidates
    }

    ///709550: empty means NO setter call; a nonempty list whose usable scores
    /// are <=0 calls AssignTarget(NULL). First equal scores retain their order.
    pub fn select(&mut self) -> Option<Option<TargetKind>> {
        if self.candidates.is_empty() {
            self.history.clear();
            return None;
        }
        // Only membership is read from these temporary sets, never iteration:
        // hash seeding therefore cannot change the ordered native decisions.
        let current: HashSet<_> = self.candidates.iter().map(|entry| entry.target).collect();
        self.history.retain(|target| current.contains(target));
        let visited: HashSet<_> = self.history.iter().copied().collect();
        let unused = self
            .candidates
            .iter()
            .any(|entry| !visited.contains(&entry.target));
        if !unused {
            self.history.clear();
        }
        let mut best = None;
        let mut best_score = 0;
        for entry in &self.candidates {
            if (!unused || !visited.contains(&entry.target)) && entry.score > best_score {
                best = entry.target;
                best_score = entry.score;
            }
        }
        Some(best)
    }

    pub fn pointer_expired(&mut self, expired: Option<TargetKind>) {
        if let Some(index) = self
            .candidates
            .iter()
            .position(|entry| entry.target == expired)
        {
            self.candidates.remove(index);
        }
        if let Some(index) = self.history.iter().position(|target| *target == expired) {
            self.history.remove(index);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl DistributedFireState {
    /// A fixture's handle on the candidates.
    pub fn candidates_mut_for_test(&mut self) -> &mut Vec<DistributedFireCandidate> {
        &mut self.candidates
    }

    /// A fixture's handle on the history.
    pub fn history_mut_for_test(&mut self) -> &mut Vec<Option<TargetKind>> {
        &mut self.history
    }
}

#[cfg(any(test, feature = "test-support"))]
impl DistributedFireState {
    /// A fixture's state with its candidates and history.
    pub fn from_raw_for_test(
        candidates: Vec<DistributedFireCandidate>,
        history: Vec<Option<TargetKind>>,
    ) -> Self {
        Self {
            candidates,
            history,
        }
    }
}
