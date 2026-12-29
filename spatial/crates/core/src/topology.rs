//! Deterministic dynamic ownership merge/split policy for coherent spatial groups.
//!
//! This module is a pure policy/state machine. It does not move native entity
//! stores, publish a frame, execute receivers, grant access to native data or
//! claim that an owner transfer has happened. `TopologyLease` is policy
//! bookkeeping only; a runtime must still perform and validate the real
//! ownership transfer before publishing a new epoch.
//!
//! Inputs are hard dependency edges (from the receiver/access/recursive graph)
//! and soft observed affinity edges:
//!
//! - Hard edges merge their endpoint groups immediately at the next safe
//!   completed-frame fence; they never wait for the soft sampling interval.
//! - Soft edges are sampled every `sample_interval` frames (default 8) and are
//!   retained for `edge_hold` frames after their last observation (default 24).
//! - A split requires a completed-frame fence with no outstanding policy lease,
//!   no merge at that fence, an elapsed `split_cooldown_frames`, an active
//!   dependency graph whose connected components prove the separation, and a
//!   bounded `max_splits_per_fence` budget.
//!
//! Group roots are the minimum tile key in each group. Groups are coherent
//! dependency cohorts, not claims of physical adjacency: a coherent group may
//! span disconnected tiles and the continuous map is never partitioned into
//! fake regions. All maps/sets are ordered `BTreeMap`/`BTreeSet` structures and
//! the component + union-find passes are linear in tiles and edges apart from
//! ordered-map logarithmic factors, never O(N^2) all-pairs expansion.

use std::collections::{BTreeMap, BTreeSet};

/// Default soft-edge sampling cadence in committed frames.
pub const DEFAULT_SAMPLE_INTERVAL: u64 = 8;
/// Default soft-edge retention after its last observation, in committed frames.
pub const DEFAULT_EDGE_HOLD: u64 = 24;
/// Default minimum committed-frame distance between topology changes and a split.
pub const DEFAULT_SPLIT_COOLDOWN_FRAMES: u64 = 24;
/// Default maximum number of additional groups a single fence may create by splitting.
pub const DEFAULT_MAX_SPLITS_PER_FENCE: usize = 4;
/// Hard upper bound accepted for `TopologyConfig::max_splits_per_fence`.
pub const MAX_SPLITS_PER_FENCE: usize = 16;

/// Monotonic, checked ownership topology epoch.
///
/// `UNPUBLISHED` (0) is the initial state before the first fence. The first
/// publication is epoch 1 and every subsequent publication that changes the
/// ownership partition advances the epoch by exactly one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct TopologyEpoch(pub u64);

impl TopologyEpoch {
    /// Epoch before any topology has been published.
    pub const UNPUBLISHED: Self = Self(0);
    /// Largest representable epoch.
    pub const MAX: Self = Self(u64::MAX);

    /// Raw epoch number.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Checked monotonic successor; rejects overflow instead of wrapping.
    pub fn checked_next(self) -> Result<Self, TopologyError> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(TopologyError::EpochOverflow)
    }
}

/// Metadata kept for a tile that participates in the ownership topology.
///
/// Empty and limbo tiles remain owned map tiles: they are never dropped from a
/// group or from a split computation. Domain-specific records (cargo/air/etc.)
/// stay owned by the runtime and are outside this policy module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TileState {
    /// Tile has ordinary live occupancy.
    Occupied,
    /// Tile currently has no live objects but still belongs to the map topology.
    Empty,
    /// Tile holds limbo/lifecycle records that must not be lost or duplicated.
    Limbo,
}

/// Fail-closed policy errors. Every error leaves policy state unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopologyError {
    /// Configuration violates a bound or ordering invariant.
    InvalidConfig,
    /// The epoch counter would overflow `u64`.
    EpochOverflow,
    /// Fence frames must advance strictly.
    FrameNotAdvanced,
    /// A lease/grant is still outstanding, so this is not a safe boundary.
    OutstandingGrants,
    /// The supplied epoch is older than the current published epoch.
    StaleEpoch,
    /// A lease no longer matches the current group ownership.
    StaleLease,
    /// Release was attempted for a lease that was never acquired.
    UnknownLease,
    /// The tile is not part of the published topology.
    UnknownTile,
    /// Outstanding grant bookkeeping would overflow.
    GrantOverflow,
}

/// Hysteresis, cooldown and split-budget configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopologyConfig {
    /// Frames between soft-edge samples; must be non-zero.
    pub sample_interval: u64,
    /// Frames a soft edge is retained after its last observation; must be >= `sample_interval`.
    pub edge_hold: u64,
    /// Minimum committed frames since the last topology change before a split; must be non-zero.
    pub split_cooldown_frames: u64,
    /// Maximum additional groups created by splitting per fence; must be <= `MAX_SPLITS_PER_FENCE`.
    /// Zero disables splits while still allowing hard/soft merges.
    pub max_splits_per_fence: usize,
}

impl Default for TopologyConfig {
    fn default() -> Self {
        Self {
            sample_interval: DEFAULT_SAMPLE_INTERVAL,
            edge_hold: DEFAULT_EDGE_HOLD,
            split_cooldown_frames: DEFAULT_SPLIT_COOLDOWN_FRAMES,
            max_splits_per_fence: DEFAULT_MAX_SPLITS_PER_FENCE,
        }
    }
}

impl TopologyConfig {
    /// Construct a configuration; call `validate` or pass it to `TopologyPolicy::new`.
    pub const fn new(
        sample_interval: u64,
        edge_hold: u64,
        split_cooldown_frames: u64,
        max_splits_per_fence: usize,
    ) -> Self {
        Self {
            sample_interval,
            edge_hold,
            split_cooldown_frames,
            max_splits_per_fence,
        }
    }

    /// Validate invariants and configured bounds.
    pub fn validate(&self) -> Result<(), TopologyError> {
        if self.sample_interval == 0
            || self.edge_hold < self.sample_interval
            || self.split_cooldown_frames == 0
            || self.max_splits_per_fence > MAX_SPLITS_PER_FENCE
        {
            Err(TopologyError::InvalidConfig)
        } else {
            Ok(())
        }
    }
}

/// One coherent ownership group snapshot, deterministically ordered by tile key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group<K> {
    /// Canonical group key: the minimum tile key in `tiles`.
    pub root: K,
    /// Sorted member tiles.
    pub tiles: Vec<K>,
}

/// Policy-only lease tying a tile and its group to an epoch.
///
/// This is not a native ownership grant or a transfer receipt; it only lets the
/// policy reject stale access after an epoch change and block unsafe fences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TopologyLease<K> {
    /// Epoch at which the lease was issued.
    pub epoch: TopologyEpoch,
    /// Group root at issue time.
    pub group: K,
    /// Leased tile.
    pub tile: K,
}

/// Result of one completed-frame fence publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FenceReport<K> {
    /// Committed frame passed to the fence.
    pub frame: u64,
    /// Epoch before this fence.
    pub previous_epoch: TopologyEpoch,
    /// Epoch after this fence (unchanged when `changed` is false).
    pub epoch: TopologyEpoch,
    /// True when the published ownership partition changed and the epoch advanced.
    pub changed: bool,
    /// Base-unit unions performed by active edges (or new tiles joining old groups).
    pub merges: usize,
    /// Number of existing groups split this fence, including partial splits under budget.
    pub split_groups: usize,
    /// Split budget consumed: number of additional groups created by splits.
    pub split_budget_used: usize,
    /// Soft edges expired at this sample fence.
    pub expired_soft_edges: usize,
    /// Soft edges still held after this fence.
    pub held_soft_edges: usize,
    /// Active hard edges reported at this fence (self-loops and duplicates dropped).
    pub active_hard_edges: usize,
    /// Deterministic published group snapshot.
    pub groups: Vec<Group<K>>,
}

/// Pure deterministic merge/split policy state over generic tile keys.
#[derive(Debug, Clone)]
pub struct TopologyPolicy<K: Ord + Copy> {
    config: TopologyConfig,
    epoch: TopologyEpoch,
    published: bool,
    frame: Option<u64>,
    last_sample: Option<u64>,
    last_transition_frame: Option<u64>,
    tiles: BTreeMap<K, TileState>,
    groups: BTreeMap<K, BTreeSet<K>>,
    tile_group: BTreeMap<K, K>,
    hard_edges: BTreeSet<(K, K)>,
    soft_edges: BTreeMap<(K, K), u64>,
    outstanding: BTreeMap<TopologyLease<K>, usize>,
    outstanding_count: usize,
}

impl<K: Ord + Copy> TopologyPolicy<K> {
    /// Create an unpublished policy with a validated configuration.
    pub fn new(config: TopologyConfig) -> Result<Self, TopologyError> {
        config.validate()?;
        Ok(Self {
            config,
            epoch: TopologyEpoch::UNPUBLISHED,
            published: false,
            frame: None,
            last_sample: None,
            last_transition_frame: None,
            tiles: BTreeMap::new(),
            groups: BTreeMap::new(),
            tile_group: BTreeMap::new(),
            hard_edges: BTreeSet::new(),
            soft_edges: BTreeMap::new(),
            outstanding: BTreeMap::new(),
            outstanding_count: 0,
        })
    }

    /// Active configuration.
    pub fn config(&self) -> TopologyConfig {
        self.config
    }

    /// Current published epoch (`UNPUBLISHED` before the first fence).
    pub fn epoch(&self) -> TopologyEpoch {
        self.epoch
    }

    /// Whether at least one fence has published a topology.
    pub fn is_published(&self) -> bool {
        self.published
    }

    /// Last committed frame accepted by `fence`.
    pub fn last_frame(&self) -> Option<u64> {
        self.frame
    }

    /// Number of outstanding policy leases.
    pub fn outstanding_grants(&self) -> usize {
        self.outstanding_count
    }

    /// Reject a stale epoch explicitly; useful when handing the topology to a runtime.
    pub fn validate_epoch(&self, epoch: TopologyEpoch) -> Result<(), TopologyError> {
        if epoch == self.epoch {
            Ok(())
        } else {
            Err(TopologyError::StaleEpoch)
        }
    }

    /// Current metadata for a registered tile.
    pub fn tile_state(&self, tile: K) -> Option<TileState> {
        self.tiles.get(&tile).copied()
    }

    /// Register a tile or update its metadata. Metadata changes do not advance
    /// the ownership epoch; new tiles are published at the next fence.
    pub fn set_tile_state(&mut self, tile: K, state: TileState) {
        self.tiles.insert(tile, state);
    }

    /// Published group root for a tile.
    pub fn group_of(&self, tile: K) -> Option<K> {
        self.tile_group.get(&tile).copied()
    }

    /// Deterministic snapshot of published groups sorted by root.
    pub fn groups(&self) -> Vec<Group<K>> {
        self.groups
            .iter()
            .map(|(&root, members)| Group {
                root,
                tiles: members.iter().copied().collect(),
            })
            .collect()
    }

    /// Active hard edges from the last fence, sorted and canonicalized.
    pub fn hard_edges(&self) -> impl Iterator<Item = (K, K)> + '_ {
        self.hard_edges.iter().copied()
    }

    /// Retained soft edges and their last-observed sample frame.
    pub fn soft_edges(&self) -> impl Iterator<Item = ((K, K), u64)> + '_ {
        self.soft_edges.iter().map(|(&edge, &frame)| (edge, frame))
    }

    /// Acquire a policy lease for a published tile. A non-zero outstanding
    /// lease count makes `fence` refuse any publication until released.
    pub fn acquire_lease(&mut self, tile: K) -> Result<TopologyLease<K>, TopologyError> {
        let Some(&group) = self.tile_group.get(&tile) else {
            return Err(TopologyError::UnknownTile);
        };
        let lease = TopologyLease {
            epoch: self.epoch,
            group,
            tile,
        };
        let next_total = self
            .outstanding_count
            .checked_add(1)
            .ok_or(TopologyError::GrantOverflow)?;
        let entry = self.outstanding.entry(lease).or_insert(0);
        let next_count = (*entry)
            .checked_add(1)
            .ok_or(TopologyError::GrantOverflow)?;
        *entry = next_count;
        self.outstanding_count = next_total;
        Ok(lease)
    }

    /// Validate a lease against the current epoch and group ownership.
    pub fn validate_lease(&self, lease: &TopologyLease<K>) -> Result<(), TopologyError> {
        if lease.epoch != self.epoch {
            return Err(TopologyError::StaleEpoch);
        }
        if self.tile_group.get(&lease.tile).copied() != Some(lease.group) {
            return Err(TopologyError::StaleLease);
        }
        Ok(())
    }

    /// Release an acquired lease. Stale or unknown leases are rejected without
    /// changing the outstanding grant count.
    pub fn release_lease(&mut self, lease: TopologyLease<K>) -> Result<(), TopologyError> {
        self.validate_lease(&lease)?;
        let Some(&count) = self.outstanding.get(&lease) else {
            return Err(TopologyError::UnknownLease);
        };
        self.outstanding_count = self
            .outstanding_count
            .checked_sub(1)
            .ok_or(TopologyError::UnknownLease)?;
        if count == 1 {
            self.outstanding.remove(&lease);
        } else {
            self.outstanding.insert(lease, count - 1);
        }
        Ok(())
    }

    /// Publish one completed-frame fence.
    ///
    /// The caller must invoke this only at a completed-frame fence, with the
    /// hard dependency edges and soft observed affinity edges for that frame.
    /// `hard_edges` are authoritative for the frame and merge immediately;
    /// `soft_edges` are considered only on soft sample fences. The method
    /// refuses to mutate state on any error (stale/non-advancing frame,
    /// outstanding lease, epoch overflow), so a failed fence publishes nothing.
    pub fn fence(
        &mut self,
        frame: u64,
        hard_edges: impl IntoIterator<Item = (K, K)>,
        soft_edges: impl IntoIterator<Item = (K, K)>,
    ) -> Result<FenceReport<K>, TopologyError> {
        if let Some(last) = self.frame {
            if frame <= last {
                return Err(TopologyError::FrameNotAdvanced);
            }
        }
        if self.outstanding_count != 0 || !self.outstanding.is_empty() {
            return Err(TopologyError::OutstandingGrants);
        }

        let mut incoming_hard = BTreeSet::new();
        for (a, b) in hard_edges {
            if a != b {
                incoming_hard.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
        let mut incoming_soft = BTreeSet::new();
        for (a, b) in soft_edges {
            if a != b {
                incoming_soft.insert(if a < b { (a, b) } else { (b, a) });
            }
        }

        let sample_due = self
            .last_sample
            .is_none_or(|last| frame.saturating_sub(last) >= self.config.sample_interval);
        let mut next_soft = self.soft_edges.clone();
        let mut expired_soft_edges = 0usize;
        if sample_due {
            for edge in &incoming_soft {
                next_soft.insert(*edge, frame);
            }
            let before = next_soft.len();
            next_soft.retain(|_, last| {
                frame.saturating_sub(*last) < self.config.edge_hold
            });
            expired_soft_edges = before.saturating_sub(next_soft.len());
        }

        // Nodes are every registered/pending tile plus active hard/soft endpoints.
        let mut nodes: BTreeSet<K> = self.tiles.keys().copied().collect();
        for &(a, b) in &incoming_hard {
            nodes.insert(a);
            nodes.insert(b);
        }
        for &(a, b) in next_soft.keys() {
            nodes.insert(a);
            nodes.insert(b);
        }

        // Deterministic connected components of the active dependency graph.
        let mut adjacency: BTreeMap<K, BTreeSet<K>> = BTreeMap::new();
        for &(a, b) in incoming_hard.iter().chain(next_soft.keys()) {
            adjacency.entry(a).or_default().insert(b);
            adjacency.entry(b).or_default().insert(a);
        }
        let mut remaining = nodes.clone();
        let mut components: BTreeMap<K, BTreeSet<K>> = BTreeMap::new();
        while let Some(root) = remaining.pop_first() {
            let mut members = BTreeSet::new();
            let mut stack = vec![root];
            while let Some(tile) = stack.pop() {
                if !members.insert(tile) {
                    continue;
                }
                if let Some(neighbours) = adjacency.get(&tile) {
                    for &other in neighbours {
                        if remaining.remove(&other) {
                            stack.push(other);
                        }
                    }
                }
            }
            components.insert(root, members);
        }

        // Base units are existing groups plus singleton tiles not yet published.
        let mut unit_of_tile: BTreeMap<K, K> = BTreeMap::new();
        let mut unit_members: BTreeMap<K, BTreeSet<K>> = BTreeMap::new();
        for (&root, members) in &self.groups {
            for &tile in members {
                unit_of_tile.insert(tile, root);
            }
            unit_members.insert(root, members.clone());
        }
        for &tile in &nodes {
            if !unit_of_tile.contains_key(&tile) {
                unit_of_tile.insert(tile, tile);
                unit_members.insert(tile, BTreeSet::from([tile]));
            }
        }

        // Every target component unions its base units, so active edges always
        // merge immediately. A current group spanning several target components
        // stays whole until the split phase proves it is safe to separate.
        let mut component_units: BTreeMap<K, BTreeSet<K>> = BTreeMap::new();
        for (&component_root, members) in &components {
            let mut units = BTreeSet::new();
            for tile in members {
                let Some(&unit) = unit_of_tile.get(tile) else {
                    continue;
                };
                units.insert(unit);
            }
            component_units.insert(component_root, units);
        }
        let mut parent: BTreeMap<K, K> = unit_members
            .keys()
            .map(|&unit| (unit, unit))
            .collect();
        let mut merges = 0usize;
        for units in component_units.values() {
            let mut iter = units.iter().copied();
            if let Some(first) = iter.next() {
                for other in iter {
                    if union_units(&mut parent, first, other) {
                        merges += 1;
                    }
                }
            }
        }

        let mut merged_groups: BTreeMap<K, BTreeSet<K>> = BTreeMap::new();
        for (&unit, members) in &unit_members {
            let root = parent_root(&mut parent, unit);
            merged_groups
                .entry(root)
                .or_default()
                .extend(members.iter().copied());
        }

        let mut group_pieces: BTreeMap<K, BTreeSet<K>> = BTreeMap::new();
        for (&component_root, units) in &component_units {
            let Some(&first) = units.iter().next() else {
                continue;
            };
            let group_root = parent_root(&mut parent, first);
            group_pieces
                .entry(group_root)
                .or_default()
                .insert(component_root);
        }

        let cooldown_ready = self
            .last_transition_frame
            .is_none_or(|last| {
                frame.saturating_sub(last) >= self.config.split_cooldown_frames
            });
        let mut new_groups: BTreeMap<K, BTreeSet<K>> = BTreeMap::new();
        let mut split_groups = 0usize;
        let mut split_budget_used = 0usize;
        if merges == 0 && cooldown_ready {
            let mut budget_left = self.config.max_splits_per_fence;
            for (&group_root, members) in &merged_groups {
                let piece_roots: Vec<K> = group_pieces
                    .get(&group_root)
                    .map(|pieces| pieces.iter().copied().collect::<Vec<K>>())
                    .unwrap_or_default();
                if piece_roots.len() <= 1 || budget_left == 0 {
                    new_groups.insert(group_root, members.clone());
                    continue;
                }
                let take = (piece_roots.len() - 1).min(budget_left);
                for &piece_root in &piece_roots[..take] {
                    if let Some(piece_members) = components.get(&piece_root) {
                        new_groups.insert(piece_root, piece_members.clone());
                    }
                }
                let residual_root = piece_roots[take];
                let mut residual_members = BTreeSet::new();
                for &piece_root in &piece_roots[take..] {
                    if let Some(piece_members) = components.get(&piece_root) {
                        residual_members.extend(piece_members.iter().copied());
                    }
                }
                new_groups.insert(residual_root, residual_members);
                budget_left -= take;
                split_groups += 1;
                split_budget_used += take;
            }
        } else {
            new_groups = merged_groups.clone();
        }

        let previous_epoch = self.epoch;
        let changed = !self.published || new_groups != self.groups;
        let next_epoch = if changed {
            previous_epoch.checked_next()?
        } else {
            previous_epoch
        };
        let report_groups: Vec<Group<K>> = new_groups
            .iter()
            .map(|(&root, members)| Group {
                root,
                tiles: members.iter().copied().collect(),
            })
            .collect();

        let active_hard_edges = incoming_hard.len();
        let held_soft_edges = next_soft.len();

        // Commit only after every fallible check has passed.
        for &tile in &nodes {
            self.tiles.entry(tile).or_insert(TileState::Occupied);
        }
        self.hard_edges = incoming_hard;
        self.soft_edges = next_soft;
        if sample_due {
            self.last_sample = Some(frame);
        }
        self.frame = Some(frame);
        self.published = true;
        self.epoch = next_epoch;
        if changed {
            self.last_transition_frame = Some(frame);
        }
        self.groups = new_groups;
        self.tile_group.clear();
        for (&root, members) in &self.groups {
            for &tile in members {
                self.tile_group.insert(tile, root);
            }
        }

        Ok(FenceReport {
            frame,
            previous_epoch,
            epoch: next_epoch,
            changed,
            merges,
            split_groups,
            split_budget_used,
            expired_soft_edges,
            held_soft_edges,
            active_hard_edges,
            groups: report_groups,
        })
    }
}

impl<K: Ord + Copy> Default for TopologyPolicy<K> {
    fn default() -> Self {
        Self::new(TopologyConfig::default()).expect("default topology config is valid")
    }
}

/// Union-find root lookup with path compression.
fn parent_root<K: Ord + Copy>(parent: &mut BTreeMap<K, K>, key: K) -> K {
    let mut root = key;
    loop {
        let next = *parent.get(&root).expect("union-find key is initialized");
        if next == root {
            break;
        }
        root = next;
    }
    let mut current = key;
    while current != root {
        let next = *parent.get(&current).expect("union-find key is initialized");
        parent.insert(current, root);
        current = next;
    }
    root
}

/// Union two base units, keeping the smaller key as the canonical root.
fn union_units<K: Ord + Copy>(parent: &mut BTreeMap<K, K>, a: K, b: K) -> bool {
    let root_a = parent_root(parent, a);
    let root_b = parent_root(parent, b);
    if root_a == root_b {
        return false;
    }
    if root_a < root_b {
        parent.insert(root_b, root_a);
    } else {
        parent.insert(root_a, root_b);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spatial_topology_independent_a_b_and_hard_merge_c_d() {
        let (a, b, c, d) = (0u32, 1u32, 2u32, 3u32);
        let mut policy = TopologyPolicy::<u32>::default();
        for tile in [a, b, c, d] {
            policy.set_tile_state(tile, TileState::Occupied);
        }
        let initial = policy.fence(0, [], []).unwrap();
        assert_eq!(initial.epoch, TopologyEpoch(1));
        assert!(initial.changed);
        assert_eq!(policy.groups().len(), 4);
        assert_eq!(policy.group_of(a), Some(a));
        assert_eq!(policy.group_of(b), Some(b));
        assert_eq!(policy.group_of(c), Some(c));
        assert_eq!(policy.group_of(d), Some(d));
        assert_eq!(policy.validate_epoch(TopologyEpoch(1)), Ok(()));

        let lease_a = policy.acquire_lease(a).unwrap();
        assert_eq!(
            lease_a,
            TopologyLease {
                epoch: TopologyEpoch(1),
                group: a,
                tile: a,
            }
        );
        assert_eq!(policy.validate_lease(&lease_a), Ok(()));
        assert_eq!(policy.acquire_lease(99), Err(TopologyError::UnknownTile));

        // A hard edge cannot be published while a grant is outstanding; refusal is atomic.
        assert_eq!(
            policy.fence(1, [(c, d)], []),
            Err(TopologyError::OutstandingGrants)
        );
        assert_eq!(policy.epoch(), TopologyEpoch(1));
        assert_eq!(policy.last_frame(), Some(0));
        assert_eq!(policy.group_of(c), Some(c));
        assert_eq!(policy.group_of(d), Some(d));

        assert_eq!(policy.release_lease(lease_a), Ok(()));
        assert_eq!(policy.outstanding_grants(), 0);

        // The hard C/D interaction merges immediately at the next safe fence, without waiting for a sample.
        let merged = policy.fence(1, [(c, d)], []).unwrap();
        assert_eq!(merged.previous_epoch, TopologyEpoch(1));
        assert_eq!(merged.epoch, TopologyEpoch(2));
        assert!(merged.changed);
        assert_eq!(merged.merges, 1);
        assert_eq!(merged.active_hard_edges, 1);
        assert_eq!(policy.group_of(a), Some(a));
        assert_eq!(policy.group_of(b), Some(b));
        assert_eq!(policy.group_of(c), Some(c));
        assert_eq!(policy.group_of(d), Some(c));

        // A stale lease/epoch from the previous publication is rejected.
        assert_eq!(policy.validate_epoch(TopologyEpoch(1)), Err(TopologyError::StaleEpoch));
        assert_eq!(policy.validate_lease(&lease_a), Err(TopologyError::StaleEpoch));
        assert_eq!(policy.release_lease(lease_a), Err(TopologyError::StaleEpoch));
        assert_eq!(policy.outstanding_grants(), 0);

        let lease_c = policy.acquire_lease(c).unwrap();
        assert_eq!(
            lease_c,
            TopologyLease {
                epoch: TopologyEpoch(2),
                group: c,
                tile: c,
            }
        );
        assert_eq!(policy.validate_lease(&lease_c), Ok(()));
        assert_eq!(policy.release_lease(lease_c), Ok(()));
        let forged = TopologyLease {
            epoch: TopologyEpoch(2),
            group: b,
            tile: c,
        };
        assert_eq!(policy.validate_lease(&forged), Err(TopologyError::StaleLease));
        assert_eq!(policy.release_lease(forged), Err(TopologyError::StaleLease));
        assert_eq!(policy.fence(1, [], []), Err(TopologyError::FrameNotAdvanced));
    }

    #[test]
    fn spatial_topology_edge_disappears_hold_then_split_at_safe_fence() {
        let (a, b) = (10u32, 20u32);
        let mut policy = TopologyPolicy::<u32>::default();
        let first = policy.fence(0, [], [(b, a)]).unwrap();
        assert_eq!(first.epoch, TopologyEpoch(1));
        assert_eq!(first.held_soft_edges, 1);
        assert_eq!(first.merges, 1);
        assert_eq!(policy.group_of(a), Some(a));
        assert_eq!(policy.group_of(b), Some(a));

        // Soft edges are ignored before the next sample at frame 8.
        for frame in 1..=7 {
            let report = policy.fence(frame, [], [(a, b)]).unwrap();
            assert!(!report.changed);
            assert_eq!(report.epoch, TopologyEpoch(1));
            assert_eq!(report.expired_soft_edges, 0);
            assert_eq!(report.held_soft_edges, 1);
            assert_eq!(policy.group_of(b), Some(a));
        }
        // Samples at 8 and 16 retain the edge (8 < 24 and 16 < 24).
        for frame in [8u64, 16u64] {
            let report = policy.fence(frame, [], []).unwrap();
            assert!(!report.changed);
            assert_eq!(report.expired_soft_edges, 0);
            assert_eq!(report.held_soft_edges, 1);
            assert_eq!(report.epoch, TopologyEpoch(1));
            assert_eq!(policy.group_of(b), Some(a));
        }
        // A non-sample fence does not refresh or expire the hint.
        let ignored = policy.fence(17, [], [(a, b)]).unwrap();
        assert_eq!(ignored.held_soft_edges, 1);
        assert_eq!(ignored.expired_soft_edges, 0);
        assert_eq!(ignored.epoch, TopologyEpoch(1));
        // At frame 24 the edge observed at frame 0 expires (24 - 0 >= 24);
        // cooldown from the frame-0 merge has elapsed, so the group splits once.
        let split = policy.fence(24, [], []).unwrap();
        assert_eq!(split.expired_soft_edges, 1);
        assert_eq!(split.held_soft_edges, 0);
        assert_eq!(split.merges, 0);
        assert_eq!(split.split_groups, 1);
        assert_eq!(split.split_budget_used, 1);
        assert_eq!(split.previous_epoch, TopologyEpoch(1));
        assert_eq!(split.epoch, TopologyEpoch(2));
        assert!(split.changed);
        assert_eq!(policy.group_of(a), Some(a));
        assert_eq!(policy.group_of(b), Some(b));
        assert_eq!(policy.groups().len(), 2);
        assert_eq!(policy.soft_edges().count(), 0);
        assert_eq!(policy.fence(24, [], []), Err(TopologyError::FrameNotAdvanced));
    }

    #[test]
    fn spatial_topology_all_merge_one_then_split_with_monotonic_epoch() {
        let (a, b, c, d) = (0u32, 1u32, 2u32, 3u32);
        let mut policy = TopologyPolicy::<u32>::default();
        let merged = policy.fence(0, [(a, b), (b, c), (c, d)], []).unwrap();
        assert!(merged.changed);
        assert_eq!(merged.merges, 3);
        assert_eq!(merged.epoch, TopologyEpoch(1));
        assert_eq!(policy.groups().len(), 1);
        assert_eq!(policy.groups()[0].tiles, vec![a, b, c, d]);
        assert_eq!(policy.group_of(d), Some(a));

        // Hard edges disappear at frame 1, but the split waits for the 24-frame cooldown.
        for frame in 1..=23 {
            let report = policy.fence(frame, [], []).unwrap();
            assert!(!report.changed);
            assert_eq!(report.epoch, TopologyEpoch(1));
            assert_eq!(report.merges, 0);
            assert_eq!(policy.groups().len(), 1);
            assert_eq!(policy.group_of(d), Some(a));
        }
        let split = policy.fence(24, [], []).unwrap();
        assert!(split.changed);
        assert_eq!(split.merges, 0);
        assert_eq!(split.split_groups, 1);
        assert_eq!(split.split_budget_used, 3);
        assert_eq!(split.previous_epoch, TopologyEpoch(1));
        assert_eq!(split.epoch, TopologyEpoch(2));
        assert_eq!(
            split.groups.iter().map(|group| group.root).collect::<Vec<_>>(),
            vec![a, b, c, d]
        );
        for tile in [a, b, c, d] {
            assert_eq!(policy.group_of(tile), Some(tile));
        }
        assert_eq!(policy.fence(24, [], []), Err(TopologyError::FrameNotAdvanced));
        assert_eq!(policy.epoch(), TopologyEpoch(2));
    }

    #[test]
    fn spatial_topology_split_budget_and_cooldown_are_bounded() {
        let config = TopologyConfig::new(8, 24, 24, 1);
        let mut policy = TopologyPolicy::<u32>::new(config).unwrap();
        policy.fence(0, [(0, 1), (1, 2), (2, 3)], []).unwrap();
        assert_eq!(policy.groups().len(), 1);

        let first = policy.fence(24, [], []).unwrap();
        assert_eq!(first.split_budget_used, 1);
        assert_eq!(first.split_groups, 1);
        assert_eq!(first.epoch, TopologyEpoch(2));
        assert_eq!(
            first.groups.iter().map(|group| group.tiles.clone()).collect::<Vec<_>>(),
            vec![vec![0], vec![1, 2, 3]]
        );
        // Cooldown blocks another split on the next frame.
        assert!(!policy.fence(25, [], []).unwrap().changed);
        let second = policy.fence(48, [], []).unwrap();
        assert_eq!(second.epoch, TopologyEpoch(3));
        assert_eq!(second.split_budget_used, 1);
        assert_eq!(
            second.groups.iter().map(|group| group.tiles.clone()).collect::<Vec<_>>(),
            vec![vec![0], vec![1], vec![2, 3]]
        );
        let third = policy.fence(72, [], []).unwrap();
        assert_eq!(third.epoch, TopologyEpoch(4));
        assert_eq!(third.groups.len(), 4);
        assert_eq!(
            policy.groups().iter().map(|group| group.root).collect::<Vec<_>>(),
            vec![0, 1, 2, 3]
        );
    }

    #[test]
    fn spatial_topology_seam_ping_pong_does_not_jitter() {
        let (a, b) = (0u32, 1u32);
        let mut policy = TopologyPolicy::<u32>::default();
        for tile in [a, b] {
            policy.set_tile_state(tile, TileState::Occupied);
        }
        let initial = policy.fence(0, [], []).unwrap();
        assert_eq!(initial.epoch, TopologyEpoch(1));
        assert_eq!(policy.groups().len(), 2);

        // Soft edges on non-sample fences 1..=7 cannot merge.
        for frame in 1..=7 {
            let report = policy.fence(frame, [], [(a, b)]).unwrap();
            assert!(!report.changed);
            assert_eq!(report.epoch, TopologyEpoch(1));
            assert_eq!(policy.groups().len(), 2);
        }
        let merge = policy.fence(8, [], [(a, b)]).unwrap();
        assert!(merge.changed);
        assert_eq!(merge.merges, 1);
        assert_eq!(merge.epoch, TopologyEpoch(2));
        assert_eq!(policy.group_of(b), Some(a));

        // Missing at 16, present at 24: hold keeps the group merged without epoch churn.
        let mut epoch = TopologyEpoch(2);
        for frame in 9u64..=15 {
            let report = policy.fence(frame, [], [(a, b)]).unwrap();
            assert!(!report.changed);
            assert_eq!(report.epoch, epoch);
        }
        let missing = policy.fence(16, [], []).unwrap();
        assert!(!missing.changed);
        assert_eq!(missing.expired_soft_edges, 0);
        assert_eq!(missing.held_soft_edges, 1);
        assert_eq!(missing.epoch, epoch);
        for frame in 17u64..=23 {
            let report = policy.fence(frame, [], [(a, b)]).unwrap();
            assert!(!report.changed);
            assert_eq!(report.epoch, epoch);
        }
        let refreshed = policy.fence(24, [], [(a, b)]).unwrap();
        assert!(!refreshed.changed);
        assert_eq!(refreshed.held_soft_edges, 1);
        assert_eq!(refreshed.epoch, epoch);
        for frame in 25u64..=31 {
            let report = policy.fence(frame, [], []).unwrap();
            assert!(!report.changed);
            assert_eq!(report.epoch, epoch);
        }
        for frame in [32u64, 40u64] {
            let report = policy.fence(frame, [], []).unwrap();
            assert!(!report.changed);
            assert_eq!(report.held_soft_edges, 1);
            assert_eq!(report.epoch, epoch);
        }
        for frame in 41u64..=47 {
            let report = policy.fence(frame, [], []).unwrap();
            assert!(!report.changed);
            assert_eq!(report.epoch, epoch);
        }
        // 48 - 24 = 24: the soft edge expires and cooldown from frame 8 is elapsed.
        let split = policy.fence(48, [], []).unwrap();
        assert!(split.changed);
        assert_eq!(split.expired_soft_edges, 1);
        assert_eq!(split.split_groups, 1);
        assert_eq!(split.epoch, TopologyEpoch(3));
        assert_eq!(policy.groups().len(), 2);
        epoch = TopologyEpoch(3);

        // The seam returns on non-sample frames 49..=55, then is sampled at 56.
        for frame in 49u64..=55 {
            let report = policy.fence(frame, [], [(a, b)]).unwrap();
            assert!(!report.changed);
            assert_eq!(report.epoch, epoch);
        }
        let merge_again = policy.fence(56, [], [(a, b)]).unwrap();
        assert!(merge_again.changed);
        assert_eq!(merge_again.merges, 1);
        assert_eq!(merge_again.epoch, TopologyEpoch(4));
        assert_eq!(policy.group_of(b), Some(a));
        epoch = TopologyEpoch(4);
        for frame in 57u64..=63 {
            let report = policy.fence(frame, [], []).unwrap();
            assert!(!report.changed);
            assert_eq!(report.epoch, epoch);
        }
        let held_at_64 = policy.fence(64, [], []).unwrap();
        assert!(!held_at_64.changed);
        assert_eq!(held_at_64.held_soft_edges, 1);
        assert_eq!(held_at_64.epoch, epoch);
        for frame in 65u64..=71 {
            let report = policy.fence(frame, [], []).unwrap();
            assert!(!report.changed);
            assert_eq!(report.epoch, epoch);
        }
        // Returning at frame 72 refreshes last_seen before the hold expires at 80.
        let edge_returns = policy.fence(72, [], [(a, b)]).unwrap();
        assert!(!edge_returns.changed);
        assert_eq!(edge_returns.held_soft_edges, 1);
        assert_eq!(edge_returns.epoch, epoch);
        for frame in [80u64, 88u64] {
            let report = policy.fence(frame, [], []).unwrap();
            assert!(!report.changed);
            assert_eq!(report.held_soft_edges, 1);
            assert_eq!(report.epoch, epoch);
            assert_eq!(policy.groups().len(), 1);
        }
        // 96 - 72 = 24: hold expires; cooldown from 56 is also elapsed.
        let final_split = policy.fence(96, [], []).unwrap();
        assert!(final_split.changed);
        assert_eq!(final_split.epoch, TopologyEpoch(5));
        assert_eq!(policy.groups().len(), 2);
        assert_eq!(policy.group_of(a), Some(a));
        assert_eq!(policy.group_of(b), Some(b));
    }

    #[test]
    fn spatial_topology_empty_limbo_metadata_and_deterministic_order() {
        let mut p1 = TopologyPolicy::<u32>::default();
        let mut p2 = TopologyPolicy::<u32>::default();
        let states = [
            (10u32, TileState::Occupied),
            (11u32, TileState::Empty),
            (12u32, TileState::Limbo),
            (13u32, TileState::Occupied),
            (14u32, TileState::Empty),
        ];
        for (tile, state) in states {
            p1.set_tile_state(tile, state);
        }
        for (tile, state) in states.iter().rev().copied() {
            p2.set_tile_state(tile, state);
        }
        let r1 = p1.fence(0, [(11, 13), (10, 11)], []).unwrap();
        let r2 = p2.fence(0, [(13, 11), (11, 10)], []).unwrap();
        assert_eq!(r1, r2);
        assert_eq!(p1.groups(), p2.groups());
        assert_eq!(r1.merges, 2);
        assert_eq!(r1.epoch, TopologyEpoch(1));
        assert_eq!(p1.group_of(10), Some(10));
        assert_eq!(p1.group_of(11), Some(10));
        assert_eq!(p1.group_of(13), Some(10));
        assert_eq!(p1.group_of(12), Some(12));
        assert_eq!(p1.group_of(14), Some(14));
        assert_eq!(p1.tile_state(11), Some(TileState::Empty));
        assert_eq!(p1.tile_state(12), Some(TileState::Limbo));
        assert_eq!(p1.tile_state(14), Some(TileState::Empty));
        assert_eq!(p1.tile_state(99), None);
        let mut seen: Vec<u32> = p1
            .groups()
            .iter()
            .flat_map(|group| group.tiles.clone())
            .collect();
        seen.sort_unstable();
        assert_eq!(seen, vec![10, 11, 12, 13, 14]);

        // The merged group splits after hold/cooldown; empty/limbo metadata survives.
        let split = p1.fence(24, [], []).unwrap();
        assert_eq!(split.epoch, TopologyEpoch(2));
        assert_eq!(
            split.groups.iter().map(|group| group.root).collect::<Vec<_>>(),
            vec![10, 11, 12, 13, 14]
        );
        assert_eq!(p1.tile_state(11), Some(TileState::Empty));
        assert_eq!(p1.tile_state(12), Some(TileState::Limbo));
        assert_eq!(p1.tile_state(14), Some(TileState::Empty));
    }

    #[test]
    fn spatial_topology_config_and_epoch_overflow_are_checked() {
        assert_eq!(TopologyConfig::default().validate(), Ok(()));
        assert_eq!(
            TopologyConfig::new(0, 24, 24, 1).validate(),
            Err(TopologyError::InvalidConfig)
        );
        assert_eq!(
            TopologyConfig::new(8, 7, 24, 1).validate(),
            Err(TopologyError::InvalidConfig)
        );
        assert_eq!(
            TopologyConfig::new(8, 24, 0, 1).validate(),
            Err(TopologyError::InvalidConfig)
        );
        assert_eq!(
            TopologyConfig::new(8, 24, 24, MAX_SPLITS_PER_FENCE + 1).validate(),
            Err(TopologyError::InvalidConfig)
        );
        assert!(matches!(
            TopologyPolicy::<u32>::new(TopologyConfig::new(0, 24, 24, 1)),
            Err(TopologyError::InvalidConfig)
        ));
        assert_eq!(TopologyEpoch::UNPUBLISHED.checked_next(), Ok(TopologyEpoch(1)));
        assert_eq!(
            TopologyEpoch::MAX.checked_next(),
            Err(TopologyError::EpochOverflow)
        );

        // Epoch overflow on a real transition fails closed without partial mutation.
        let mut policy = TopologyPolicy::<u32>::default();
        policy.fence(0, [], []).unwrap();
        policy.epoch = TopologyEpoch::MAX;
        policy.last_transition_frame = Some(0);
        let before_groups = policy.groups();
        let before_epoch = policy.epoch;
        assert_eq!(
            policy.fence(1, [(0, 1)], []),
            Err(TopologyError::EpochOverflow)
        );
        assert_eq!(policy.epoch(), before_epoch);
        assert_eq!(policy.last_frame(), Some(0));
        assert_eq!(policy.groups(), before_groups);
        assert_eq!(policy.tile_state(0), None);
    }
}
