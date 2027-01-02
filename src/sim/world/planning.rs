//! Active YR PlanMgr: shared nodes and per-Techno path tokens.
//! Native identities: append638120, commit636CE0, consume636590,
//! lookup636E60, connect639740/639800 and delete639BC0 (gamemd.exe).
//! The obsolete TS House path slots (`WaypointPathClass`) and Foot Formation+520
//! are unrelated. YR never fills those slots: every caller of
//! `DisplayClass::SetWaypointMode @ 0x004AC700` passes mode 0, so its flag
//! (+0x11B3) is never set and `DetermineAction`'s waypoint branch (0x006928A9) never
//! runs. The House path helpers have no references: the adder 0x00502160, the
//! current-path query 0x00502290 and the other-path cell check 0x005022F0. Drawing (`Tactical::DrawWaypointPaths @ 0x006DAD60`) and
//! following (`FootClass::ProceedToNextPlanningWaypoint @ 0x004DE580`) therefore
//! only ever see empty paths.
//!
//! So VERA ports no `WaypointPathClass` member. Its only append
//! (`0x007639A0`) and `WaypointExistsAt @ 0x00763A50` are reached only from
//! those unreferenced adders, as is the ctor `0x00763810`, apart from
//! `HouseClass::EnsurePlanningPathExists @ 0x00504740`. That function's one caller
//! is the draw pass, and it makes an empty path. `SetWaypointMode`'s default
//! ctor call (`0x005090A0`) needs a nonzero mode. The readers `GetWaypoint @
//! 0x00763980` and `GetWaypointAfter @ 0x00763BA0` in `Enter_Idle_Mode
//! @ 0x004D82B0` (`0x004D83F8`), `PerCellProcess @ 0x004D85D0` (`0x004D8DFF`) and the
//! aircraft Move and Patrol missions (`0x004174B2`) are skipped while
//! Foot+0x520 is -1, its start value (see `aircraft::move_mission`). Load, Save and CRC (`0x00763C70`,
//! `0x00763D90`, `0x00763C00`) serve native saves, which VERA does not read.

use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::command::{
    CELL_TARGET_KIND, Command, CommandEnvelope, CommandRecord, EXTENDED_CELL_TARGET_KIND_V1,
    MEGAMISSION_ACTION_OFFSET, MEGAMISSION_AUXILIARY_VALUE_OFFSET,
    MEGAMISSION_DESTINATION_VALUE_OFFSET, MEGAMISSION_OPCODE, MEGAMISSION_PLANNING_OFFSET,
    MEGAMISSION_SECONDARY_KIND_OFFSET, MEGAMISSION_SECONDARY_VALUE_OFFSET,
    MEGAMISSION_SOURCE_KIND_OFFSET, MEGAMISSION_SOURCE_VALUE_OFFSET, MegaMissionOrder,
    MegaMissionRecord, MegaMissionTarget, NULL_TARGET_KIND,
};
use crate::sim::command_queue::DoList;
use crate::sim::command_queue::LocalCommandStage;
use crate::sim::command_queue::NETWORK_COMMAND_CAPACITY;
use crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY;
use crate::sim::command_queue::NativeCommandOccupancy;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::mega_mission::techno_can_attack_move;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::command_schedule::admit_queued_command;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::world_commands::command_sender;
use crate::sim::world::world_commands::command_sender_owner;
use crate::sim::world::world_commands::encode_megamission_record;
use crate::sim::world::world_commands::local_grant_source;
use crate::sim::world::world_commands::planning_command_actor_allowed;
use crate::sim::world::world_commands::resolve_command_grant_source;
use crate::sim::world::world_commands::resolve_event_token;
use crate::sim::world::world_commands::techno_select_admits;
use crate::sim::world::world_orders::control_projection;
use crate::sim::world::world_orders::house_is_human_player;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::{Hash, Hasher};

use crate::util::lookup_hash::LookupMap;

#[derive(Debug, Clone, Default)]
pub struct PlanningState {
    next_node: u64,
    nodes: BTreeMap<u64, PlanningNode>,
    // Derived coordinate index; mutations are centralized in insert/remove_node.
    locations: BTreeMap<((u16, u16), i32), Vec<u64>>,
    dynamic_nodes: BTreeSet<u64>,
    paths: BTreeMap<u64, PlanningPath>,
    // AC4C7C: constructor / late-token registration order, independent of
    // node contents. Loaded actors may create tokens in any stable-ID order.
    // Tombstones (`None`) turn per-death token removal into O(1) instead of
    // shifting up to 24,000 entries on every unit death.
    token_slots: Vec<Option<u64>>,
    token_positions: LookupMap<u64, usize>,
    live_token_count: usize,
    // AC4B84 is independently mutated accounting. Prune/node delete can
    // leave a charge behind even after a path becomes empty.
    // Preserve the original save's 32 counters. Authored roles and grants
    // use registration order, which can put either house beyond those rows.
    house_charges: [i32; 32],
    extra_house_charges: Vec<i32>,
    /// `0x00AC4CF6`: set while [`PlanningState::begin_select_expansion`]
    /// Selects partners, so their Selects (and any Select their tag events
    /// start) do not expand. Clear between calls; neither saved nor hashed.
    select_expanding: bool,
    // A group sends a connect per actor. Only the first local close and
    // the first local join in each planning update change selection.
    // These two flags are local feedback, excluded from saves and hashes.
    closed_locally: bool,
    joined_locally: bool,
    // Only present while expanding a single planning record. A Connect
    // can add members inside that record, so key by node and member count.
    pub(super) unarmed_in_batch: Option<BTreeSet<(u64, usize)>>,
    // Only while expanding a formation. Each selected unit supplies its
    // own order for the shared node, even after another group waypoint.
    pub(super) formation_batch: bool,
    // AC4B48: PlanMgr's independent event copies, made inline by 6385C0 at
    // 638633..6386B5 (the identical 6375B0 has no callers), published by 637550.
    // Detach/capture changes the path, never these already-generated orders.
    // Internal checkpoints retain them; player loads reset the whole planner.
    pending_publication: Vec<CommandRecord>,
}

struct LiveTokenOrder<'a> {
    slots: &'a [Option<u64>],
    len: usize,
}

impl Serialize for LiveTokenOrder<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.len))?;
        for &actor in self.slots.iter().flatten() {
            seq.serialize_element(&actor)?;
        }
        seq.end()
    }
}

impl Serialize for PlanningState {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        // The historical writer and reader must agree on the field owner.
        #[serde(rename = "StoredPlanningState")]
        struct StoredPlanningStateRef<'a> {
            next_node: u64,
            nodes: &'a BTreeMap<u64, PlanningNode>,
            paths: &'a BTreeMap<u64, PlanningPath>,
            token_order: LiveTokenOrder<'a>,
            house_charges: &'a [i32; 32],
            pending_publication: &'a Vec<CommandRecord>,
            extra_house_charges: &'a [i32],
        }
        StoredPlanningStateRef {
            next_node: self.next_node,
            nodes: &self.nodes,
            paths: &self.paths,
            token_order: LiveTokenOrder {
                slots: &self.token_slots,
                len: self.live_token_count,
            },
            house_charges: &self.house_charges,
            pending_publication: &self.pending_publication,
            extra_house_charges: &self.extra_house_charges,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PlanningState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct StoredPlanningState {
            next_node: u64,
            nodes: BTreeMap<u64, PlanningNode>,
            paths: BTreeMap<u64, PlanningPath>,
            token_order: Vec<u64>,
            house_charges: [i32; 32],
            pending_publication: Vec<CommandRecord>,
            #[serde(default)]
            extra_house_charges: Vec<i32>,
        }
        let stored = StoredPlanningState::deserialize(deserializer)?;
        if crate::util::save_codec::layout::describing() {
            return Ok(Self::default());
        }
        let live_token_count = stored.token_order.len();
        let token_slots = stored.token_order.into_iter().map(Some).collect();
        let mut state = Self {
            next_node: stored.next_node,
            nodes: stored.nodes,
            locations: BTreeMap::new(),
            dynamic_nodes: BTreeSet::new(),
            paths: stored.paths,
            token_slots,
            token_positions: LookupMap::default(),
            live_token_count,
            house_charges: stored.house_charges,
            extra_house_charges: stored.extra_house_charges,
            select_expanding: false,
            closed_locally: false,
            joined_locally: false,
            unarmed_in_batch: None,
            formation_batch: false,
            pending_publication: stored.pending_publication,
        };
        state.restore_index().map_err(serde::de::Error::custom)?;
        Ok(state)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlanningNode {
    id: u64,
    frame: i32,
    /// Display the members' assigned cells as a formation in the planner.
    /// The orders themselves own the destinations and all gameplay state.
    #[serde(skip)]
    formation: bool,
    // Member order follows native event encounter order, not stable-ID sort.
    orders: BTreeMap<u64, VecDeque<PlanningOrder>>,
    member_order: Vec<u64>,
    #[serde(skip)]
    live_members: BTreeMap<usize, u64>,
    // Conservative shortcuts for large shared nodes. None/false always
    // permits the full check, including immediately after a restore.
    #[serde(skip)]
    common_owner: Option<InternedId>,
    #[serde(skip)]
    common_cell: Option<(u16, u16)>,
    #[serde(skip)]
    moves_promoted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlanningOrder {
    // Stable encounter slot: native member removal shifts its vector; retained
    // slots preserve the same live order without shifting 20,000 entries.
    position: usize,
    record: CommandRecord,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlanningPath {
    nodes: Vec<u64>,
    pending: i32,
    loop_start: Option<usize>,
    loop_changed: bool,
    executing: bool,
    current: Option<CommandRecord>,
}

/// What `planning_append` did with one event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlanningAppend {
    Refused,
    /// The actor was already on the same-frame node at this coordinate.
    Joined,
    Added,
}

#[derive(Clone, Copy)]
enum PlanningAuthority {
    Stock,
    Source((i8, InternedId)),
}

impl PlanningAuthority {
    fn permits(
        self,
        entities: &EntityStore,
        interner: &StringInterner,
        session: &ScenarioSession,
        houses: &Houses,
        actor: u64,
    ) -> bool {
        match self {
            Self::Stock => true,
            Self::Source(source) => {
                planning_command_actor_allowed(entities, interner, session, houses, source, actor)
            }
        }
    }
}

/// The outcome of [`Simulation::planning_selection_check`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanningSelectionCheck {
    Admit,
    /// No selected object is a Techno: refused without a message.
    Refuse,
    /// `MSG:PlanningModeHeteroSel` with ScoldSound (0x006390D0..0x0063911D).
    Heterogeneous,
}

/// The refusals PlanMgr 0x0063A5A0 posts on a left press, each as its
/// literal CSF key with ScoldSound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanningPressRefusal {
    InvalidNode,
    NoAircraft,
    NoBuildings,
    NoUnknowns,
}

/// The messages PlanMgr's append 0x00638120 raises for the local house
/// (event house == PlayerPtr, 0x0063814C), each as its literal CSF key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanningAppendMessage {
    PostTerminatingCommand,
    PostContinualCommand,
    PostLoop,
    NodeMaximum,
}

#[derive(Debug, Clone)]
pub struct PlanningPathView {
    pub actor_id: u64,
    pub cells: Vec<(u16, u16)>,
    pub loop_start: Option<usize>,
    pub editing: bool,
}

/// A fresh read projection of the authoritative shared graph. Pixel colors,
/// palette packing, line patterns and selection remain presentation-owned.
#[derive(Debug, Clone)]
pub struct PlanningDrawGraph {
    pub nodes: Vec<PlanningDrawNode>,
    pub actors: Vec<PlanningDrawActor>,
    /// Distinct positions in the viewer's remaining formation waypoints.
    pub formation_slots: Vec<DriveCoord>,
    pub highlighted_node: Option<u64>,
    pub hovered_coord: Option<DriveCoord>,
    pub highlighted_coord: Option<DriveCoord>,
    pub highlighted_members: Vec<u64>,
}

#[derive(Debug, Clone)]
pub struct PlanningDrawNode {
    /// Stable identity for client-only geometry history, not a second graph.
    pub id: u64,
    pub coord: DriveCoord,
    pub members: Vec<u64>,
    pub incoming: Vec<PlanningDrawSegment>,
    pub loop_segment: Option<PlanningDrawSegment>,
    pub marker_owner: InternedId,
    pub marker_bright: bool,
    pub badge: Option<PlanningBadgeKind>,
}

#[derive(Debug, Clone)]
pub struct PlanningDrawSegment {
    pub source: DriveCoord,
    pub target: DriveCoord,
    pub owner: InternedId,
    pub bright: bool,
}

#[derive(Debug, Clone)]
pub struct PlanningDrawActor {
    pub actor_id: u64,
    pub owner: InternedId,
    pub connection: Option<PlanningDrawSegment>,
    pub badge: Option<PlanningBadgeKind>,
    pub current_leg: Option<PlanningDrawSegment>,
    pub current_badge: Option<PlanningBadgeKind>,
    pub mega_leg: Option<PlanningDrawSegment>,
    pub mega_badge: Option<PlanningBadgeKind>,
    pub marker_only: Option<DriveCoord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanningBadgeKind {
    AreaGuard,
    AttackMove,
}

impl PlanningPath {
    /// Token636B50 removes the requested occurrence without touching the
    /// executing latch, current event or loop-edit flag.
    fn remove_occurrence(&mut self, index: usize) -> u64 {
        if self.nodes.len() == 1 {
            self.pending = -1;
        } else if self.pending > 0 && (index as i32) < self.pending {
            self.pending -= 1;
        }
        if let Some(start) = self.loop_start {
            if index < start {
                self.loop_start = Some(start - 1);
            } else if self.nodes.len() - start - 1 < 3 {
                self.loop_start = None;
            }
        }
        self.nodes.remove(index)
    }

    /// 636E60 indexes the remaining path; beyond its end it wraps only the loop.
    fn node_at(&self, index: i32) -> Option<u64> {
        let index = usize::try_from(index).ok()?;
        if index < self.nodes.len() {
            return self.nodes.get(index).copied();
        }
        let start = self.loop_start?;
        let length = self.nodes.len().checked_sub(start)?;
        if length == 0 {
            return None;
        }
        self.nodes.get(start + (index - start) % length).copied()
    }

    /// 636CE0 resets pending state, including loop edits. Drawing caches are
    /// presentation-owned in Rust, so no native pixel cache is serialized.
    fn commit(&mut self) {
        self.pending = -1;
        self.loop_changed = false;
    }

    /// 636590 consumes immediately. The current command is separate from the
    /// remaining vector; a loop head rotates, otherwise it is removed.
    fn consume(&mut self) -> Option<u64> {
        let node = self.node_at(0)?;
        self.nodes.remove(0);
        match self.loop_start {
            Some(0) => self.nodes.push(node),
            Some(start) => self.loop_start = Some(start - 1),
            None => {}
        }
        self.pending = self.pending.saturating_sub(1).max(-1);
        Some(node)
    }
}

impl PlanningState {
    fn charge(&self, index: usize) -> i32 {
        if let Some(&charge) = self.house_charges.get(index) {
            return charge;
        }
        self.extra_house_charges
            .get(index - self.house_charges.len())
            .copied()
            .unwrap_or(0)
    }

    /// Allocate only for an actual high-house charge. Drop trailing zeroes
    /// so releasing a path restores the same saved and hashed counter state.
    fn change_charge(&mut self, index: usize, delta: i32) {
        let value = self.charge(index).saturating_add(delta).max(0);
        if let Some(charge) = self.house_charges.get_mut(index) {
            *charge = value;
            return;
        }
        let offset = index - self.house_charges.len();
        if offset >= self.extra_house_charges.len() {
            if value == 0 {
                return;
            }
            self.extra_house_charges.resize(offset + 1, 0);
        }
        self.extra_house_charges[offset] = value;
        while self.extra_house_charges.last() == Some(&0) {
            self.extra_house_charges.pop();
        }
    }

    /// The location index is derived from authoritative nodes. Reject broken
    /// graph references before restored plans can reach connect/consume.
    fn restore_index(&mut self) -> Result<(), &'static str> {
        if self.extra_house_charges.last() == Some(&0)
            || self.extra_house_charges.iter().any(|&charge| charge < 0)
        {
            return Err("invalid extended planning charges");
        }
        for record in &self.pending_publication {
            if !planning_dispatch_record(record)
                || MegaMissionRecord::decode_planned(record).is_none()
            {
                return Err("invalid pending planning order");
            }
        }
        self.token_positions.clear();
        self.token_positions.reserve(self.token_slots.len());
        self.live_token_count = 0;
        for (idx, &slot) in self.token_slots.iter().enumerate() {
            if let Some(actor) = slot {
                if self.token_positions.insert(actor, idx).is_some() {
                    return Err("invalid planning token registration");
                }
                self.live_token_count += 1;
            }
        }
        if self
            .paths
            .keys()
            .any(|actor| !self.token_positions.contains_key(actor))
        {
            return Err("invalid planning token registration");
        }
        let mut memberships = BTreeMap::<(u64, u64), usize>::new();
        for (&actor, path) in &self.paths {
            if path.pending < -1
                || usize::try_from(path.pending).is_ok_and(|pending| pending > path.nodes.len())
                || path
                    .loop_start
                    .is_some_and(|start| start >= path.nodes.len())
            {
                return Err("invalid planning path cursor");
            }
            if let Some(record) = &path.current
                && !valid_planning_record(record, actor, 2)
            {
                return Err("invalid planning current order");
            }
            for &id in &path.nodes {
                let node = self.nodes.get(&id).ok_or("missing planning node")?;
                if !node.orders.contains_key(&actor) {
                    return Err("invalid planning node membership");
                }
                *memberships.entry((id, actor)).or_default() += 1;
            }
        }
        for (&id, node) in &mut self.nodes {
            if node.id != id || id >= self.next_node || node.orders.is_empty() {
                return Err("invalid planning node identity");
            }
            node.live_members.clear();
            for (&actor, orders) in &node.orders {
                if orders.is_empty() || memberships.get(&(id, actor)) != Some(&orders.len()) {
                    return Err("orphan planning member");
                }
                let mut previous = None;
                for order in orders {
                    if node.member_order.get(order.position) != Some(&actor)
                        || previous.is_some_and(|position| position >= order.position)
                        || node.live_members.insert(order.position, actor).is_some()
                    {
                        return Err("invalid planning member occurrence");
                    }
                    previous = Some(order.position);
                    if !valid_planning_record(&order.record, actor, 1) {
                        return Err("invalid planning node order");
                    }
                }
            }
        }
        for id in self.nodes.keys().copied().collect::<Vec<_>>() {
            self.index_node(id);
        }
        Ok(())
    }

    /// Test helper returning live registered tokens in registration order.
    #[cfg(test)]
    pub(crate) fn token_order_for_test(&self) -> Vec<u64> {
        self.token_slots.iter().flatten().copied().collect()
    }

    /// Test helper returning sorted registered token ids.
    #[cfg(test)]
    pub(crate) fn registered_tokens_for_test(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.token_positions.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    pub(super) fn hash_state(&self, hasher: &mut impl Hasher) {
        // Keep existing no-plan hash controls stable while hashing every
        // authoritative field, including identity allocation after cleanup.
        if self.next_node == 0
            && self.nodes.is_empty()
            && self.paths.is_empty()
            && self.live_token_count == 0
            && self.house_charges.iter().all(|charge| *charge == 0)
            && self.extra_house_charges.is_empty()
            && self.pending_publication.is_empty()
        {
            return;
        }
        b"planning-v1".hash(hasher);
        if !self.pending_publication.is_empty() {
            b"pending-publication".hash(hasher);
            self.pending_publication.len().hash(hasher);
            for record in &self.pending_publication {
                record.as_bytes().hash(hasher);
            }
        }
        self.next_node.hash(hasher);
        self.nodes.len().hash(hasher);
        for node in self.nodes.values() {
            (node.id, node.frame).hash(hasher);
            node.orders.len().hash(hasher);
            node.member_order.hash(hasher);
            for (actor, orders) in &node.orders {
                actor.hash(hasher);
                orders.len().hash(hasher);
                for order in orders {
                    order.position.hash(hasher);
                    order.record.as_bytes().hash(hasher);
                }
            }
        }
        self.paths.len().hash(hasher);
        // Hash live tokens as a contiguous `[u64]` slice so `StateHasher`
        // receives the exact `write_length_prefix` + bulk byte write that
        // `Vec<u64>::hash` produced before tombstoned `token_slots`.
        let mut live_tokens = Vec::with_capacity(self.live_token_count);
        live_tokens.extend(self.token_slots.iter().flatten().copied());
        debug_assert_eq!(live_tokens.len(), self.live_token_count);
        live_tokens.hash(hasher);
        self.house_charges.hash(hasher);
        if !self.extra_house_charges.is_empty() {
            b"extra-house-charges".hash(hasher);
            self.extra_house_charges.hash(hasher);
        }
        for (actor, path) in &self.paths {
            actor.hash(hasher);
            (
                &path.nodes,
                path.pending,
                path.loop_start,
                path.loop_changed,
                path.executing,
            )
                .hash(hasher);
            path.current
                .as_ref()
                .map(CommandRecord::as_bytes)
                .hash(hasher);
        }
    }

    /// `PlanningNodeClass::RemoveMember @ 0x006340B0`: drop `actor`'s first
    /// member and destroy the node it empties. Its one call (0x0063647A)
    /// never iterates; the live removals repeat its steps (0x00636120,
    /// 0x006386E0, 0x00638840, 0x00636B50).
    fn remove_member(&mut self, node_id: u64, actor: u64) {
        self.unindex_node(node_id);
        let Some(node) = self.nodes.get_mut(&node_id) else {
            return;
        };
        if let Some(orders) = node.orders.get_mut(&actor) {
            if let Some(order) = orders.pop_front() {
                node.live_members.remove(&order.position);
            }
            if orders.is_empty() {
                node.orders.remove(&actor);
            }
        }
        if node.orders.is_empty() {
            self.remove_node(node_id);
        } else {
            self.index_node(node_id);
        }
    }

    fn register_token(&mut self, actor: u64) {
        if !self.token_positions.contains_key(&actor) {
            let idx = self.token_slots.len();
            self.token_slots.push(Some(actor));
            self.token_positions.insert(actor, idx);
            self.live_token_count += 1;
        }
    }

    fn unregister_token(&mut self, actor: u64) {
        if let Some(idx) = self.token_positions.remove(&actor) {
            debug_assert_eq!(self.token_slots.get(idx), Some(&Some(actor)));
            self.token_slots[idx] = None;
            self.live_token_count -= 1;
            if self.token_slots.len() > 256 && self.live_token_count * 2 < self.token_slots.len() {
                self.compact_tokens();
            }
        }
    }

    fn compact_tokens(&mut self) {
        let mut write = 0usize;
        for read in 0..self.token_slots.len() {
            if let Some(actor) = self.token_slots[read] {
                if write != read {
                    self.token_slots[write] = Some(actor);
                    self.token_positions.insert(actor, write);
                }
                write += 1;
            }
        }
        self.token_slots.truncate(write);
        debug_assert_eq!(write, self.live_token_count);
    }

    /// `PlanningNodeClass::Destructor @ 0x00633D30` (ChangeOwner 0x00638840),
    /// or 0x00635120 and `PlanningNodeClass::UnlinkGlobals @ 0x00637640`
    /// (Clear 0x00636120, 0x00636B50): the node leaves every node list.
    fn remove_node(&mut self, node_id: u64) {
        self.unindex_node(node_id);
        self.nodes.remove(&node_id);
    }

    fn index_node(&mut self, id: u64) {
        let node = &self.nodes[&id];
        match node.target() {
            Some(MegaMissionTarget::Cell { x, y }) => {
                self.locations
                    .entry(((x as u16, y as u16), node.frame))
                    .or_default()
                    .push(id);
            }
            Some(MegaMissionTarget::Object { .. }) => {
                self.dynamic_nodes.insert(id);
            }
            _ => {}
        }
    }

    fn unindex_node(&mut self, id: u64) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        if let Some(MegaMissionTarget::Cell { x, y }) = node.target() {
            let key = ((x as u16, y as u16), node.frame);
            if let Some(ids) = self.locations.get_mut(&key) {
                ids.retain(|node_id| *node_id != id);
                if ids.is_empty() {
                    self.locations.remove(&key);
                }
            }
        }
        self.dynamic_nodes.remove(&id);
    }
}

impl PlanningNode {
    fn first_record(&self) -> Option<&CommandRecord> {
        self.live_members
            .values()
            .next()
            .and_then(|actor| self.orders.get(actor))
            .and_then(|orders| orders.front())
            .map(|order| &order.record)
    }

    fn target(&self) -> Option<MegaMissionTarget> {
        self.first_record().and_then(planning_record_target)
    }

    fn deck_level(&self) -> Option<i16> {
        self.first_record().and_then(planning_deck_level)
    }

    fn edit_token(&self) -> Option<(i32, u8)> {
        let target = self.target()?;
        match self.deck_level() {
            Some(level) => deck_edit_token(target, level),
            None => target.order_token().ok(),
        }
    }

    /// `PlanningNodeClass::AddMember @ 0x00633FA0`'s node half: the member
    /// joins the end of the node's member vector (+0x4, +0x10).
    fn insert_order(&mut self, actor: u64, owner: Option<InternedId>, record: CommandRecord) {
        // Removing a member cannot disprove uniformity. Ownership changes
        // detach the unit before the swap. Mixed nodes stay on the full path.
        let cell = match prune_target(&record) {
            Some(MegaMissionTarget::Cell { x, y }) => Some((x as u16, y as u16)),
            _ => None,
        };
        if self.orders.is_empty() {
            self.common_owner = owner;
            self.common_cell = cell;
        } else {
            if self.common_owner != owner {
                self.common_owner = None;
            }
            if self.common_cell != cell {
                self.common_cell = None;
            }
        }
        if record.payload()[MEGAMISSION_ACTION_OFFSET] == 2 {
            self.moves_promoted = false;
        }

        let position = self.member_order.len();
        self.member_order.push(actor);
        self.live_members.insert(position, actor);
        self.orders
            .entry(actor)
            .or_default()
            .push_back(PlanningOrder { position, record });
    }

    fn order(&self, actor: u64) -> Option<&CommandRecord> {
        self.orders.get(&actor)?.front().map(|order| &order.record)
    }
}

/// Techno+514 / Token636DC0: only remaining occurrences count. A current
/// event can still execute after the final node has been consumed.
pub(crate) fn planning_has_remaining_nodes(
    planning: &crate::sim::world::planning::PlanningState,
    actor: u64,
) -> bool {
    planning
        .paths
        .get(&actor)
        .is_some_and(|path| !path.nodes.is_empty())
}

impl Simulation {
    pub(crate) fn planning_has_remaining_nodes(&self, actor: u64) -> bool {
        planning_has_remaining_nodes(&self.planning, actor)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn start_planning_path_with_node_for_test(&mut self, actor: u64, node: u64) {
        start_planning_path_with_node_for_test(&mut self.planning, actor, node);
    }

    /// ClearScene6370B0 and TechnoLoad70BF79 discard active YR planning:
    /// `Planning__ResetState @ 0x006370B0` runs `PlanningTokenClass::Clear
    /// @ 0x00636120` on each token, frees it and zeroes AC4B84.
    /// This is a player-load boundary, separate from internal serialization.
    pub(crate) fn reset_planning_after_player_load(&mut self) {
        reset_planning_after_player_load(&mut self.planning)
    }
}

/// ClearScene6370B0 and TechnoLoad70BF79 discard active YR planning:
/// `Planning__ResetState @ 0x006370B0` runs `PlanningTokenClass::Clear
/// @ 0x00636120` on each token, frees it and zeroes AC4B84.
/// This is a player-load boundary, separate from internal serialization.
pub(crate) fn reset_planning_after_player_load(
    planning: &mut crate::sim::world::planning::PlanningState,
) {
    *planning = PlanningState::default();
}

impl Simulation {
    /// Normalize the unsaved planner in cross-crate state-only load fixtures,
    /// alongside their existing explicit Scenario RNG reset.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reset_planning_after_player_load_for_test(&mut self) {
        reset_planning_after_player_load_for_test(&mut self.planning)
    }
}

/// Normalize the unsaved planner in cross-crate state-only load fixtures,
/// alongside their existing explicit Scenario RNG reset.
#[cfg(any(test, feature = "test-support"))]
pub fn reset_planning_after_player_load_for_test(
    planning: &mut crate::sim::world::planning::PlanningState,
) {
    reset_planning_after_player_load(planning);
}

/// Give `actor` an empty, executing path, as a planned order leaves it.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn start_empty_planning_path_for_test(
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    planning.paths.insert(
        actor,
        PlanningPath {
            nodes: Vec::new(),
            pending: -1,
            loop_start: None,
            loop_changed: false,
            executing: true,
            current: None,
        },
    );
}

/// Give `actor` an executing planning path that still has a pending node.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn start_planning_path_with_node_for_test(
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
    node: u64,
) {
    planning.paths.insert(
        actor,
        PlanningPath {
            nodes: vec![node],
            pending: -1,
            loop_start: None,
            loop_changed: false,
            executing: true,
            current: None,
        },
    );
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn has_planning_path_for_test(
    planning: &crate::sim::world::planning::PlanningState,
    actor: u64,
) -> bool {
    planning.paths.contains_key(&actor)
}

impl Simulation {
    pub(crate) fn validate_planning_references(&self) -> Result<(), &'static str> {
        validate_planning_references(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &self.planning,
        )
    }
}

pub(crate) fn validate_planning_references(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
) -> Result<(), &'static str> {
    if planning.extra_house_charges.len()
        > houses
            .order()
            .len()
            .saturating_sub(planning.house_charges.len())
    {
        return Err("missing house for planning charges");
    }
    let validate_house = |record: &CommandRecord| {
        command_sender_owner(session, houses, record.house_id())
            .map(|_| ())
            .ok_or("missing planning order house")
    };
    for &actor in planning.token_slots.iter().flatten() {
        entities.get(actor).ok_or("missing planning token owner")?;
    }
    for (&actor, path) in &planning.paths {
        entities.get(actor).ok_or("missing planning actor")?;
        for record in path.current.iter().chain(
            path.nodes
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .flat_map(|id| {
                    planning
                        .nodes
                        .get(&id)
                        .and_then(|node| node.orders.get(&actor))
                        .into_iter()
                        .flatten()
                        .map(|order| &order.record)
                }),
        ) {
            validate_house(record)?;
        }
    }
    for record in &planning.pending_publication {
        validate_house(record)?;
    }
    Ok(())
}

fn planning_header(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    opcode: u8,
) -> Option<CommandRecord> {
    if !houses.contains_key(&owner) {
        return None;
    }
    let house = command_sender(session, houses, owner)?;
    CommandRecord::encode(opcode, i32::from(house), session.binary_frame() as i32, &[]).ok()
}

impl Simulation {
    pub fn encode_planning_order_record(
        &self,
        owner: InternedId,
        command: &Command,
        clicked_cell: Option<(u16, u16)>,
    ) -> Option<CommandRecord> {
        encode_planning_order_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            owner,
            command,
            clicked_cell,
        )
    }
}

pub fn encode_planning_order_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    command: &Command,
    clicked_cell: Option<(u16, u16)>,
) -> Option<CommandRecord> {
    let mut record = encode_megamission_record(entities, session, houses, owner, command)?;
    // FootClass::ClickedAction_Cell 0x004D8095..0x004D8231 passes the
    // original clicked Cell as NavComAux to Player_Send_Command 0x006FFC30.
    // The Cell resolver 0x004D806F may already have changed destination;
    // input supplies the original click separately. Semantic callers with
    // no Cell click use their supplied destination.
    // Preserve it before Execute_DoList's group spread rewrites only the
    // destination (0x0064D734). Plan event GetCoords 0x00633BC0 prefers
    // this auxiliary token, so the group retains one shared waypoint.
    let mut mission = MegaMissionRecord::decode(&record)?;
    if let MegaMissionOrder::Move { target_x, target_y }
    | MegaMissionOrder::MoveToDeck {
        target_x, target_y, ..
    }
    | MegaMissionOrder::AttackMove {
        destination:
            MegaMissionTarget::Cell {
                x: target_x,
                y: target_y,
            },
        ..
    }
    | MegaMissionOrder::Mission {
        destination:
            MegaMissionTarget::Cell {
                x: target_x,
                y: target_y,
            },
        ..
    } = mission.order
    {
        let (x, y) = clicked_cell
            .map(|(x, y)| (x as i16, y as i16))
            .unwrap_or((target_x, target_y));
        mission.auxiliary = MegaMissionTarget::Cell { x, y };
        mission.write_into(&mut record).ok()?;
    }
    record.payload_mut()[MEGAMISSION_PLANNING_OFFSET] = 1;
    Some(record)
}

/// Independent of the number of waypoints along each path and the
/// number of command records that fit in a single packet.
const PLANNING_UNIT_LIMIT: i32 = 20_000;

impl Simulation {
    /// Check the whole selection before issuing any part of a waypoint.
    pub fn planning_selection_has_capacity(&self, owner: InternedId, selected: &[u64]) -> bool {
        planning_selection_has_capacity(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            &self.planning,
            owner,
            selected,
        )
    }

    /// Deterministic capacity check for `owner`'s own planning pool without
    /// reading per-client `session.current_house()` (used by lockstep Wasm
    /// module house orders).
    pub fn planning_house_has_capacity(&self, owner: InternedId, selected: &[u64]) -> bool {
        planning_house_has_capacity(
            &self.substrate.entities,
            &self.houses,
            &self.planning,
            owner,
            selected,
        )
    }
}

/// Deterministic capacity check for `owner`'s own planning pool without
/// consulting per-client `session.current_house()`.
pub fn planning_house_has_capacity(
    entities: &EntityStore,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    selected: &[u64],
) -> bool {
    let retained = houses
        .index_of(owner)
        .map_or(0, |index| planning.charge(index));
    let additional = selected
        .iter()
        .filter(|actor| {
            entities.contains(**actor)
                && planning
                    .paths
                    .get(*actor)
                    .is_none_or(|path| path.nodes.is_empty())
        })
        .count();
    additional <= PLANNING_UNIT_LIMIT.saturating_sub(retained).max(0) as usize
}

/// Count retained plans and selected units without a path. Extending an
/// existing path costs no additional slot. The retained count also tracks
/// the original planner's independent prune, delete and connect behavior.
pub fn planning_selection_has_capacity(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    selected: &[u64],
) -> bool {
    if session.has_custom_control_grants() {
        let Some(authority) = local_planning_authority(session, houses, owner) else {
            return false;
        };
        // Tally the fresh actors of each permitted house before queuing any.
        let mut fresh: smallvec::SmallVec<[i32; 128]> =
            smallvec::smallvec![0; houses.order().len()];
        for &actor in selected {
            if !authority.permits(entities, interner, session, houses, actor)
                || planning
                    .paths
                    .get(&actor)
                    .is_some_and(|path| !path.nodes.is_empty())
            {
                continue;
            }
            let Some(index) = entities
                .get(actor)
                .and_then(|entity| houses.index_of(entity.owner()))
            else {
                return false;
            };
            fresh[index] = fresh[index].saturating_add(1);
            if planning.charge(index).saturating_add(fresh[index]) > PLANNING_UNIT_LIMIT {
                return false;
            }
        }
        return true;
    }
    let player = session.current_house().unwrap_or(owner);
    planning_house_has_capacity(entities, houses, planning, player, selected)
}

impl Simulation {
    /// `Planning__ValidateHomogeneousSelection @ 0x00639040`, which LeftUp
    /// runs at 0x004ABF78 before the capacity check 0x00639130. The first
    /// selected Techno's token is the reference, and every selected object must
    /// be a Techno whose token matches it under 0x00639E30: neither has a node,
    /// or each owner is a member of the other's tail node. An empty selection
    /// is admitted. A selection with no Techno is refused without a message.
    pub fn planning_selection_check(&self, selected: &[u64]) -> PlanningSelectionCheck {
        planning_selection_check(&self.substrate.entities, &self.planning, selected)
    }
}

/// `Planning__ValidateHomogeneousSelection @ 0x00639040`, which LeftUp
/// runs at 0x004ABF78 before the capacity check 0x00639130. The first
/// selected Techno's token is the reference, and every selected object must
/// be a Techno whose token matches it under 0x00639E30: neither has a node,
/// or each owner is a member of the other's tail node. An empty selection
/// is admitted. A selection with no Techno is refused without a message.
pub fn planning_selection_check(
    entities: &EntityStore,
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
) -> PlanningSelectionCheck {
    let is_techno = |id: &u64| entities.contains(*id);
    if selected.is_empty() {
        return PlanningSelectionCheck::Admit;
    }
    let Some(&first) = selected.iter().find(|id| is_techno(id)) else {
        return PlanningSelectionCheck::Refuse;
    };
    let compatible = |actor: u64| match (
        planning_tail_node(planning, first),
        planning_tail_node(planning, actor),
    ) {
        (None, None) => true,
        (Some(reference), Some(tail)) => {
            reference.orders.contains_key(&actor) && tail.orders.contains_key(&first)
        }
        _ => false,
    };
    if selected
        .iter()
        .all(|&actor| is_techno(&actor) && compatible(actor))
    {
        PlanningSelectionCheck::Admit
    } else {
        PlanningSelectionCheck::Heterogeneous
    }
}

impl Simulation {
    pub fn encode_plan_commit_record(&self, owner: InternedId) -> Option<CommandRecord> {
        encode_plan_commit_record(&self.session, &self.houses, owner)
    }
}

pub fn encode_plan_commit_record(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
) -> Option<CommandRecord> {
    // Event constructor4C66C0: header only, no route packet.
    planning_header(session, houses, owner, 0x2b)
}

/// One Planning Mode edit a Wasm module's house order makes (RFC 0001
/// appendix 8.3 commands 28 `PlanWaypoint`, 29 `PlanConnect` and 30
/// `PlanCommit`): the click, waypoint click and Planning Mode exit of the
/// house's player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HousePlanningEdit {
    /// A waypoint: the player command the click in Planning Mode would
    /// send for one unit, its target the waypoint.
    Waypoint(Command),
    /// A click on a waypoint the house planned (cell or object), for one
    /// unit: the connect 0x2A.
    Connect {
        actor: u64,
        target: MegaMissionTarget,
    },
    /// Leaving Planning Mode: the commit 0x2B.
    Commit,
}

/// The PlanMgr record of `edit` for computer house `owner`, as its player's
/// input encodes it: a waypoint is the MEGAMISSION with planning flag 1 and
/// the target as NavComAux ([`encode_planning_order_record`] with no clicked
/// cell), a connect names the unit and the waypoint's target, a commit is a
/// bare header. The sender byte is the house's own command source, stamped
/// with the current frame. `None` where the house has no source of its own
/// (custom control grants, or players sharing houses without one for it),
/// or the command is not one a waypoint takes.
pub fn encode_house_planning_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    edit: &HousePlanningEdit,
) -> Option<CommandRecord> {
    let source = house_planning_source(session, houses, owner)?;
    let mut record = match edit {
        HousePlanningEdit::Waypoint(command) => {
            encode_planning_order_record(entities, session, houses, owner, command, None)?
        }
        HousePlanningEdit::Connect { actor, target } => {
            entities.get(*actor)?;
            let mut record = planning_header(session, houses, owner, 0x2a)?;
            let (value, kind) = MegaMissionTarget::Object {
                id: i32::try_from(*actor).ok()?,
            }
            .token()
            .ok()?;
            record.payload_mut()[0..4].copy_from_slice(&value.to_le_bytes());
            record.payload_mut()[4] = kind;
            let (value, kind) = target.order_token().ok()?;
            record.payload_mut()[5..9].copy_from_slice(&value.to_le_bytes());
            record.payload_mut()[9] = kind;
            record
        }
        HousePlanningEdit::Commit => encode_plan_commit_record(session, houses, owner)?,
    };
    record.set_house_id(source);
    Some(record)
}

/// The command source a house's own records carry: its index, unless
/// players share houses, then the source that controls it alone. `None`
/// under custom control grants, whose sources are the players'.
pub fn house_planning_source(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
) -> Option<i8> {
    if session.has_custom_control_grants() {
        return None;
    }
    let index = houses.index_of(owner)?;
    let mut matches = session
        .network_sources(houses.order().len())
        .filter(|&(_, house)| house == index);
    let (source, _) = matches.next()?;
    matches.next().is_none().then_some(source)
}

/// A PlanMgr record as appendix 8.3 numbers it, for `Commanded`,
/// `OrderRefused` and `CommandAllowed`: an append (planning flag 1) is 28
/// `PlanWaypoint` on its unit, a connect 29 `PlanConnect` on its unit, both
/// with the waypoint's target, and a commit 30 `PlanCommit` for the house.
/// A path's own dispatch (flag 2) and a node delete have no number.
pub(crate) fn planning_record_request(
    record: &CommandRecord,
) -> Option<(i32, Option<u64>, MegaMissionTarget)> {
    match record.opcode() {
        0x2b => Some((30, None, MegaMissionTarget::Null)),
        0x2a => {
            let actor = planning_record_actor(record)?;
            Some((29, Some(actor), read_edit_target(record, 5)?.0))
        }
        MEGAMISSION_OPCODE if MegaMissionRecord::planning_flag(record) == Some(1) => {
            let actor = planning_record_actor(record)?;
            let target = planning_record_target(record).unwrap_or(MegaMissionTarget::Null);
            Some((28, Some(actor), target))
        }
        _ => None,
    }
}

impl Simulation {
    /// A house order's `PlanConnect` (RFC 0001 6g) when it executes, as its
    /// player's click on a waypoint: Planning__GetInvalidNodeReason
    /// 0x0063AC70 must admit the house's node at the target for the listed
    /// units (no unit already loops, each is on that node's path, and the
    /// node is neither its last nor its second-to-last), and 0x0063AD50
    /// widens them to their tail groups, one 0x2A each. Checked here, not
    /// at issue, since a module issues a path's waypoints and its connect
    /// in one frame. `None` for any other order; `Some(Err(()))` where the
    /// player's click would not connect.
    pub fn house_connect_group(
        &self,
        order: &[CommandEnvelope],
    ) -> Option<Result<Vec<CommandEnvelope>, ()>> {
        let first = order.first()?;
        let mut actors = Vec::with_capacity(order.len());
        let mut destination = None;
        for command in order {
            let Command::PlanningRecord { record } = &command.payload else {
                return None;
            };
            if record.opcode() != 0x2a {
                return None;
            }
            actors.push(planning_record_actor(record)?);
            destination = Some(read_edit_target(record, 5)?);
        }
        let owner = first.owner;
        let (target, level) = destination?;
        let node = planning_surface_coords(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            target,
            level,
        )
        .and_then(|coord| {
            planning_node_at_coords(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                &self.planning,
                owner,
                coord,
                level,
                PlanningAuthority::Stock,
            )
        });
        let Some(node) = node else {
            return Some(Err(()));
        };
        let connected = planning_connect_actors(&self.planning, &actors);
        if planning_invalid_node_reason(&self.planning, &connected, node).is_some() {
            return Some(Err(()));
        }
        Some(
            connected
                .into_iter()
                .map(|actor| {
                    let mut record = encode_house_planning_record(
                        &self.substrate.entities,
                        &self.session,
                        &self.houses,
                        owner,
                        &HousePlanningEdit::Connect { actor, target },
                    )?;
                    if level.is_some() {
                        let (value, kind) = self.planning.nodes[&node].edit_token()?;
                        record.payload_mut()[5..9].copy_from_slice(&value.to_le_bytes());
                        record.payload_mut()[9] = kind;
                    }
                    Some(CommandEnvelope::new(
                        owner,
                        first.execute_tick,
                        Command::PlanningRecord { record },
                    ))
                })
                .collect::<Option<Vec<_>>>()
                .ok_or(()),
        )
    }
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn encode_plan_connect_record(
        &self,
        owner: InternedId,
        actor_id: u64,
        cell: (u16, u16),
    ) -> Option<CommandRecord> {
        encode_plan_connect_record(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.planning,
            owner,
            actor_id,
            cell,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn encode_plan_connect_record(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    actor_id: u64,
    cell: (u16, u16),
) -> Option<CommandRecord> {
    entities.get(actor_id)?;
    let node = planning_node_id_at_cell(
        entities,
        voxel_anims,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        owner,
        cell,
    )?;
    planning_connect_record_to_node(entities, session, houses, planning, owner, actor_id, node)
}

impl Simulation {
    pub fn encode_plan_connect_record_at_screen(
        &self,
        owner: InternedId,
        actor_id: u64,
        point: [i32; 2],
    ) -> Option<CommandRecord> {
        encode_plan_connect_record_at_screen(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.planning,
            owner,
            actor_id,
            point,
        )
    }
}

pub fn encode_plan_connect_record_at_screen(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    actor_id: u64,
    point: [i32; 2],
) -> Option<CommandRecord> {
    let node = planning_input_node_at_screen(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        owner,
        Some(actor_id),
        point,
    )?;
    planning_connect_record_to_node(entities, session, houses, planning, owner, actor_id, node)
}

fn planning_connect_record_to_node(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    actor_id: u64,
    node: u64,
) -> Option<CommandRecord> {
    entities.get(actor_id)?;
    let mut record = planning_header(session, houses, owner, 0x2a)?;
    let (value, kind) = MegaMissionTarget::Object {
        id: i32::try_from(actor_id).ok()?,
    }
    .token()
    .ok()?;
    record.payload_mut()[0..4].copy_from_slice(&value.to_le_bytes());
    record.payload_mut()[4] = kind;
    let (value, kind) = planning.nodes[&node].edit_token()?;
    record.payload_mut()[5..9].copy_from_slice(&value.to_le_bytes());
    record.payload_mut()[9] = kind;
    Some(record)
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn encode_plan_node_delete_record(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    cell: (u16, u16),
) -> Option<CommandRecord> {
    let node = planning_node_id_at_cell(
        entities,
        voxel_anims,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        owner,
        cell,
    )?;
    planning_delete_record_for_node(session, houses, planning, owner, node)
}

impl Simulation {
    /// `Planning__QueueNodeDeleteEvent @ 0x00637D00`, which Delete
    /// (`0x00731A10`) reaches with the retained highlight AC4BF0: a 0x2C
    /// event naming the node's first member event target.
    pub fn encode_plan_node_delete_record_for_node(
        &self,
        owner: InternedId,
        node: u64,
    ) -> Option<CommandRecord> {
        encode_plan_node_delete_record_for_node(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            &self.planning,
            owner,
            node,
        )
    }
}

/// `Planning__QueueNodeDeleteEvent @ 0x00637D00`, which Delete
/// (`0x00731A10`) reaches with the retained highlight AC4BF0: a 0x2C
/// event naming the node's first member event target.
pub fn encode_plan_node_delete_record_for_node(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    node: u64,
) -> Option<CommandRecord> {
    let authority = local_planning_authority(session, houses, owner)?;
    if !planning_node_exists(planning, node)
        || !planning_can_edit_node(
            entities, interner, session, houses, planning, node, authority,
        )
    {
        return None;
    }
    planning_delete_record_for_node(session, houses, planning, owner, node)
}

fn planning_delete_record_for_node(
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    node: u64,
) -> Option<CommandRecord> {
    let mut record = planning_header(session, houses, owner, 0x2c)?;
    let (value, kind) = planning.nodes[&node].edit_token()?;
    record.payload_mut()[0..4].copy_from_slice(&value.to_le_bytes());
    record.payload_mut()[4] = kind;
    Some(record)
}

impl Simulation {
    /// Use the last assigned move cell for the next formation match.
    /// The shared waypoint marker can be far from this member's place.
    pub fn planning_move_destination(&self, actor: u64) -> Option<(i16, i16)> {
        let order = planning_tail_node(&self.planning, actor)?.order(actor)?;
        match MegaMissionRecord::decode_planned(order)?.0.order {
            MegaMissionOrder::Move { target_x, target_y }
            | MegaMissionOrder::MoveToDeck {
                target_x, target_y, ..
            } => Some((target_x, target_y)),
            MegaMissionOrder::AttackMove {
                destination: MegaMissionTarget::Cell { x, y },
                ..
            } => Some((x, y)),
            _ => None,
        }
    }

    pub fn planning_paths(&self, owner: InternedId) -> Vec<PlanningPathView> {
        planning_paths(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            &self.planning,
            owner,
        )
    }
}

pub fn planning_paths(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
) -> Vec<PlanningPathView> {
    planning
        .paths
        .iter()
        .filter(|(actor, path)| {
            entities
                .get(**actor)
                .is_some_and(|entity| entity.owner() == owner)
                && !path.nodes.is_empty()
        })
        .map(|(&actor_id, path)| PlanningPathView {
            actor_id,
            cells: path
                .nodes
                .iter()
                .filter_map(|id| {
                    planning_node_coords(
                        entities,
                        voxel_anims,
                        terrain_objects,
                        terrain,
                        planning,
                        *id,
                    )
                    .and_then(coord_cell)
                })
                .collect(),
            loop_start: path.loop_start,
            editing: path.pending >= 0 || path.loop_changed,
        })
        .collect()
}

impl Simulation {
    /// PlanMgr63B150 and node63CAE0 traverse shared nodes before actor links.
    /// Association634CC0/634E10 groups predecessor records by their live XYZ;
    /// the first remaining occurrence of a node supplies each actor's index.
    ///
    /// Only the presentation and input ask this. A target read looks its
    /// cell up, which stamps the fallback CellClass on a miss; the stamp
    /// stays private to the query, so drawing cannot change the simulation.
    /// `hovered_node` is PlanMgr's AC4CCC ([`Self::planning_hover_node`]) and
    /// `retained_highlighted_node` its AC4BF0; both are local input state. A
    /// node that no longer exists draws neither: each node destructor
    /// (0x00637640, 0x006340B0, 0x00633D30, 0x0063D9C0) clears both globals.
    pub fn planning_draw_graph(
        &self,
        viewer: InternedId,
        hovered_node: Option<u64>,
        retained_highlighted_node: Option<u64>,
    ) -> PlanningDrawGraph {
        planning_draw_graph(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            &self.planning,
            viewer,
            hovered_node,
            retained_highlighted_node,
        )
    }
}

/// PlanMgr63B150 and node63CAE0 traverse shared nodes before actor links.
/// Association634CC0/634E10 groups predecessor records by their live XYZ;
/// the first remaining occurrence of a node supplies each actor's index.
///
/// Only the presentation and input ask this. A target read looks its
/// cell up, which stamps the fallback CellClass on a miss; the stamp
/// stays private to the query, so drawing cannot change the simulation.
/// `hovered_node` is PlanMgr's AC4CCC ([`planning_hover_node`]) and
/// `retained_highlighted_node` its AC4BF0; both are local input state. A
/// node that no longer exists draws neither: each node destructor
/// (0x00637640, 0x006340B0, 0x00633D30, 0x0063D9C0) clears both globals.
pub fn planning_draw_graph(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    planning: &crate::sim::world::planning::PlanningState,
    viewer: InternedId,
    hovered_node: Option<u64>,
    retained_highlighted_node: Option<u64>,
) -> PlanningDrawGraph {
    effective_shared_cell_dummy(terrain, shared_cell_dummy).detached(|| {
        build_planning_draw_graph(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            planning,
            viewer,
            hovered_node,
            retained_highlighted_node,
        )
    })
}

/// Most actors get a token at spawn, even if they never have a plan.
/// Only Deliberate can draw from that token alone. Check token membership
/// later, once we know which actors actually need a full row.
fn planning_draw_candidates(entities: &EntityStore, planning: &PlanningState) -> Vec<u64> {
    let mut ids: Vec<_> = entities
        .selected_or_on_mission_ids(crate::sim::mission::MissionType::Deliberate)
        .collect();
    if !planning.paths.is_empty() {
        ids.extend(
            planning
                .paths
                .iter()
                .filter_map(|(&actor, path)| {
                    (!path.nodes.is_empty() || path.current.is_some()).then_some(actor)
                }),
        );
        ids.sort_unstable();
        ids.dedup();
    }
    ids
}

fn build_planning_draw_graph(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    viewer: InternedId,
    hovered_node: Option<u64>,
    retained_highlighted_node: Option<u64>,
) -> PlanningDrawGraph {
    let custom = session.has_custom_control_grants();
    let control = control_projection(session, houses);
    let entity_visible = |actor: u64, entity: &crate::sim::game_entity::GameEntity| {
        alliances.is_allied(interner, entity.owner(), viewer)
            || (custom
                && control.can_order(entity.owner())
                && techno_select_admits(entities, session, houses, actor))
    };
    let visible = |actor: u64| {
        entities
            .get(actor)
            .is_some_and(|entity| entity_visible(actor, entity))
    };
    let record_coord = |record: &CommandRecord| {
        planning_record_coords(entities, voxel_anims, terrain_objects, terrain, record)
    };
    // The shared marker is the click target for editing. Each controlled
    // unit's route and green dot use its own assigned cell instead.
    let formation_slot = |node: &PlanningNode, actor: u64, owner: InternedId| {
        if !node.formation || !control.can_order_from(owner, viewer) {
            return None;
        }
        let target @ MegaMissionTarget::Cell { .. } =
            read_target(node.order(actor)?, MEGAMISSION_DESTINATION_VALUE_OFFSET)?
        else {
            return None;
        };
        planning_target_coords(entities, voxel_anims, terrain_objects, terrain, target)
    };
    let route_point = |node: &PlanningNode, actor: u64, owner| {
        formation_slot(node, actor, owner).or_else(|| node.order(actor).and_then(record_coord))
    };
    let mut nodes = Vec::new();
    let mut formation_slots = Vec::new();
    let mut marked = crate::util::lookup_hash::LookupSet::default();
    for node in planning.nodes.values() {
        let mut members: Vec<_> = node.live_members.values().copied().collect();
        if custom {
            members.retain(|&actor| visible(actor));
        }
        let Some(&head) = members.first() else {
            continue;
        };
        if !visible(head) {
            continue;
        }
        let Some(coord) = planning_node_coords(
            entities,
            voxel_anims,
            terrain_objects,
            terrain,
            planning,
            node.id,
        ) else {
            continue;
        };
        let Some(marker_owner) = planning_actor_house(entities, session, houses, head) else {
            continue;
        };
        let mut head_index = 0;
        let mut incoming = Vec::<PlanningDrawSegment>::new();
        let mut groups = LookupMap::default();
        let mut loop_segment: Option<PlanningDrawSegment> = None;
        for &actor in &members {
            let path = &planning.paths[&actor];
            let index = path
                .nodes
                .iter()
                .position(|&id| id == node.id)
                .expect("each live member holds this node on its path");
            if actor == head {
                head_index = index;
            }
            let Some(owner) = planning_actor_house(entities, session, houses, actor) else {
                continue;
            };
            let slot = formation_slot(node, actor, owner);
            if let Some(point) = slot
                && marked.insert(point)
            {
                formation_slots.push(point);
            }
            let target = slot.unwrap_or(coord);
            // Only identical legs can share a stroke. Units can fan out
            // from one click or converge from different formation slots.
            let mut add_leg = |source, bright| {
                let key = (source, target);
                if let Some(&group) = groups.get(&key) {
                    // 635A40 chooses the first committed member; otherwise
                    // the final eligible member supplies the bright color.
                    let segment: &mut PlanningDrawSegment = &mut incoming[group];
                    if segment.bright {
                        segment.owner = owner;
                        segment.bright = bright;
                    }
                } else {
                    groups.insert(key, incoming.len());
                    incoming.push(PlanningDrawSegment {
                        source,
                        target,
                        owner,
                        bright,
                    });
                }
            };
            let previous = path.nodes[(index + path.nodes.len() - 1) % path.nodes.len()];
            if path.nodes.last() != Some(&previous)
                && let Some(source) = route_point(&planning.nodes[&previous], actor, owner)
            {
                add_leg(source, path.pending != -1 && index as i32 >= path.pending);
            }
            if path.loop_start == Some(index)
                && let Some(last) = path.nodes.last().and_then(|id| planning.nodes.get(id))
                && let Some(source) = route_point(last, actor, owner)
            {
                if node.formation || last.formation {
                    // Closing a formation patrol can take several distinct legs.
                    add_leg(source, path.loop_changed);
                } else if let Some(segment) = &mut loop_segment {
                    if segment.bright {
                        segment.owner = owner;
                        segment.bright = path.loop_changed;
                    }
                } else {
                    loop_segment = Some(PlanningDrawSegment {
                        source,
                        target,
                        owner,
                        bright: path.loop_changed,
                    });
                }
            }
        }
        // 6349B0 suppresses a separate loop stroke when an incoming group
        // already resolves to the first looping member's predecessor XYZ.
        if loop_segment
            .as_ref()
            .is_some_and(|segment| groups.contains_key(&(segment.source, segment.target)))
        {
            loop_segment = None;
        }
        let first_path = &planning.paths[&head];
        let marker_bright = !incoming.is_empty()
            || (first_path.pending != -1 && head_index as i32 >= first_path.pending);
        nodes.push(PlanningDrawNode {
            id: node.id,
            coord,
            members,
            incoming,
            loop_segment,
            marker_owner,
            marker_bright,
            badge: node.order(head).and_then(planning_badge),
        });
    }
    let mut actors = Vec::new();
    use crate::sim::mission::MissionType;
    for actor_id in planning_draw_candidates(entities, planning) {
        let Some((entity, hot)) = entities.get_with_hot(actor_id) else {
            continue;
        };
        let path = (!planning.paths.is_empty())
            .then(|| planning.paths.get(&actor_id))
            .flatten();
        let has_nodes = path.is_some_and(|path| !path.nodes.is_empty());
        // The last waypoint leaves the queue before the actor reaches it.
        // Only the staged order still identifies that leg.
        let staged_target = path
            .filter(|path| path.nodes.is_empty())
            .and_then(|path| path.current.as_ref())
            .and_then(record_coord);
        let is_deliberate = hot.mission().current().known() == Some(MissionType::Deliberate)
            || hot.mission().queued().known() == Some(MissionType::Deliberate);
        let selected = hot.is_selected();
        if !has_nodes && staged_target.is_none() && !selected && !is_deliberate {
            continue;
        }
        if !entity_visible(actor_id, entity) {
            continue;
        }
        let owner = planning_owner_house(session, houses, entity.owner());
        let actor_coord = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            hot.status().on_bridge(),
            terrain,
        );
        // While a unit with a planning token waits for a popped planned order
        // to begin, show that pending leg alone (even if it was the last node
        // or the unit is unselected).
        if is_deliberate && (path.is_some() || planning.token_positions.contains_key(&actor_id)) {
            let popped = path.and_then(|path| path.current.as_ref());
            let target = popped.and_then(record_coord).unwrap_or(actor_coord);
            actors.push(PlanningDrawActor {
                actor_id,
                owner,
                connection: None,
                badge: None,
                current_leg: Some(PlanningDrawSegment {
                    source: actor_coord,
                    target,
                    owner,
                    bright: false,
                }),
                current_badge: popped.and_then(planning_badge),
                mega_leg: None,
                mega_badge: None,
                marker_only: None,
            });
            continue;
        }
        let mission = hot.mission().effective().known();
        // Suppress idle Guard and idle AreaGuard. Active missions draw their
        // current leg for both planned units and selected units with no
        // queued waypoints so Planning Mode shows where selected units are
        // headed.
        let area_guard_idle = mission == Some(MissionType::AreaGuard)
            && (entity.category().is_structure()
                || (entity.navigation.nav_com().is_none()
                    && hot.attack_target().target().is_none()));
        let draw_action =
            mission != Some(MissionType::Guard) && !area_guard_idle && (has_nodes || selected);
        let destination = (draw_action || staged_target.is_some())
            .then(|| {
                crate::sim::movement::ground_pose::current_destination_coords(
                    entity,
                    entities,
                    voxel_anims,
                    terrain_objects,
                    terrain,
                )
            })
            .flatten();
        // A replacement order can leave an empty token behind. Only show
        // the staged leg while the destination still matches.
        // With no order, the destination query falls back to the actor's
        // position. At arrival that can equal the last waypoint exactly.
        let staged_draw = staged_target.is_some()
            && destination == staged_target
            && if mission == Some(MissionType::Attack) {
                hot.attack_target().target().is_some()
            } else {
                !entity.category().is_structure()
                    && (entity.navigation.nav_com_aux().is_some()
                        || entity.navigation.nav_com().is_some())
            };
        if !draw_action && !staged_draw && !has_nodes {
            continue;
        }
        let current_leg = destination.map(|target| PlanningDrawSegment {
            source: actor_coord,
            target,
            owner,
            bright: false,
        });
        let (has_mega_target, mega_target) = entity.seldom.mega_mission.planning_draw_target();
        let in_limbo = hot.status().in_limbo();
        let marker_only = if in_limbo {
            current_leg.as_ref().map(|leg| leg.target)
        } else {
            None
        };
        if let Some(coord) = marker_only {
            actors.push(PlanningDrawActor {
                actor_id,
                owner,
                connection: None,
                badge: None,
                current_leg: None,
                current_badge: None,
                mega_leg: None,
                mega_badge: None,
                marker_only: Some(coord),
            });
            continue;
        }
        let mega_leg = current_leg
            .as_ref()
            .filter(|_| has_mega_target)
            .and_then(|leg| {
                let target = planning_mega_target_coords(
                    entities,
                    voxel_anims,
                    terrain_objects,
                    terrain,
                    mega_target?,
                )?;
                Some(PlanningDrawSegment {
                    source: leg.target,
                    target,
                    owner,
                    bright: false,
                })
            });
        let current_badge = if current_leg.is_some() {
            if entity.seldom.mega_mission.is_attack_move() && !has_mega_target {
                Some(PlanningBadgeKind::AttackMove)
            } else if mission == Some(MissionType::AreaGuard) {
                Some(PlanningBadgeKind::AreaGuard)
            } else {
                None
            }
        } else {
            None
        };
        let mega_badge = (mega_leg.is_some() && entity.seldom.mega_mission.is_attack_move())
            .then_some(PlanningBadgeKind::AttackMove);
        let first = path
            .and_then(|path| path.nodes.first())
            .and_then(|id| planning.nodes.get(id));
        let first_slot = first.and_then(|node| formation_slot(node, actor_id, owner));
        let (connection, badge) = if let Some(path) = path
            && (first_slot.is_some() || !has_mega_target || current_leg.is_none())
            && let Some(record) = first.and_then(|node| node.order(actor_id))
            && let Some(target) = first_slot.or_else(|| record_coord(record))
        {
            let planned_source = if first_slot.is_some() {
                actor_coord
            } else {
                current_leg.as_ref().map_or(actor_coord, |leg| leg.target)
            };
            (
                Some(PlanningDrawSegment {
                    source: planned_source,
                    target,
                    owner,
                    bright: path.pending == 0,
                }),
                planning_badge(record),
            )
        } else {
            (None, None)
        };
        if current_leg.is_none() && mega_leg.is_none() && connection.is_none() {
            continue;
        }
        actors.push(PlanningDrawActor {
            actor_id,
            owner,
            connection,
            badge,
            current_leg,
            current_badge,
            mega_leg,
            mega_badge,
            marker_only: None,
        });
    }
    //63B2F0 draws retained/hover rectangles independently of the allied
    // node drawing pass.63D650 likewise checks full node membership.
    let hovered_node = hovered_node.filter(|id| planning.nodes.contains_key(id));
    let highlighted_node = retained_highlighted_node.filter(|id| planning.nodes.contains_key(id));
    PlanningDrawGraph {
        nodes,
        actors,
        formation_slots,
        highlighted_node,
        hovered_coord: hovered_node.and_then(|id| {
            planning_node_coords(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                id,
            )
        }),
        highlighted_coord: highlighted_node.and_then(|id| {
            planning_node_coords(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                id,
            )
        }),
        highlighted_members: highlighted_node
            .into_iter()
            .flat_map(|id| planning.nodes[&id].live_members.values().copied())
            .collect(),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn planning_node_at_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    cell: (u16, u16),
) -> bool {
    planning_node_id_at_cell(
        entities,
        voxel_anims,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        owner,
        cell,
    )
    .is_some()
}

impl Simulation {
    /// Eligibility on entering a node. The client retains an admitted
    /// hover across selection changes until the cursor leaves that node.
    pub fn planning_hover_node(
        &self,
        owner: InternedId,
        selected: &[u64],
        point: [i32; 2],
    ) -> Option<u64> {
        planning_hover_node(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.planning,
            owner,
            selected,
            point,
        )
    }
}

/// On first hover, the original game tests the
/// first node before the owner check; here we find the first editable node.
pub fn planning_hover_node(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    selected: &[u64],
    point: [i32; 2],
) -> Option<u64> {
    planning_input_node_at_screen(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        owner,
        selected.first().copied(),
        point,
    )
    .filter(|&node| planning_invalid_node_reason(planning, selected, node).is_none())
}

impl Simulation {
    /// Whether a node id still names a node. Input keeps AC4CCC/AC4BF0 as
    /// ids, which node ids never reuse within one planner.
    pub fn planning_node_exists(&self, node: u64) -> bool {
        planning_node_exists(&self.planning, node)
    }
}

/// Whether a node id still names a node. Input keeps AC4CCC/AC4BF0 as
/// ids, which node ids never reuse within one planner.
pub fn planning_node_exists(
    planning: &crate::sim::world::planning::PlanningState,
    node: u64,
) -> bool {
    planning.nodes.contains_key(&node)
}

/// Planning__GetInvalidNodeReason 0x0063AC70 over the selection in order.
/// The first object holding a token (Techno+0x514, whatever its owner)
/// refuses with 1 when its loop is set (token+0x94), 5 when its path lacks
/// the node, and 2 or 3 when the node is its last or second-to-last.
/// FindItemIndex (vt+0x10) answers the first occurrence.
fn planning_invalid_node_reason(
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
    node: u64,
) -> Option<u8> {
    for path in selected
        .iter()
        .filter_map(|actor| planning.paths.get(actor))
        .filter(|path| !path.nodes.is_empty())
    {
        if path.loop_start.is_some() {
            return Some(1);
        }
        let Some(index) = path.nodes.iter().position(|id| *id == node) else {
            return Some(5);
        };
        if index + 1 == path.nodes.len() {
            return Some(2);
        }
        if index + 2 == path.nodes.len() {
            return Some(3);
        }
    }
    None
}

impl Simulation {
    /// Selection gate for a newly hit, editable node.
    pub fn planning_accepts_hover(&self, selected: &[u64], node: u64) -> bool {
        planning_invalid_node_reason(&self.planning, selected, node).is_none()
    }

    /// PlanMgr 0x0063A8E0 on the left release: a node under it that 63AC70
    /// refuses consumes the release (0x0063AA65..0x0063AA7E), which then
    /// neither connects nor orders.
    pub fn planning_release_refused(&self, selected: &[u64], point: [i32; 2]) -> bool {
        planning_release_refused(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.planning,
            selected,
            point,
        )
    }
}

/// PlanMgr 0x0063A8E0 on the left release: a node under it that 63AC70
/// refuses consumes the release (0x0063AA65..0x0063AA7E), which then
/// neither connects nor orders.
pub fn planning_release_refused(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
    point: [i32; 2],
) -> bool {
    planning_input_refusal_node(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        selected,
        point,
    )
    .is_some_and(|node| planning_invalid_node_reason(planning, selected, node).is_some())
}

impl Simulation {
    /// PlanMgr 0x0063A5A0, which ScrollClass's left press (0x00693187) runs
    /// ahead of the capture. A node under the press that 63AC70 refuses
    /// answers InvalidNode; an admitted node passes. With no node hit,
    /// 0x00639DA0 walks the selection in order: the first object that is not
    /// a Techno answers NoUnknowns, the first Techno that cannot use waypoints
    /// answers by WhatAmI (Aircraft, Building, else NoUnknowns).
    /// TechnoClass::CanUseWaypoint 0x0070F070 asks the type (vt+0xA0):
    /// AircraftType 0x0041CB50 and BuildingType 0x00465910 answer false, and
    /// Infantry and Unit types jump to the base 0x00711E80, true.
    pub fn planning_press_refusal(
        &self,
        selected: &[u64],
        point: [i32; 2],
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Option<PlanningPressRefusal> {
        if let Some(node) = planning_input_refusal_node(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.planning,
            selected,
            point,
        ) {
            return planning_invalid_node_reason(&self.planning, selected, node)
                .map(|_| PlanningPressRefusal::InvalidNode);
        }
        self.planning_selection_refusal(selected, rules)
    }

    /// Selection check shared by tactical clicks away from nodes and the radar.
    pub fn planning_selection_refusal(
        &self,
        selected: &[u64],
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Option<PlanningPressRefusal> {
        selected.iter().find_map(|&id| {
            let entity = self.substrate.entities.get(id)?;
            match entity.category() {
                EntityCategory::Aircraft => {
                    let allowed = rules.is_some_and(|rules| {
                        self.flight_panel(id, rules).is_some()
                            || self
                                .interner
                                .object_type(entity.type_ref(), rules)
                                .is_some_and(|object| {
                                    object.can_use_waypoint(
                                        rules.general.extended_aircraft_missions,
                                        rules.phobos() && rules.general.building_waypoints,
                                    )
                                })
                    });
                    (!allowed).then_some(PlanningPressRefusal::NoAircraft)
                }
                EntityCategory::Structure => {
                    let allowed = rules
                        .is_some_and(|rules| rules.phobos() && rules.general.building_waypoints);
                    (!allowed).then_some(PlanningPressRefusal::NoBuildings)
                }
                EntityCategory::Unit | EntityCategory::Infantry => None,
            }
        })
    }
}

fn local_planning_authority(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
) -> Option<PlanningAuthority> {
    if session.has_custom_control_grants() {
        local_grant_source(session, houses)
            .filter(|&(_, primary)| primary == owner)
            .map(PlanningAuthority::Source)
    } else {
        Some(PlanningAuthority::Stock)
    }
}

fn planning_input_refusal_node(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
    point: [i32; 2],
) -> Option<u64> {
    if session.has_custom_control_grants() {
        let owner = control_projection(session, houses).local_command_house()?;
        planning_input_node_at_screen(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            houses,
            terrain,
            planning,
            owner,
            selected.first().copied(),
            point,
        )
    } else {
        planning_node_id_at_screen(
            entities,
            voxel_anims,
            terrain_objects,
            session,
            houses,
            terrain,
            planning,
            None,
            point,
        )
    }
}

impl Simulation {
    /// Find an editable node before collecting the current selection.
    pub fn planning_input_node_at_screen(
        &self,
        owner: InternedId,
        actor: Option<u64>,
        point: [i32; 2],
    ) -> Option<u64> {
        planning_input_node_at_screen(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.planning,
            owner,
            actor,
            point,
        )
    }
}

/// Find an editable node before collecting the current selection.
pub fn planning_input_node_at_screen(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    actor: Option<u64>,
    point: [i32; 2],
) -> Option<u64> {
    let authority = local_planning_authority(session, houses, owner)?;
    match authority {
        PlanningAuthority::Stock => planning_node_id_at_screen(
            entities,
            voxel_anims,
            terrain_objects,
            session,
            houses,
            terrain,
            planning,
            Some(owner),
            point,
        ),
        PlanningAuthority::Source(_) => {
            if actor.is_some_and(|id| !authority.permits(entities, interner, session, houses, id)) {
                return None;
            }
            let group = actor
                .and_then(|id| entities.get(id))
                .map_or(owner, |entity| entity.owner());
            let hit = planning_node_id_at_screen_if(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                point,
                |node| {
                    planning_can_edit_node(
                        entities, interner, session, houses, planning, node, authority,
                    )
                },
            )?;
            let coord = planning_node_coords(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                hit,
            )?;
            planning_node_at_coords(
                entities,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                houses,
                terrain,
                planning,
                group,
                coord,
                planning.nodes[&hit].deck_level(),
                authority,
            )
        }
    }
}

/// `None` hit-tests every house's nodes, as the press and release
/// loops over AC4B34 do (0x0063A5A0, 0x0063A8E0). The box is
/// `PlanningNodeClass::GetSurfacePoint @ 0x00634400`'s point, the 8x8
/// `Rect_CenteredSquare @ 0x00634510` grown by 4 (`Rect_Inflate_Uniform
/// @ 0x006357D0`), tested half-open (0x0063DB20); the press's AC4CCC
/// test builds the same 8x8 with `GetSurfaceRect @ 0x006345A0`.
pub fn planning_node_id_at_screen(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: Option<InternedId>,
    point: [i32; 2],
) -> Option<u64> {
    planning_node_id_at_screen_if(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        planning,
        point,
        |node| {
            owner.is_none()
                || planning_node_house(entities, session, houses, planning, node) == owner
        },
    )
}

fn planning_node_id_at_screen_if(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    point: [i32; 2],
    allowed: impl Fn(u64) -> bool,
) -> Option<u64> {
    planning
        .nodes
        .values()
        .filter(|node| allowed(node.id))
        .find_map(|node| {
            let coord = planning_node_coords(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                node.id,
            )?;
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
            let (x, y) = (x as i32, y as i32);
            (point[0] >= x - 8 && point[0] < x + 8 && point[1] >= y - 8 && point[1] < y + 8)
                .then_some(node.id)
        })
}

/// The last node of `actor`'s remaining path: its token's node vector at
/// count-1 (`+0x8`, `+0x14`), with no loop wrap.
fn planning_tail_node(
    planning: &crate::sim::world::planning::PlanningState,
    actor: u64,
) -> Option<&PlanningNode> {
    let id = planning.paths.get(&actor)?.nodes.last()?;
    planning.nodes.get(id)
}

impl PlanningState {
    /// Enter `0x00637840`'s expansion guard (`0x00AC4CF6`) and collect the
    /// members a Select of `actor` pulls in; returns `None` when already
    /// expanding. Pair with [`Self::end_select_expansion`].
    pub(super) fn begin_select_expansion(
        &mut self,
        actor: u64,
        planning_mode: bool,
    ) -> Option<Vec<u64>> {
        if self.select_expanding {
            return None;
        }
        self.select_expanding = true;
        Some(planning_select_partners(self, actor, planning_mode))
    }

    /// Clear `0x00637840`'s expansion guard (`0x00AC4CF6`) at loop exit.
    pub(super) fn end_select_expansion(&mut self) {
        self.select_expanding = false;
    }
}

impl Simulation {
    /// The members a Select of `actor` pulls in through the planning-node add
    /// (`0x00637840`, [`PlanningState::begin_select_expansion`]) in Planning Mode
    /// (`0x00AC4CF4`): the members of `actor`'s tail node (token `+0x514` via
    /// `0x00705D20`, node vector `+0x8` at count-1 `+0x14`) in encounter
    /// order (node `+0x4`, `+0x10`), whatever their owner, `actor` included.
    /// Input predicts membership. Selections that can run tag callbacks
    /// use the live post-callback group under the expansion guard.
    pub fn planning_select_partners(&self, actor: u64, planning_mode: bool) -> Vec<u64> {
        planning_select_partners(&self.planning, actor, planning_mode)
    }
}

/// The members a Select of `actor` pulls in through the planning-node add
/// (`0x00637840`, [`PlanningState::begin_select_expansion`]) in Planning Mode
/// (`0x00AC4CF4`): the members of `actor`'s tail node (token `+0x514` via
/// `0x00705D20`, node vector `+0x8` at count-1 `+0x14`) in encounter
/// order (node `+0x4`, `+0x10`), whatever their owner, `actor` included.
/// Callers skip members already selected.
pub fn planning_select_partners(
    planning: &crate::sim::world::planning::PlanningState,
    actor: u64,
    planning_mode: bool,
) -> Vec<u64> {
    if !planning_mode {
        return Vec::new();
    }
    planning_tail_node(planning, actor)
        .map(|node| node.live_members.values().copied().collect())
        .unwrap_or_default()
}

impl Simulation {
    /// `0x0063AD50` expands each selected Techno's tail group (token via
    /// `0x00705D20`, node vector at count-1) in encounter order, whatever its
    /// owner (`0x0063ADB0..0x0063AEBC`); a selected actor without a path or
    /// tail contributes only itself (`0x0063ADF0`, `0x0063AEC0`). The
    /// connect event's receiver checks only the node's house.
    pub fn planning_connect_actors(&self, selected: &[u64]) -> Vec<u64> {
        planning_connect_actors(&self.planning, selected)
    }
}

/// `0x0063AD50` expands each selected Techno's tail group (token via
/// `0x00705D20`, node vector at count-1) in encounter order, whatever its
/// owner (`0x0063ADB0..0x0063AEBC`); a selected actor without a path or
/// tail contributes only itself (`0x0063ADF0`, `0x0063AEC0`). The
/// connect event's receiver checks only the node's house.
pub fn planning_connect_actors(
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
) -> Vec<u64> {
    let mut actors = Vec::new();
    let mut seen = BTreeSet::new();
    let mut expanded = BTreeSet::new();
    for &actor in selected {
        if let Some(node) = planning_tail_node(planning, actor) {
            if !expanded.insert(node.id) {
                continue;
            }
            for &member in node.live_members.values() {
                if seen.insert(member) {
                    actors.push(member);
                }
            }
        } else if seen.insert(actor) {
            actors.push(actor);
        }
    }
    actors
}

/// `PlanningNodeClass::GetCoords @ 0x006343C0`: the first member's
/// event coordinates (0x00633BC0).
fn planning_node_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    id: u64,
) -> Option<DriveCoord> {
    planning_record_coords(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        planning.nodes.get(&id)?.first_record()?,
    )
}

fn planning_deck_level(record: &CommandRecord) -> Option<i16> {
    if record.payload()[MEGAMISSION_SECONDARY_KIND_OFFSET]
        == crate::sim::command::DECK_LEVEL_KIND_V1
        && let MegaMissionOrder::MoveToDeck { level, .. } =
            MegaMissionRecord::decode_planned(record)?.0.order
    {
        return Some(level);
    }
    None
}

fn planning_record_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    record: &CommandRecord,
) -> Option<DriveCoord> {
    planning_surface_coords(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        planning_record_target(record)?,
        planning_deck_level(record),
    )
}

fn planning_surface_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: MegaMissionTarget,
    level: Option<i16>,
) -> Option<DriveCoord> {
    if let Some(level) = level {
        // Keep an existing waypoint editable even if its bridge later breaks.
        let (rx, ry) = deck_cell(target, level)?;
        return crate::sim::movement::ground_pose::deck_destination(
            crate::sim::components::NavTargetRef::Deck { rx, ry, level },
        );
    }
    planning_target_coords(entities, voxel_anims, terrain_objects, terrain, target)
}

/// Node6339B0 obtains its group from the first live actor, not event bytes.
fn planning_node_house(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    id: u64,
) -> Option<InternedId> {
    let actor = *planning.nodes.get(&id)?.live_members.values().next()?;
    planning_actor_house(entities, session, houses, actor)
}

fn planning_owner_house(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
) -> InternedId {
    if house_is_human_player(session, houses, owner) {
        session.current_house().unwrap_or(owner)
    } else {
        owner
    }
}

// Plan6339B0 supplies the same effective house to node grouping and
// commit637E37; controlled campaign houses map to the current player.
fn planning_actor_house(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    actor: u64,
) -> Option<InternedId> {
    Some(planning_owner_house(
        session,
        houses,
        entities.get(actor)?.owner(),
    ))
}

fn planning_target_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: MegaMissionTarget,
) -> Option<DriveCoord> {
    let kind = match target {
        MegaMissionTarget::Cell { x, y } => {
            crate::sim::combat::TargetKind::Cell(u16::try_from(x).ok()?, u16::try_from(y).ok()?)
        }
        MegaMissionTarget::Object { id } => {
            crate::sim::combat::TargetKind::Entity(u64::try_from(id).ok()?)
        }
        MegaMissionTarget::Null => return None,
    };
    crate::sim::movement::ground_pose::target_get_target_coords(
        kind,
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
    )
}

fn planning_mega_target_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: crate::sim::combat::TargetKind,
) -> Option<DriveCoord> {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    crate::sim::movement::ground_pose::target_get_coords(
        target,
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )
}

fn planning_candidates<'w>(
    entities: &'w EntityStore,
    session: &'w ScenarioSession,
    houses: &'w Houses,
    planning: &'w crate::sim::world::planning::PlanningState,
    owner: InternedId,
    cell: (u16, u16),
) -> impl Iterator<Item = u64> + 'w {
    planning_nodes_at_cell(planning, cell).filter(move |id| {
        planning_node_house(entities, session, houses, planning, *id) == Some(owner)
    })
}

fn planning_nodes_at_cell(
    planning: &crate::sim::world::planning::PlanningState,
    cell: (u16, u16),
) -> impl Iterator<Item = u64> + '_ {
    planning
        .locations
        .range((cell, i32::MIN)..=(cell, i32::MAX))
        .flat_map(|(_, ids)| ids.iter().copied())
        .chain(planning.dynamic_nodes.iter().copied())
}

#[cfg(any(test, feature = "test-support"))]
fn planning_node_id_at_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    cell: (u16, u16),
) -> Option<u64> {
    planning_candidates(entities, session, houses, planning, owner, cell)
        .filter(|id| {
            planning_node_coords(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                *id,
            )
            .and_then(coord_cell)
                == Some(cell)
        })
        .min()
}

fn planning_node_at_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    coord: DriveCoord,
    deck_level: Option<i16>,
    authority: PlanningAuthority,
) -> Option<u64> {
    let cell = coord_cell(coord)?;
    match authority {
        PlanningAuthority::Stock => {
            planning_candidates(entities, session, houses, planning, owner, cell)
                .filter(|id| planning.nodes[id].deck_level() == deck_level)
                .filter(|id| {
                    planning_node_coords(
                        entities,
                        voxel_anims,
                        terrain_objects,
                        terrain,
                        planning,
                        *id,
                    ) == Some(coord)
                })
                .min()
        }
        PlanningAuthority::Source(_) => planning_nodes_at_cell(planning, cell)
            .filter(|id| planning.nodes[id].deck_level() == deck_level)
            .filter(|&id| {
                planning_node_coords(
                    entities,
                    voxel_anims,
                    terrain_objects,
                    terrain,
                    planning,
                    id,
                ) == Some(coord)
                    && planning_can_edit_node(
                        entities, interner, session, houses, planning, id, authority,
                    )
            })
            .min_by_key(|&id| {
                (
                    planning_node_house(entities, session, houses, planning, id) != Some(owner),
                    id,
                )
            }),
    }
}

fn planning_can_edit_node(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    node: u64,
    authority: PlanningAuthority,
) -> bool {
    match authority {
        PlanningAuthority::Stock => true,
        PlanningAuthority::Source(_) => planning.nodes.get(&node).is_some_and(|node| {
            // Tactical scope is per house. Still ask the live source for
            // permission each time, never retain an authorization decision.
            let mut members = node.live_members.values();
            if node.common_owner.is_some() {
                return members.next().is_some_and(|&actor| {
                    authority.permits(entities, interner, session, houses, actor)
                });
            }
            members.all(|&actor| authority.permits(entities, interner, session, houses, actor))
        }),
    }
}

impl Simulation {
    /// `TechnoClass::ClearPlanningTokens @ 0x006386E0`: a nonempty path runs
    /// `PlanningTokenClass::Clear @ 0x00636120`'s body inline, then the
    /// in-flight latch +0x1C clears. Callers apply its event +0x1D gate.
    pub(crate) fn planning_detach_actor(&mut self, id: u64) {
        planning_detach_actor(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.planning,
            id,
        )
    }
}

/// `TechnoClass::ClearPlanningTokens @ 0x006386E0`: a nonempty path runs
/// `PlanningTokenClass::Clear @ 0x00636120`'s body inline, then the
/// in-flight latch +0x1C clears. Callers apply its event +0x1D gate.
pub(crate) fn planning_detach_actor(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut crate::sim::world::planning::PlanningState,
    id: u64,
) {
    if planning_has_remaining_nodes(&*planning, id) {
        clear_planning_token(entities, session, houses, planning, id);
    }
    let Some(path) = planning.paths.get_mut(&id) else {
        return;
    };
    path.executing = false;
    if path.current.is_none() && !path.loop_changed {
        planning.paths.remove(&id);
    }
}

/// `PlanningTokenClass::Clear @ 0x00636120`, whose body 0x006386E0 and
/// ChangeOwner 0x00638840 also run inline: a nonempty path releases the
/// house's charge, the future nodes lose this member and the cursors
/// reset; +1C/+1D stay.
fn clear_planning_token(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    if planning_has_remaining_nodes(&*planning, actor) {
        release_planning_charge(entities, session, houses, planning, actor);
    }
    let Some(path) = planning.paths.get_mut(&actor) else {
        return;
    };
    let nodes = std::mem::take(&mut path.nodes);
    path.pending = -1;
    path.loop_start = None;
    path.loop_changed = false;
    for node in nodes {
        planning.remove_member(node, actor);
    }
}

fn release_planning_charge(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    if let Some(index) = planning_actor_house(entities, session, houses, actor)
        .and_then(|house| houses.index_of(house))
    {
        planning.change_charge(index, -1);
    }
}

/// `PlanningTokenClass::CreateForTechno @ 0x00638A80`, which InitManagers
/// calls when Techno+0x514 is empty (0x006F3F77..0x006F3F83), appends
/// the new token to AC4C78.
pub(super) fn initialize_planning_token(
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    planning.register_token(actor);
}

/// `PlanningTokenClass::ClearAndDelete @ 0x00636310`: Clear inline, then
/// the token leaves AC4C78 and is freed. Techno6F4507..6F4531, after
/// Foot disposal and before voice/Anim tails.
pub(super) fn destroy_planning_token(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    planning_detach_actor(entities, session, houses, planning, actor);
    planning.paths.remove(&actor);
    // The order holds a registered token once, and no other.
    planning.unregister_token(actor);
}

/// ChangeOwner638840 runs `PlanningTokenClass::Clear @ 0x00636120`'s
/// body inline.
pub(super) fn planning_change_owner(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    clear_planning_token(entities, session, houses, planning, actor);
}

// The primary token takes precedence even if its object has expired.
fn prune_target(record: &CommandRecord) -> Option<MegaMissionTarget> {
    if record.opcode() != MEGAMISSION_OPCODE {
        return None;
    }
    let offset = if !matches!(
        record.payload()[MEGAMISSION_SECONDARY_KIND_OFFSET],
        NULL_TARGET_KIND | crate::sim::command::DECK_LEVEL_KIND_V1
    ) {
        MEGAMISSION_SECONDARY_VALUE_OFFSET
    } else {
        MEGAMISSION_DESTINATION_VALUE_OFFSET
    };
    read_target(record, offset)
}

/// PlanMgr637270: after frame commit and deferred finalization, walk
/// occurrences backwards. Both predicate and removal use the FIRST
/// matching actor member, even when a path repeats the shared node.
pub(super) fn prune_invalid_planning_nodes(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
) {
    planning.closed_locally = false;
    planning.joined_locally = false;
    // Only a token with a path has a node to prune.
    // A real cell cannot expire. For a shared move, prove that once
    // per node. Preserve the ordered fallback-cell writes on misses.
    if planning.nodes.values().all(|node| {
        node.common_cell
            .is_some_and(|(x, y)| terrain.is_some_and(|map| map.cell(x, y).is_some()))
    }) {
        return;
    }
    // Walked by index: the prune changes paths and node members, never
    // the token order.
    for slot in 0..planning.token_slots.len() {
        let Some(actor) = planning.token_slots[slot] else {
            continue;
        };
        let Some(path) = planning.paths.get(&actor) else {
            continue;
        };
        let count = path.nodes.len();
        for index in (0..count).rev() {
            let node = planning.paths[&actor].nodes[index];
            let record = planning.nodes.get(&node).and_then(|node| node.order(actor));
            let token = record.and_then(prune_target);
            let target = match token {
                Some(MegaMissionTarget::Cell { x, y }) => {
                    Some(crate::sim::combat::TargetKind::Cell(x as u16, y as u16))
                }
                Some(MegaMissionTarget::Object { id }) => u64::try_from(id)
                    .ok()
                    .map(crate::sim::combat::TargetKind::Entity),
                _ => None,
            };
            if resolve_event_token(entities, terrain_objects, terrain, target).is_some() {
                continue;
            }
            planning
                .paths
                .get_mut(&actor)
                .expect("the path walked above is still the actor's")
                .remove_occurrence(index);
            planning.remove_member(node, actor);
        }
    }
}

/// DispatchLatch6386E0/638826: flag2 clears only the in-flight latch.
pub(super) fn planning_acknowledge(
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    if let Some(path) = planning.paths.get_mut(&actor) {
        path.executing = false;
    }
}

/// Match a generated flag-2 event to its in-flight actor and source.
/// The DoList may restamp its frame or rewrite its formation destination.
pub(super) fn planning_acknowledge_generated(
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
    record: &CommandRecord,
) -> bool {
    let Some(path) = planning.paths.get_mut(&actor) else {
        return false;
    };
    if !path.executing
        || !valid_planning_record(record, actor, 2)
        || !path.current.as_ref().is_some_and(|current| {
            current.house_id() == record.house_id() && valid_planning_record(current, actor, 2)
        })
    {
        return false;
    }
    path.executing = false;
    true
}

/// A connection changes the local selection only after the graph accepts it.
pub(super) enum PlanningEdit {
    Other,
    Closed(u64),
    Joined(u64),
}

impl Simulation {
    /// Apply the first local close and join separately. A shared house can
    /// have several senders, each with its own selection and camera.
    pub(super) fn apply_planning_selection(
        &mut self,
        edit: PlanningEdit,
        source: i8,
        rules: &crate::rules::ruleset::RuleSet,
        effects: &mut super::FrameEffects<'_>,
    ) {
        let (actor, applied) = match edit {
            PlanningEdit::Other => return,
            PlanningEdit::Closed(actor) => (actor, &mut self.planning.closed_locally),
            PlanningEdit::Joined(actor) => (actor, &mut self.planning.joined_locally),
        };
        if *applied || self.session.watcher() || self.session.is_observer_view() {
            return;
        }
        let control = control_projection(&self.session, &self.houses);
        let local = control
            .local_command_house()
            .and_then(|owner| command_sender(&self.session, &self.houses, owner));
        if local != Some(source)
            || !self
                .substrate
                .entities
                .get(actor)
                .is_some_and(|entity| control.can_order(entity.owner()))
        {
            return;
        }
        *applied = true;
        let Some(tail) = planning_tail_node(&self.planning, actor) else {
            return;
        };
        if self.planning.paths[&actor].loop_start.is_some() {
            for &member in tail.live_members.values() {
                super::object_deselect(
                    &mut self.substrate.entities,
                    &mut self.lifecycle_outputs,
                    member,
                );
            }
            return;
        }

        // Selecting can run a campaign trigger and mutate the graph. Take
        // the member order once and recheck each actor in the selection owner.
        let members: Vec<_> = tail.live_members.values().copied().collect();
        for member in members {
            if !self.substrate.entities.is_selected(member)
                && self.techno_select(
                    member,
                    super::UninitContext::new(rules).with_effects(effects),
                )
            {
                self.apply_call_follow_ups(rules, effects);
            }
        }
    }
}

pub(super) fn apply_planning_record(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
    sender: Option<i8>,
    owner_name: crate::sim::intern::InternKey<'_>,
    record: &CommandRecord,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<PlanningEdit> {
    let owner = interner.key_id(owner_name)?;
    let authority = if session.has_custom_control_grants() {
        let source = sender
            .filter(|&source| source == record.house_id())
            .and_then(|source| {
                resolve_command_grant_source(interner, session, houses, owner_name, source)
            })?;
        PlanningAuthority::Source(source)
    } else {
        PlanningAuthority::Stock
    };
    match record.opcode() {
        0x2b => {
            // Stable IDs are allocated in construction order. Logic order
            // changes on limbo/re-entry and is not Techno vector order.
            let actors: Vec<_> = planning.paths.keys().copied().collect();
            for actor in actors {
                let permitted = match authority {
                    PlanningAuthority::Stock => {
                        planning_actor_house(&*entities, session, houses, actor) == Some(owner)
                    }
                    PlanningAuthority::Source(_) => {
                        authority.permits(&*entities, interner, session, houses, actor)
                    }
                };
                if !permitted {
                    continue;
                }
                let Some(path) = planning.paths.get_mut(&actor) else {
                    continue;
                };
                let before = !path.nodes.is_empty() && (path.pending == -1 || path.pending > 0);
                path.commit();
                if !before && planning_commit_starts(&*entities, actor) {
                    planning_start_actor(
                        occupancy,
                        &mut *entities,
                        miners,
                        interner,
                        session,
                        houses,
                        terrain,
                        &mut *planning,
                        actor,
                        rules,
                    );
                }
            }
            Some(PlanningEdit::Other)
        }
        0x2a => planning_connect(
            &*entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            houses,
            terrain,
            planning,
            owner,
            authority,
            record,
            rules,
        ),
        0x2c => {
            let (target, level) = read_edit_target(record, 0)?;
            let Some(coord) = planning_surface_coords(
                &*entities,
                voxel_anims,
                terrain_objects,
                terrain,
                target,
                level,
            ) else {
                return None;
            };
            let Some(node) = planning_node_at_coords(
                &*entities,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                houses,
                terrain,
                &*planning,
                owner,
                coord,
                level,
                authority,
            ) else {
                return None;
            };
            // NodeDelete6380A6 captures the FIRST member path successor
            // before deletion.6380EE hands it to the local presentation
            // owner; hover AC4C68 and retained highlight AC4BF0 differ.
            let next_node = planning.nodes[&node]
                .live_members
                .values()
                .next()
                .and_then(|actor| planning.paths.get(actor))
                .and_then(|path| {
                    let index = path.nodes.iter().position(|id| *id == node)?;
                    // A single-node loop wraps to itself. The entire node
                    // (including repeated occurrences) is about to disappear.
                    (1..=path.nodes.len())
                        .filter_map(|offset| path.node_at(i32::try_from(index + offset).ok()?))
                        .find(|&next| next != node)
                });
            let members: Vec<_> = planning.nodes[&node]
                .live_members
                .values()
                .rev()
                .copied()
                .collect();
            for actor in members {
                let Some(path) = planning.paths.get_mut(&actor) else {
                    continue;
                };
                if let Some(index) = path.nodes.iter().position(|id| *id == node) {
                    path.remove_occurrence(index);
                }
            }
            planning.remove_node(node);
            lifecycle_outputs.emit(super::lifecycle::LifecycleOutput::PlanningNodeDeleted {
                owner,
                node_id: node,
                next_node,
            });
            Some(PlanningEdit::Other)
        }
        MEGAMISSION_OPCODE if record.payload()[MEGAMISSION_PLANNING_OFFSET] == 1 => {
            // 0x00638593..0x006385AE plays AddPlanningModeCommandSound only
            // for a new node; an actor joining one jumps past it to
            // 0x006385B3 (0x00638210).
            match planning_append(
                &*entities,
                voxel_anims,
                interner,
                rules,
                terrain_objects,
                session,
                lifecycle_outputs,
                houses,
                terrain,
                planning,
                owner,
                authority,
                record,
            ) {
                PlanningAppend::Refused => None,
                PlanningAppend::Joined => Some(PlanningEdit::Other),
                PlanningAppend::Added => {
                    sounds.emit(super::SimSoundEvent::PlanningNodeAdded { owner });
                    Some(PlanningEdit::Other)
                }
            }
        }
        _ => None,
    }
}

fn planning_append(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
    owner: InternedId,
    authority: PlanningAuthority,
    record: &CommandRecord,
) -> PlanningAppend {
    let Some((order, _)) = MegaMissionRecord::decode_planned(record) else {
        return PlanningAppend::Refused;
    };
    let Ok(actor) = u64::try_from(order.source_id) else {
        return PlanningAppend::Refused;
    };
    let Some(entity) = entities.get(actor) else {
        return PlanningAppend::Refused;
    };
    // Phobos' Display click hook `0x4AE95E`: with planning mode active, a
    // Building only dispatches an Attack action; any other click is skipped
    // before `CellClickedAction`. Reject the corresponding planned orders so
    // a building path cannot queue a Move, Area Guard or mission it cannot run.
    if rules.phobos()
        && rules.general.building_waypoints
        && entity.category().is_structure()
        && !matches!(order.order, MegaMissionOrder::Attack { .. })
    {
        return PlanningAppend::Refused;
    }
    if !authority.permits(entities, interner, session, houses, actor) {
        return PlanningAppend::Refused;
    }
    let (group, charge_house) = match authority {
        PlanningAuthority::Stock => (owner, session.network_source_house(record.house_id())),
        PlanningAuthority::Source(_) => {
            // New paths belong to the actor's native House. The same
            // charge row is released when the actor's token is cleared.
            // An existing connected path retains its live group's House.
            let actor_house = entity.owner();
            let group = planning
                .paths
                .get(&actor)
                .and_then(|path| path.nodes.last())
                .and_then(|&node| planning_node_house(entities, session, houses, &*planning, node))
                .unwrap_or(actor_house);
            (group, houses.index_of(actor_house))
        }
    };
    let Some(coord) =
        planning_record_coords(entities, voxel_anims, terrain_objects, terrain, record)
    else {
        return PlanningAppend::Refused;
    };
    let Some(cell) = coord_cell(coord) else {
        return PlanningAppend::Refused;
    };
    // 0x0063819C..0x006381F3 reuses this house's node at the same XYZ and
    // frame. An actor already on it is accepted with nothing added
    // (0x00638208, 0x00634290), before the disposition check 0x00638CE0:
    // the other members' events of a group append reach this.
    let frame = record.frame_stamp();
    // A same-frame click can name the same cell on two distinct bridges.
    // The native node index groups XY candidates; compare the ordered surface too.
    let requested_level = planning_deck_level(record);
    let shared = planning
        .locations
        .get(&(cell, frame))
        .into_iter()
        .flatten()
        .chain(&planning.dynamic_nodes)
        .copied()
        .filter(|id| {
            planning.nodes[id].frame == frame
                && planning.nodes[id].deck_level() == requested_level
                && planning_node_house(entities, session, houses, planning, *id) == Some(group)
                && planning_node_coords(
                    entities,
                    voxel_anims,
                    terrain_objects,
                    terrain,
                    &*planning,
                    *id,
                ) == Some(coord)
                && planning_can_edit_node(
                    entities, interner, session, houses, &*planning, *id, authority,
                )
        })
        .min();
    if let Some(id) = shared
        && planning.nodes[&id].orders.contains_key(&actor)
    {
        return PlanningAppend::Joined;
    }
    // Keep the whole tail in scope even when a formation supplies each
    // member separately. A uniform node needs just one live owner check.
    if let PlanningAuthority::Source(_) = authority
        && planning_tail_node(&*planning, actor).is_some_and(|node| {
            !planning_can_edit_node(
                entities, interner, session, houses, planning, node.id, authority,
            )
        })
    {
        return PlanningAppend::Refused;
    }
    //638120 requires a resolved actor; ordinary-event admission is deferred
    // until its generated flag2 is dispatched, even after capture.
    // Append63821F accepts only disposition -1 from638CE0.
    // 0x0063822C and the later tests: only the local house hears these;
    // the presentation owner compares `owner` with it.
    let refuse = |lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
                  message| {
        lifecycle_outputs
            .emit(super::lifecycle::LifecycleOutput::PlanningAppendRefused { owner, message });
        PlanningAppend::Refused
    };
    // PlanMgr638B70 (638CE0's first test) rejects AreaGuard with no target
    // or the actor's current CellStruct as disposition 0: no message for a
    // MEGAMISSION (0x00638238..0x00638274).
    if matches!(order.order, MegaMissionOrder::AreaGuard { .. })
        && cell == (entity.position.rx(), entity.position.ry())
    {
        return PlanningAppend::Refused;
    }
    // 638CE0 then reads the actor's tail event: mission +0xC Enter,
    // Capture or Eaten is terminal (1, PostTerminatingCommand 0x006382B6);
    // a continual tail 638C40 accepts is 2 (PostContinualCommand
    // 0x0063831B). A tail is terminal even while it is still being edited.
    // A fitted bomb makes a single pass over a cell. Leave room for the
    // outbound leg, both when adding the strike and when reading it back.
    let continual = |mission, kind| {
        planning_continual(mission, kind)
            && !(mission == 1
                && entity.module_weapon(0).is_some_and(|weapon| {
                    interner
                        .object_type(entity.type_ref(), rules)
                        .and_then(|ty| ty.flight_weapons.as_deref())
                        .and_then(|weapons| rules.weapon_index(&weapons[1]))
                        == Some(weapon)
                }))
    };
    let tail = planning
        .paths
        .get(&actor)
        .and_then(|path| path.nodes.last())
        .and_then(|id| planning.nodes.get(id))
        .and_then(|node| node.order(actor));
    if let Some(tail) = tail {
        let (mission, kind) = (
            tail.payload()[MEGAMISSION_ACTION_OFFSET],
            tail.payload()[MEGAMISSION_SECONDARY_KIND_OFFSET],
        );
        if matches!(mission, 7..=9) {
            return refuse(
                lifecycle_outputs,
                PlanningAppendMessage::PostTerminatingCommand,
            );
        }
        if continual(mission, kind) {
            return refuse(
                lifecycle_outputs,
                PlanningAppendMessage::PostContinualCommand,
            );
        }
    }
    // 6384DC compares 10h directly in this active append path.
    planning.register_token(actor);
    let (count, looped) = planning.paths.get(&actor).map_or((0, false), |path| {
        (path.nodes.len(), path.loop_start.is_some())
    });
    // 0x00638378..0x006383BF: for the local house a new terminal or
    // continual event leaves AC4C90 0 for PlanMgr637270's frame pass, and
    // the fifteenth node leaves 2. Both are set before the loop and
    // count refusals below.
    let (mission, kind) = (
        record.payload()[MEGAMISSION_ACTION_OFFSET],
        record.payload()[MEGAMISSION_SECONDARY_KIND_OFFSET],
    );
    let pending = if matches!(mission, 7..=9) || continual(mission, kind) {
        Some(PlanningAppendMessage::PostTerminatingCommand)
    } else {
        (count == 15).then_some(PlanningAppendMessage::NodeMaximum)
    };
    if let Some(message) = pending {
        lifecycle_outputs
            .emit(super::lifecycle::LifecycleOutput::PlanningFramePassQueued { owner, message });
    }
    if looped {
        return refuse(lifecycle_outputs, PlanningAppendMessage::PostLoop);
    }
    if count == 16 {
        return refuse(lifecycle_outputs, PlanningAppendMessage::NodeMaximum);
    }
    // 0x00636EB0 reads the actor's tail before the new node joins it.
    // Formation batches enumerate the members explicitly. Copying the
    // first destination to the whole tail would discard every later dot.
    let tail_members = planning_tail_node(&*planning, actor)
        .filter(|_| !planning.formation_batch)
        .map(|node| node.live_members.values().copied().collect::<Vec<_>>())
        .unwrap_or_default();
    let id = if let Some(id) = shared {
        id
    } else {
        let id = planning.next_node;
        planning.next_node += 1;
        planning.nodes.insert(
            id,
            PlanningNode {
                id,
                frame,
                formation: planning.formation_batch,
                orders: BTreeMap::new(),
                member_order: Vec::new(),
                live_members: BTreeMap::new(),
                common_owner: None,
                common_cell: None,
                moves_promoted: false,
            },
        );
        id
    };
    if !planning_has_remaining_nodes(&*planning, actor)
        && let Some(index) = charge_house
    {
        planning.change_charge(index, 1);
    }
    // With no tail the actor joins alone (0x00633FA0). Otherwise
    // 0x00639A50 gives every member of that tail, in encounter order, a
    // copy of the event with itself as source (0x00639A8B..0x00639A9B)
    // and the node on its path, whether it is selected or not.
    let members = if tail_members.is_empty() {
        vec![actor]
    } else {
        tail_members
    };
    for member in members {
        let Ok(source) = i32::try_from(member) else {
            continue;
        };
        let mut member_record = record.clone();
        member_record.payload_mut()
            [MEGAMISSION_SOURCE_VALUE_OFFSET..MEGAMISSION_SOURCE_KIND_OFFSET]
            .copy_from_slice(&source.to_le_bytes());
        planning
            .nodes
            .get_mut(&id)
            .expect("the node found or inserted above")
            .insert_order(
                member,
                entities.get(member).map(|unit| unit.owner()),
                member_record,
            );
        let path = planning
            .paths
            .entry(member)
            .or_insert_with(|| PlanningPath {
                nodes: Vec::new(),
                pending: 0,
                loop_start: None,
                loop_changed: false,
                executing: false,
                current: None,
            });
        if path.pending == -1 {
            path.pending = path.nodes.len() as i32;
        }
        path.nodes.push(id);
    }
    if shared.is_none() {
        planning.index_node(id);
    } else if planning.formation_batch {
        // Only the first member of a drawn waypoint plays the add sound.
        return PlanningAppend::Joined;
    }
    PlanningAppend::Added
}

fn planning_connect(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
    owner: InternedId,
    authority: PlanningAuthority,
    record: &CommandRecord,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<PlanningEdit> {
    let Some(MegaMissionTarget::Object { id }) = read_target(record, 0) else {
        return None;
    };
    let actor = u64::try_from(id).ok()?;
    //639800 resolves the actor; owner/lifetime are not stock receiver
    // gates. Explicit grants apply to every source-triggered mutation.
    let entity = entities.get(actor)?;
    if !authority.permits(entities, interner, session, houses, actor) {
        return None;
    }
    // Connect (0x00639800) bypasses the building waypoint check. An
    // unarmed airfield cannot execute the copied attack loop. Each retask
    // breaks pad zero and restarts Mission_Repair's shared reload delay.
    if rules.fixes_original_bugs()
        && entity.category().is_structure()
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|ty| {
                ty.unit_reload
                    && (0..ty.weapon_record_count()).all(|slot| {
                        ty.weapon_at(slot).is_none() && ty.elite_weapon_at(slot).is_none()
                    })
            })
    {
        return None;
    }
    let (target, level) = read_edit_target(record, 5)?;
    let coord = planning_surface_coords(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        target,
        level,
    )?;
    let group = match authority {
        PlanningAuthority::Stock => owner,
        PlanningAuthority::Source(_) => entity.owner(),
    };
    let node_id = planning_node_at_coords(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        &*planning,
        group,
        coord,
        level,
        authority,
    )?;
    if let Some((path, index)) = planning
        .paths
        .get(&actor)
        .and_then(|path| Some((path, path.nodes.iter().position(|id| *id == node_id)?)))
    {
        // Self-connect can promote every member's Move on the loop
        // suffix. Check the whole suffix before writing the loop state.
        if path.nodes[index..].iter().any(|&node| {
            !planning_can_edit_node(
                entities, interner, session, houses, &*planning, node, authority,
            )
        }) {
            return None;
        }
        planning.register_token(actor);
        let path = planning
            .paths
            .get_mut(&actor)
            .expect("the actor's path read above");
        path.loop_start = Some(index);
        path.loop_changed = true;
        planning_promote_patrol(entities, interner, &mut *planning, actor, rules);
        return Some(PlanningEdit::Closed(actor));
    }
    // Native connect registers the token, even if the source path is
    // missing. A grant refusal never registers it.
    if let PlanningAuthority::Stock = authority {
        planning.register_token(actor);
    }
    let node = &planning.nodes[&node_id];
    let source_actor = *node.live_members.values().next()?;
    let source = planning.paths.get(&source_actor)?.clone();
    // A node's live member holds the node on its path: the planner adds
    // both together, and a restored save is refused otherwise
    // (`PlanningState::restore_index`).
    let index = source
        .nodes
        .iter()
        .position(|id| *id == node_id)
        .expect("a node's member has the node on its path");
    let mut suffix = source.nodes[index..].to_vec();
    if let Some(start) = source.loop_start
        && index >= start
    {
        suffix.extend_from_slice(&source.nodes[start..index]);
    }
    if let PlanningAuthority::Source(_) = authority {
        if suffix.iter().any(|&node| {
            !planning_can_edit_node(
                entities, interner, session, houses, &*planning, node, authority,
            )
        }) {
            return None;
        }
        planning.register_token(actor);
    }
    for node_id in &suffix {
        let node = planning
            .nodes
            .get_mut(node_id)
            .expect("every node on a path exists (restore_index)");
        //639800 copies each suffix member for the selected source path,
        // not the node's unrelated first member.634290 finds its first.
        // PlanningTokenClass::CopyPathRangeToTechno 0x006367B0 copies
        // [index, count); the loop prefix goes through AddMember
        // 0x00633FA0 (0x00639942).
        let Some(template) = node.order(source_actor) else {
            continue;
        };
        let mut order = template.clone();
        let Ok(id) = i32::try_from(actor) else {
            return None;
        };
        order.payload_mut()[MEGAMISSION_SOURCE_VALUE_OFFSET..MEGAMISSION_SOURCE_KIND_OFFSET]
            .copy_from_slice(&id.to_le_bytes());
        if let PlanningAuthority::Source((sender, _)) = authority {
            // The copied order now commands a new actor. Preserve the
            // source which authorized the Connect, not its template.
            order.set_issue_header(MEGAMISSION_OPCODE, i32::from(sender), order.frame_stamp());
        }
        node.insert_order(actor, Some(entity.owner()), order);
    }
    let path = planning.paths.entry(actor).or_insert_with(|| PlanningPath {
        nodes: Vec::new(),
        pending: 0,
        loop_start: None,
        loop_changed: false,
        executing: false,
        current: None,
    });
    if path.pending == -1 {
        path.pending = path.nodes.len() as i32;
    }
    let clicked_index = path.nodes.len();
    path.nodes.extend(suffix);
    path.loop_start = source.loop_start.and_then(|start| {
        if index >= start {
            Some(clicked_index)
        } else {
            path.nodes.iter().position(|id| *id == source.nodes[start])
        }
    });
    path.loop_changed = true;
    Some(PlanningEdit::Joined(actor))
}

/// gamemd.exe 639CB0, called by self-connect 639740 at 6397E5:
/// any attack-move-capable member of the FIRST node enables Move ->
/// AttackMove for every membership in the loop suffix, including shared
/// actors and repeated occurrences. Other missions and the prefix stay put.
/// The native AC4CC8 local feedback latch is not simulation state here;
/// applying this idempotent conversion per received connect keeps replay
/// independent of the local player's selection and presentation updates.
fn planning_promote_patrol(
    entities: &EntityStore,
    interner: &StringInterner,
    planning_state: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let Some(path) = planning_state.paths.get(&actor) else {
        return;
    };
    let Some(start) = path.loop_start else {
        return;
    };
    // A group sends a connect for each member. Only the first successful
    // promotion needs to visit every order on the shared suffix.
    if path.nodes[start..]
        .iter()
        .all(|id| planning_state.nodes[id].moves_promoted)
    {
        return;
    }
    let first = &planning_state.nodes[&path.nodes[0]];
    let key = (first.id, first.live_members.len());
    if planning_state
        .unarmed_in_batch
        .as_ref()
        .is_some_and(|checked| checked.contains(&key))
    {
        return;
    }
    if !first
        .live_members
        .values()
        .any(|member| techno_can_attack_move(entities, interner, *member, rules))
    {
        if let Some(checked) = &mut planning_state.unarmed_in_batch {
            checked.insert(key);
        }
        return;
    }
    // One borrow of the store for the path read beside the node writes.
    let planning = &mut *planning_state;
    let Some(path) = planning.paths.get(&actor) else {
        return;
    };
    for id in &path.nodes[start..] {
        let node = planning
            .nodes
            .get_mut(id)
            .expect("every node on a path exists (restore_index)");
        if node.moves_promoted {
            continue;
        }
        node.moves_promoted = true;
        for orders in node.orders.values_mut() {
            for order in orders {
                // An exact bridge stop must retain its move-only height token.
                if order.record.payload()[MEGAMISSION_ACTION_OFFSET] == 2
                    && order.record.payload()[MEGAMISSION_SECONDARY_KIND_OFFSET]
                        != crate::sim::command::DECK_LEVEL_KIND_V1
                {
                    order.record.payload_mut()[MEGAMISSION_ACTION_OFFSET] = 29;
                }
            }
        }
    }
}

/// PlanMgr638C70 tests effective mission and the TarCom token type.
fn planning_commit_starts(entities: &EntityStore, actor: u64) -> bool {
    use crate::sim::{combat::TargetKind, mission::MissionType};
    let Some(mission) = entities.mission(actor) else {
        return false;
    };
    match mission.effective().known() {
        Some(MissionType::Guard) => true,
        Some(MissionType::Attack) => entities
            .attack_target_of(actor)
            .is_some_and(|target| matches!(target, TargetKind::Cell(..))),
        Some(MissionType::AreaGuard) => entities
            .attack_target_of(actor)
            .is_none_or(|target| matches!(target, TargetKind::Cell(..))),
        _ => false,
    }
}

impl Simulation {
    /// Techno709A40 -> vt+0x430 -> 6385C0. Called only after the existing
    /// RefreshMegaMission owner declined to resume attack-move. vt+0x430 is
    /// the not-warping-in test (`0x00705D50`) for every class but Aircraft,
    /// whose override (`0x0041B9E0`) answers its `+0x6D5` byte,
    /// `aircraft_arrival` here (clear only inside Mission_Attack state 10's
    /// idle call, [`crate::sim::aircraft::IdleEntry::AfterAttack`]).
    pub(crate) fn planning_enter_idle(
        &mut self,
        actor: u64,
        rules: &crate::rules::ruleset::RuleSet,
        aircraft_arrival: bool,
    ) -> bool {
        planning_enter_idle(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &mut self.planning,
            actor,
            rules,
            aircraft_arrival,
        )
    }

    /// Resume the next pending order for an aircraft after movement, attack or reload.
    pub(crate) fn planning_start_actor(
        &mut self,
        actor: u64,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        planning_start_actor(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &mut self.planning,
            actor,
            rules,
        )
    }
}

/// Techno709A40 -> vt+0x430 -> 6385C0. Called only after the existing
/// RefreshMegaMission owner declined to resume attack-move. vt+0x430 is
/// the not-warping-in test (`0x00705D50`) for every class but Aircraft,
/// whose override (`0x0041B9E0`) answers its `+0x6D5` byte,
/// `aircraft_arrival` here (clear only inside Mission_Attack state 10's
/// idle call, [`crate::sim::aircraft::IdleEntry::AfterAttack`]).
pub(crate) fn planning_enter_idle(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
    rules: &crate::rules::ruleset::RuleSet,
    aircraft_arrival: bool,
) -> bool {
    let Some(entity) = entities.get(actor) else {
        return false;
    };
    // Phobos extended missions: an aircraft out of rounds returns to its
    // airfield instead of consuming the next waypoint. The airfield's release
    // resumes the path after rearming (`docking::airfield_reload`).
    if entity.category().is_aircraft()
        && entity.ammo().is_some_and(|ammo| ammo.current() == 0)
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                object.can_use_waypoint(
                    rules.general.extended_aircraft_missions,
                    rules.phobos() && rules.general.building_waypoints,
                )
            })
    {
        return false;
    }
    let admitted = if entity.category().is_aircraft() {
        aircraft_arrival
    } else {
        !entity.is_warping_in()
    };
    admitted
        && planning_start_actor(
            occupancy, entities, miners, interner, session, houses, terrain, planning, actor, rules,
        )
}

pub(crate) fn planning_start_actor(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let (node_id, mut record) = loop {
        let Some(path) = planning.paths.get(&actor) else {
            return false;
        };
        if path.executing || path.pending == 0 {
            return false;
        }
        let Some(&node_id) = path.nodes.first() else {
            return false;
        };
        let Some(record) = planning
            .nodes
            .get(&node_id)
            .and_then(|node| node.order(actor))
        else {
            return false;
        };
        let sender = record.house_id();
        let owner = command_sender_owner(session, houses, sender);
        if !session.has_custom_control_grants() {
            if owner.is_none() {
                return false;
            }
            break (node_id, record.clone());
        }
        let permitted = owner
            .and_then(|owner| {
                resolve_command_grant_source(interner, session, houses, owner.into(), sender)
            })
            .is_some_and(|source| {
                planning_command_actor_allowed(&*entities, interner, session, houses, source, actor)
            });
        if permitted {
            break (node_id, record.clone());
        }

        // Retired seats and lost actor scope cannot start a mission or
        // stage a flag-2 event. Remove this occurrence permanently so a
        // loop cannot keep retrying it and later admitted orders can run.
        let path = planning
            .paths
            .get_mut(&actor)
            .expect("the actor's path read above");
        path.remove_occurrence(0);
        if path.nodes.is_empty() {
            release_planning_charge(&*entities, session, houses, planning, actor);
        }
        planning.remove_member(node_id, actor);
    };
    // `0x00638602..0x0063860C`: Queue_Mission(Deliberate, 1) through
    // vt+0x1E8 commences it at once when the object is ready, before
    // 0x00636590 consumes the node and the planned event is staged.
    // Neither this owner nor its container consumes RNG.
    let _ = mission_queue_exact(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        session.binary_frame(),
        actor,
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Deliberate),
        1,
        session.binary_frame(),
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    );
    record.payload_mut()[MEGAMISSION_PLANNING_OFFSET] = 2;
    // Queue_Mission above changes only the actor's mission.
    let path = planning
        .paths
        .get_mut(&actor)
        .expect("the actor's path read above");
    let keep_member = path.loop_start == Some(0);
    path.consume();
    path.current = Some(record.clone());
    path.executing = true;
    if path.nodes.is_empty() {
        release_planning_charge(&*entities, session, houses, planning, actor);
    }
    // 636590 retains the first member only for loop-head rotation. A
    // nonloop occurrence removes one member even if this node recurs later.
    if !keep_member {
        planning.remove_member(node_id, actor);
    }
    // `0x00638633..0x006386B5` copies the consumed order into AC4B48.
    // Publication must read timing later; another event in this DoList
    // can change it.
    planning.pending_publication.push(record);
    true
}

impl Simulation {
    /// Runs the post-DoList publication rung for a component fixture that
    /// applies plan commands without advancing a frame.
    #[cfg(any(test, feature = "test-support"))]
    pub fn publish_planning_commands_for_test(&mut self) {
        publish_planning_commands_for_test(
            &self.session,
            &mut self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            &mut self.planning,
        )
    }
}

/// Runs the post-DoList publication rung for a component fixture that
/// applies plan commands without advancing a frame.
#[cfg(any(test, feature = "test-support"))]
pub fn publish_planning_commands_for_test(
    session: &ScenarioSession,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    planning: &mut crate::sim::world::planning::PlanningState,
) {
    publish_planning_commands(
        session,
        pending_commands,
        local_commands,
        dispatch_reserved_slots,
        frame_command_admissions,
        planning,
    );
}

/// PlanMgr637550 -> EventClass::Add652230 (gamemd.exe instructions):
/// reverse pending traversal and ring prepend retain generation order
/// ahead of existing DoList events. Stamp only the independent copy.
pub(super) fn publish_planning_commands(
    session: &ScenarioSession,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    planning: &mut crate::sim::world::planning::PlanningState,
) {
    let frame = session.generated_event_frame() as i32;
    while let Some(next) = planning.pending_publication.last() {
        let mut record = next.clone();
        record.set_frame_stamp(frame);
        if !admit_queued_command(
            session,
            pending_commands,
            local_commands,
            dispatch_reserved_slots,
            frame_command_admissions,
            super::queued_command::QueuedCommand::from_envelope(CommandEnvelope::synchronized(
                record,
                session.tick().saturating_add(2),
            )),
            // Shared simulation events regenerate at these same rungs
            // during replay. Logging them as input would move publication
            // to frame ingress and lose the native DoList order.
            false,
            crate::sim::command_queue::DoListInsertion::Front,
        ) {
            // The path has consumed this leg and waits for acknowledgement.
            // Keep the original unstamped order to retry at the next boundary.
            break;
        }
        planning.pending_publication.pop();
    }
}

/// A plan's dispatch: the node's MEGAMISSION copy with planning flag 2 that
/// starting an actor's path (`0x006385C0`) stages and PlanMgr (`0x00637550`)
/// adds straight to the client's own DoList. No client sends one.
pub(super) fn planning_dispatch_record(record: &CommandRecord) -> bool {
    MegaMissionRecord::planning_flag(record) == Some(2)
}

fn valid_planning_record(record: &CommandRecord, actor: u64, flag: u8) -> bool {
    MegaMissionRecord::decode_planned(record).is_some_and(|(order, planned)| {
        planned == flag && u64::try_from(order.source_id) == Ok(actor)
    })
}

fn planning_badge(record: &CommandRecord) -> Option<PlanningBadgeKind> {
    match record.payload()[MEGAMISSION_ACTION_OFFSET] {
        11 => Some(PlanningBadgeKind::AreaGuard),
        29 => Some(PlanningBadgeKind::AttackMove),
        _ => None,
    }
}

/// Event63B050 chooses secondary, auxiliary, then destination, independent
/// of mission. Null tokens do not acquire the auxiliary value's identity.
fn planning_record_target(record: &CommandRecord) -> Option<MegaMissionTarget> {
    [
        MEGAMISSION_SECONDARY_VALUE_OFFSET,
        MEGAMISSION_AUXILIARY_VALUE_OFFSET,
        MEGAMISSION_DESTINATION_VALUE_OFFSET,
    ]
    .into_iter()
    .find_map(|offset| {
        read_target(record, offset).filter(|target| *target != MegaMissionTarget::Null)
    })
}

/// `0x00638C40`: an Attack (1) or AreaGuard (11) whose primary target kind
/// (event+0x12) is a Cell, or an AreaGuard with none. Arguments are the
/// event's mission byte (+0xC) and that kind.
fn planning_continual(mission: u8, kind: u8) -> bool {
    matches!(mission, 1 | 11)
        && (matches!(kind, CELL_TARGET_KIND | EXTENDED_CELL_TARGET_KIND_V1)
            || (mission == 11 && kind == NULL_TARGET_KIND))
}

fn coord_cell(coord: DriveCoord) -> Option<(u16, u16)> {
    Some((
        u16::try_from(coord.x / 256).ok()?,
        u16::try_from(coord.y / 256).ok()?,
    ))
}

/// The object a PlanMgr record attaches nodes to: 0x2A connect's target 0
/// (639800) or the flag-1 MEGAMISSION append's source (638120). Commit
/// 0x2B and delete 0x2C name none.
pub(super) fn planning_record_actor(record: &CommandRecord) -> Option<u64> {
    match record.opcode() {
        0x2a => match read_target(record, 0)? {
            MegaMissionTarget::Object { id } => u64::try_from(id).ok(),
            _ => None,
        },
        MEGAMISSION_OPCODE => match MegaMissionRecord::decode_planned(record)? {
            (order, 1) => u64::try_from(order.source_id).ok(),
            _ => None,
        },
        _ => None,
    }
}

// Connect and delete only have a single five-byte target field. Keep all
// native tokens intact and reserve this kind exclusively for deck edits.
// Bits 0..9 = X, 10..19 = Y, 20..26 = level. Higher bits must be zero.
const DECK_EDIT_KIND_V1: u8 = 0x8d;

fn deck_cell(target: MegaMissionTarget, level: i16) -> Option<(u16, u16)> {
    const {
        assert!(crate::map::cell_index::MAX_CELL_SIDE <= 1024);
    }
    let MegaMissionTarget::Cell { x, y } = target else {
        return None;
    };
    let side = crate::map::cell_index::MAX_CELL_SIDE as i16;
    if !(0..side).contains(&x)
        || !(0..side).contains(&y)
        || !crate::map::bridge_spans::DECK_LEVELS.contains(&level)
    {
        return None;
    }
    Some((x as u16, y as u16))
}

fn deck_edit_token(target: MegaMissionTarget, level: i16) -> Option<(i32, u8)> {
    let (x, y) = deck_cell(target, level)?;
    Some((
        i32::from(x) | (i32::from(y) << 10) | (i32::from(level) << 20),
        DECK_EDIT_KIND_V1,
    ))
}

fn read_edit_target(
    record: &CommandRecord,
    offset: usize,
) -> Option<(MegaMissionTarget, Option<i16>)> {
    let payload = record.payload();
    if *payload.get(offset + 4)? != DECK_EDIT_KIND_V1 {
        return Some((read_target(record, offset)?, None));
    }
    let word = i32::from_le_bytes(payload.get(offset..offset + 4)?.try_into().ok()?);
    let target = MegaMissionTarget::Cell {
        x: (word & 1023) as i16,
        y: ((word >> 10) & 1023) as i16,
    };
    let level = (word >> 20) as i16;
    deck_cell(target, level)?;
    Some((target, Some(level)))
}

fn read_target(record: &CommandRecord, offset: usize) -> Option<MegaMissionTarget> {
    let payload = record.payload();
    MegaMissionTarget::from_order_token(
        i32::from_le_bytes(payload.get(offset..offset + 4)?.try_into().ok()?),
        *payload.get(offset + 4)?,
    )
}

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "planning_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "planning_mission_tests.rs"]
mod mission_tests;
