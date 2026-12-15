//! The live teams (`TeamClass::Array`), found by id without a search, with
//! an index of the objects they name.
//!
//! `TeamClass::PointerExpired @ 0x006EAE60` reaches every team at every
//! object's expiry, and almost every expiring object is one no team names.
//! VERA-only, [`TeamArray::naming`] answers which teams name an object
//! without walking them.

use std::collections::BTreeMap;
use std::collections::hash_map::Entry;

use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize};

use super::{TeamScriptState, TeamTarget};
use crate::sim::paged_index::PagedIndex;
use crate::util::lookup_hash::LookupMap;
use crate::util::small_ids::SmallIds;

/// Live teams in id order. Ids rise with construction, so that is
/// TeamClass::Array order. Saved as the map of teams by id.
///
/// VERA-only: a team's update asks for it by id some twenty times, so the
/// teams lie in one array with each one's slot by id beside it (`slot_of`,
/// only looked up). A removed team leaves a gap, which a walk passes over,
/// until the gaps outnumber the teams and the array closes them.
///
/// VERA-only as well: the objects each team names ([`Names`]) and the teams
/// that name each object. The teams are the source of truth. Every way to a
/// team that can change one ([`Self::get_mut`], [`Self::values_mut`],
/// [`Self::insert`]) marks it unread, and [`Self::naming`] reads the unread
/// teams again before it answers. So a caller that only reads a team asks
/// [`Self::get`]: a team handed out for writing on every object's step would
/// be read again at every expiry.
///
/// VERA-only too: each team's write stamp ([`Self::write_stamp`]), which
/// those same ways change, so that a pass can tell a team it read is as it
/// was.
///
/// VERA-only as well: the teams changed since the VM's derived tables last
/// read them ([`Self::take_changed`]), so that those read again only what
/// a write may have reached.
///
/// Neither index nor the stamps are saved or hashed; a load builds the
/// slots and starts with every team unread. Debug builds under the
/// live-read check compare each slot with its id and each [`Self::naming`]
/// answer with a walk of the teams.
#[derive(Debug, Clone, Default)]
pub(super) struct TeamArray {
    slots: Vec<Slot>,
    slot_of: PagedIndex<u32>,
    named: NamedObjects,
    /// The ways to a team for writing taken so far: the last one's stamp.
    writes: u64,
    /// Monotonic counter bumped only on writes that can affect derived team
    /// tables (`action3`, `unlatched`, and `unlatched_infantry`). Target,
    /// focus, and centre updates leave this unchanged.
    derived_writes: u64,
    /// The stamp of the last walk of every team for writing.
    all_written: u64,
    /// Writes since planning, one bit per original slot. An empty
    /// journal requires the scheduler to recheck the full frozen order.
    turn_wakes: Vec<u32>,
    /// The teams handed out for writing, added or removed since the derived
    /// tables last caught up. The centre's publication, focus take-up, and
    /// target-only expiry/detach leave it.
    changed: ChangedTeams,
}

/// The teams a write may have changed since the derived tables last read
/// them, each at least once, or every team.
#[derive(Debug, Clone, Default)]
struct ChangedTeams {
    ids: Vec<u64>,
    /// Every team may have changed: after a load, a walk of every team for
    /// writing, or more marks than the list keeps.
    all: bool,
}

/// One place in the array: a team, or the gap a removed one left.
#[derive(Debug, Clone)]
struct Slot {
    id: u64,
    team: Option<TeamScriptState>,
    /// The stamp of the last way to this team for writing.
    written: u64,
    /// Objects last indexed into `NamedObjects::by_object` for this team.
    indexed_names: Option<Names>,
    /// Whether `id` is currently queued in `NamedObjects::unread`.
    names_queued: bool,
    /// Whether `id` is currently queued in `ChangedTeams::ids`.
    changed_queued: bool,
}

/// The gaps the array keeps beyond as many as it has teams before it closes
/// them.
const SPARE_GAPS: usize = 16;

/// The objects one team names, as `PointerExpired` tests them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Names {
    /// The head of its member list (`+0x54`), which only an expiry with
    /// `all` drops.
    head: Option<u64>,
    /// Its centre (`+0x34`), mission target (`+0x3C`) and move target
    /// (`+0x40`) where they are objects, and its closest member (`+0x38`).
    kept: [Option<u64>; 4],
}

impl Names {
    fn of(team: &TeamScriptState) -> Self {
        let object = |target| match target {
            Some(TeamTarget::Object(id)) => Some(id),
            Some(TeamTarget::Cell { .. }) | None => None,
        };
        Self {
            head: team.members.first().map(|member| member.id),
            kept: [
                object(team.zone),
                object(team.mission_target),
                object(team.focus),
                team.closest_member,
            ],
        }
    }

    /// Whether `PointerExpired` of `expired` changes the team.
    fn holds(&self, expired: u64, all: bool) -> bool {
        (all && self.head == Some(expired)) || self.kept.contains(&Some(expired))
    }

    /// Whether the team names `id` at all.
    fn names(&self, id: u64) -> bool {
        self.head == Some(id) || self.kept.contains(&Some(id))
    }

    /// The objects named, each once.
    fn objects(&self) -> impl Iterator<Item = u64> {
        let [zone, mission_target, focus, closest] = self.kept;
        let slots = [self.head, zone, mission_target, focus, closest];
        (0..slots.len())
            .filter_map(move |slot| slots[slot].filter(|id| !slots[..slot].contains(&Some(*id))))
    }
}

/// The teams that name one object, in no order: most objects are named by
/// one team, and a dying unit by its own team and the few that attack it,
/// which stay in place; a target many teams share keeps the rest in a list.
type NamedBy = SmallIds<3>;

/// What the teams named when each was last read.
#[derive(Debug, Clone, Default)]
struct NamedObjects {
    /// The teams that name each object, by object.
    by_object: LookupMap<u64, NamedBy>,
    /// The teams marked unread since they were read.
    unread: Vec<u64>,
    /// Every team is unread: after a load, a walk of all for writing, or
    /// more marks than there are teams.
    all_unread: bool,
}

impl NamedObjects {
    /// Update `by_object` as team `team` transitions from `before` to `now`.
    fn update(&mut self, team: u64, before: Option<Names>, now: Option<Names>) {
        if before == now {
            return;
        }
        for id in before.iter().flat_map(Names::objects) {
            if now.is_some_and(|now| now.names(id)) {
                continue;
            }
            let listed = match self.by_object.entry(id) {
                Entry::Occupied(mut by) => {
                    let listed = by.get_mut().remove(team);
                    if by.get().is_empty() {
                        by.remove();
                    }
                    listed
                }
                Entry::Vacant(_) => false,
            };
            debug_assert!(listed, "team {team} was not listed under object {id}");
        }
        for id in now.iter().flat_map(Names::objects) {
            if !before.is_some_and(|before| before.names(id)) {
                self.by_object.entry(id).or_default().add(team);
            }
        }
    }
}

/// Team `id` of `slots`, through its slot.
fn team_at<'a>(
    slots: &'a [Slot],
    slot_of: &PagedIndex<u32>,
    id: &u64,
) -> Option<&'a TeamScriptState> {
    let slot = slots.get(*slot_of.get(id)? as usize)?;
    debug_assert!(
        !crate::sim::live_read_check_enabled() || slot.id == *id,
        "team {id}'s slot holds team {}",
        slot.id
    );
    slot.team.as_ref()
}

impl TeamArray {
    #[inline]
    pub(super) fn get(&self, id: &u64) -> Option<&TeamScriptState> {
        team_at(&self.slots, &self.slot_of, id)
    }

    #[inline]
    pub(super) fn get_by_hint(&self, hint: usize, id: u64) -> Option<&TeamScriptState> {
        if let Some(slot) = self.slots.get(hint)
            && slot.id == id
        {
            return slot.team.as_ref();
        }
        self.get(&id)
    }

    /// Only the ordered part of a team pass needs these notifications.
    /// No state from one pass is ever consulted by the next.
    pub(super) fn watch_turns(&mut self) {
        self.turn_wakes.clear();
        self.turn_wakes.resize(self.slots.len().div_ceil(u32::BITS as usize), 0);
    }

    pub(super) fn finish_turns(&mut self) {
        self.turn_wakes.clear();
    }

    #[inline]
    fn wake_turn(words: &mut [u32], index: usize) {
        let width = u32::BITS as usize;
        if let Some(word) = words.get_mut(index / width) {
            *word |= 1 << (index % width);
        }
    }

    #[inline]
    pub(super) fn woken_turns(&self, page: usize) -> u32 {
        self.turn_wakes.get(page).copied().unwrap_or(u32::MAX)
    }

    /// The immutable range exposed to team planning workers. Empty slots
    /// keep the same index until the pass releases this borrow.
    pub(super) fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub(super) fn stamped_at(&self, at: usize) -> Option<(u64, &TeamScriptState, u64)> {
        let slot = self.slots.get(at)?;
        Some((slot.id, slot.team.as_ref()?, slot.written.max(self.all_written)))
    }

    /// One lookup binds a worker's decision to this exact team version.
    pub(super) fn stamped(&self, id: u64) -> Option<(&TeamScriptState, u64)> {
        let slot = self.slots.get(*self.slot_of.get(&id)? as usize)?;
        debug_assert_eq!(slot.id, id);
        Some((slot.team.as_ref()?, slot.written.max(self.all_written)))
    }

    #[inline]
    pub(super) fn stamped_by_hint(&self, hint: usize, id: u64) -> Option<(&TeamScriptState, u64)> {
        if let Some(slot) = self.slots.get(hint)
            && slot.id == id
        {
            return Some((slot.team.as_ref()?, slot.written.max(self.all_written)));
        }
        self.stamped(id)
    }

    #[inline]
    pub(super) fn write_stamp_by_hint(&self, hint: usize, id: u64) -> Option<u64> {
        if let Some(slot) = self.slots.get(hint)
            && slot.id == id
        {
            slot.team.as_ref()?;
            return Some(slot.written.max(self.all_written));
        }
        self.write_stamp(&id)
    }

    #[inline]
    fn mark_named_slot(&mut self, index: usize) {
        if self.named.all_unread {
            return;
        }
        if self.slots[index].names_queued {
            return;
        }
        let id = self.slots[index].id;
        if self.named.unread.len() >= self.slot_of.len().max(SPARE_GAPS) {
            self.mark_named_all();
            return;
        }
        self.slots[index].names_queued = true;
        self.named.unread.push(id);
    }

    fn mark_named_all(&mut self) {
        for id in self.named.unread.drain(..) {
            if let Some(&idx) = self.slot_of.get(&id) {
                self.slots[idx as usize].names_queued = false;
            }
        }
        self.named.all_unread = true;
    }

    #[inline]
    fn mark_changed_slot(&mut self, index: usize) {
        if self.changed.all {
            return;
        }
        if self.slots[index].changed_queued {
            return;
        }
        let id = self.slots[index].id;
        if self.changed.ids.last() == Some(&id) {
            self.slots[index].changed_queued = true;
            return;
        }
        if self.changed.ids.len() > 2 * self.slot_of.len() + SPARE_GAPS {
            self.mark_changed_all();
            return;
        }
        self.slots[index].changed_queued = true;
        self.changed.ids.push(id);
    }

    fn mark_changed_all(&mut self) {
        for id in self.changed.ids.drain(..) {
            if let Some(&idx) = self.slot_of.get(&id) {
                self.slots[idx as usize].changed_queued = false;
            }
        }
        self.changed.all = true;
    }

    /// Reacquire the mission target only when the old focus was lost.
    /// A read of an existing focus does not invalidate the team's plans
    /// or queue a pointer-index refresh.
    pub(super) fn focused_team(
        &mut self,
        id: u64,
        require_member: bool,
    ) -> Option<&TeamScriptState> {
        let index = *self.slot_of.get(&id)? as usize;
        let updated = {
            let slot = &mut self.slots[index];
            let team = slot.team.as_mut()?;
            if require_member && team.members.is_empty() {
                return None;
            }
            if team.focus.is_none() && team.mission_target.is_some() {
                team.focus = team.mission_target;
                Self::wake_turn(&mut self.turn_wakes, index);
                self.writes += 1;
                slot.written = self.writes;
                true
            } else {
                false
            }
        };
        if updated {
            self.mark_named_slot(index);
        }
        self.slots[index].team.as_ref()
    }

    /// The center pass owns just these two fields. A move between cells
    /// invalidates prior decisions, but leaves the object index intact.
    pub(super) fn publish_center(
        &mut self,
        id: u64,
        zone: Option<TeamTarget>,
        closest: Option<u64>,
    ) {
        let Some(&index) = self.slot_of.get(&id) else {
            return;
        };
        self.publish_center_at(index as usize, zone, closest);
    }

    #[inline]
    pub(super) fn publish_center_by_hint(
        &mut self,
        hint: usize,
        id: u64,
        zone: Option<TeamTarget>,
        closest: Option<u64>,
    ) {
        if let Some(slot) = self.slots.get(hint)
            && slot.id == id
        {
            self.publish_center_at(hint, zone, closest);
            return;
        }
        self.publish_center(id, zone, closest);
    }

    fn publish_center_at(
        &mut self,
        index: usize,
        zone: Option<TeamTarget>,
        closest: Option<u64>,
    ) {
        let names_changed = {
            let slot = &mut self.slots[index];
            let Some(team) = slot.team.as_mut() else {
                return;
            };
            if team.zone == zone && team.closest_member == closest {
                return;
            }
            let names = Names::of(team);
            team.zone = zone;
            team.closest_member = closest;
            Self::wake_turn(&mut self.turn_wakes, index);
            self.writes += 1;
            slot.written = self.writes;
            names != Names::of(team)
        };
        if names_changed {
            self.mark_named_slot(index);
        }
    }

    pub(super) fn get_mut(&mut self, id: &u64) -> Option<&mut TeamScriptState> {
        let index = *self.slot_of.get(id)? as usize;
        {
            let slot = self.slots.get_mut(index)?;
            debug_assert!(
                !crate::sim::live_read_check_enabled() || slot.id == *id,
                "team {id}'s slot holds team {}",
                slot.id
            );
            slot.team.as_ref()?;
            self.writes += 1;
            self.derived_writes += 1;
            slot.written = self.writes;
        }
        Self::wake_turn(&mut self.turn_wakes, index);
        self.mark_named_slot(index);
        self.mark_changed_slot(index);
        self.slots[index].team.as_mut()
    }

    /// Monotonic write counter bumped on every team mutation, insert, or remove.
    #[cfg(test)]
    #[inline]
    pub(super) fn writes(&self) -> u64 {
        self.writes
    }

    /// Monotonic counter bumped only on writes that can affect derived team
    /// tables.
    #[inline]
    pub(super) fn derived_writes(&self) -> u64 {
        self.derived_writes
    }

    /// Hand the teams handed out for writing, added or removed since the
    /// last call over to the derived tables: `false` when every team may
    /// have changed, else `true` with each changed id in `into` (some more
    /// than once). `into` comes back with the list's allocation.
    pub(super) fn take_changed(&mut self, into: &mut Vec<u64>) -> bool {
        into.clear();
        std::mem::swap(into, &mut self.changed.ids);
        for &id in into.iter() {
            if let Some(&idx) = self.slot_of.get(&id) {
                self.slots[idx as usize].changed_queued = false;
            }
        }
        !std::mem::take(&mut self.changed.all)
    }

    /// Team `id`'s write stamp, which changes with every way to it for
    /// writing: while it stays the same, the team does.
    pub(super) fn write_stamp(&self, id: &u64) -> Option<u64> {
        let slot = self.slots.get(*self.slot_of.get(id)? as usize)?;
        slot.team.as_ref()?;
        Some(slot.written.max(self.all_written))
    }

    pub(super) fn contains_key(&self, id: &u64) -> bool {
        self.slot_of.contains_key(id)
    }

    /// Add team `id`, or replace it. Ids rise with construction, so a new
    /// team joins the end; any other id takes its place in id order.
    pub(super) fn insert(&mut self, id: u64, team: TeamScriptState) -> Option<TeamScriptState> {
        // Replacement and insertion can reuse an ID or move live slots.
        self.finish_turns();
        self.writes += 1;
        self.derived_writes += 1;
        let written = self.writes;
        let (slot_idx, replaced) = match self.slot_of.get(&id) {
            Some(&slot) => {
                let idx = slot as usize;
                let replaced = self.slots.get_mut(idx).and_then(|slot| {
                    slot.written = written;
                    slot.team.replace(team)
                });
                (idx, replaced)
            }
            None => {
                let place = match self.slots.last() {
                    Some(last) if last.id >= id => self.slots.partition_point(|slot| slot.id < id),
                    _ => self.slots.len(),
                };
                match self.slots.get_mut(place) {
                    // The gap this id left.
                    Some(gap) if gap.id == id => {
                        gap.team = Some(team);
                        gap.written = written;
                        gap.indexed_names = None;
                        gap.names_queued = false;
                        gap.changed_queued = false;
                    }
                    _ => {
                        let team = Some(team);
                        self.slots.insert(
                            place,
                            Slot {
                                id,
                                team,
                                written,
                                indexed_names: None,
                                names_queued: false,
                                changed_queued: false,
                            },
                        );
                    }
                }
                self.index_from(place);
                (place, None)
            }
        };
        self.mark_named_slot(slot_idx);
        self.mark_changed_slot(slot_idx);
        replaced
    }

    /// Remove team `id`, which names nothing from here on.
    pub(super) fn remove(&mut self, id: &u64) -> Option<TeamScriptState> {
        let slot_idx = self.slot_of.remove(id)? as usize;
        let (team, before_names, was_changed_queued) = {
            let slot = self.slots.get_mut(slot_idx)?;
            let team = slot.team.take();
            let before_names = slot.indexed_names.take();
            slot.names_queued = false;
            let was_changed_queued = std::mem::replace(&mut slot.changed_queued, false);
            (team, before_names, was_changed_queued)
        };
        Self::wake_turn(&mut self.turn_wakes, slot_idx);
        if team.is_some() {
            self.writes = self.writes.wrapping_add(1);
            self.derived_writes = self.derived_writes.wrapping_add(1);
            if !was_changed_queued && !self.changed.all && self.changed.ids.last() != Some(id) {
                if self.changed.ids.len() > 2 * self.slot_of.len() + SPARE_GAPS {
                    self.mark_changed_all();
                } else {
                    self.changed.ids.push(*id);
                }
            }
        }
        self.named.update(*id, before_names, None);
        if self.slots.len() > 2 * self.slot_of.len() + SPARE_GAPS {
            self.finish_turns();
            self.slots.retain(|slot| slot.team.is_some());
            self.slot_of.clear();
            self.index_from(0);
        }
        team
    }

    /// Note the slot of every team from slot `first` on.
    fn index_from(&mut self, first: usize) {
        for (slot, held) in self.slots.iter().enumerate().skip(first) {
            if held.team.is_some() {
                self.slot_of.insert(held.id, slot as u32);
            }
        }
    }

    pub(super) fn len(&self) -> usize {
        self.slot_of.len()
    }

    /// The teams with their ids, in id order.
    pub(super) fn iter(&self) -> impl DoubleEndedIterator<Item = (&u64, &TeamScriptState)> {
        self.slots
            .iter()
            .filter_map(|slot| Some((&slot.id, slot.team.as_ref()?)))
    }

    #[cfg(test)]
    pub(super) fn keys(&self) -> impl DoubleEndedIterator<Item = &u64> {
        self.iter().map(|(id, _)| id)
    }

    pub(super) fn values(&self) -> impl DoubleEndedIterator<Item = &TeamScriptState> {
        self.iter().map(|(_, team)| team)
    }

    #[cfg(test)]
    pub(super) fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut TeamScriptState> {
        self.mark_named_all();
        self.mark_changed_all();
        self.writes += 1;
        self.derived_writes += 1;
        self.finish_turns();
        self.all_written = self.writes;
        self.slots.iter_mut().filter_map(|slot| slot.team.as_mut())
    }

    /// Clear matching mission-target and focus references across live teams
    /// without marking unrelated teams unread or dirtying derived tables.
    pub(super) fn detach_target(
        &mut self,
        target: TeamTarget,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        scratch: &mut Vec<u64>,
    ) {
        match target {
            TeamTarget::Object(target_id) => {
                self.read_unread();
                scratch.clear();
                if let Some(by) = self.named.by_object.get(&target_id) {
                    scratch.extend(by.iter());
                }
                if scratch.is_empty() {
                    return;
                }
                if scratch.len() > 1 {
                    scratch.sort_unstable();
                }
                let expected = Some(TeamTarget::Object(target_id));
                for &team_id in scratch.iter().rev() {
                    let Some(&index) = self.slot_of.get(&team_id) else {
                        continue;
                    };
                    let idx = index as usize;
                    let slot = &mut self.slots[idx];
                    let Some(team) = slot.team.as_mut() else {
                        continue;
                    };
                    let mut modified = false;
                    if team.mission_target == expected {
                        team.mission_target = None;
                        modified = true;
                    }
                    if team.focus == expected {
                        team.focus = None;
                        modified = true;
                    }
                    if modified {
                        self.writes += 1;
                        slot.written = self.writes;
                        Self::wake_turn(&mut self.turn_wakes, idx);
                        let now = Some(Names::of(team));
                        let before = std::mem::replace(&mut slot.indexed_names, now);
                        self.named.update(team_id, before, now);
                    }
                }
                scratch.clear();
            }
            TeamTarget::Cell { x, y } => {
                let target_fixed = terrain.map(|t| t.native_fixed_cell_index(x, y));
                let matches = |held: TeamTarget| match held {
                    TeamTarget::Cell { x: hx, y: hy } => match (terrain, target_fixed) {
                        (Some(terrain), Some(expected)) => {
                            terrain.native_fixed_cell_index(hx, hy) == expected
                        }
                        _ => hx == x && hy == y,
                    },
                    TeamTarget::Object(_) => false,
                };
                for (idx, slot) in self.slots.iter_mut().enumerate().rev() {
                    let Some(team) = slot.team.as_mut() else {
                        continue;
                    };
                    let mut modified = false;
                    if team.mission_target.is_some_and(matches) {
                        team.mission_target = None;
                        modified = true;
                    }
                    if team.focus.is_some_and(matches) {
                        team.focus = None;
                        modified = true;
                    }
                    if modified {
                        self.writes += 1;
                        slot.written = self.writes;
                        Self::wake_turn(&mut self.turn_wakes, idx);
                    }
                }
            }
        }
    }

    /// Fill `out` with the teams that pointer expiry of `expired` changes, in
    /// team order, reusing the caller's buffer.
    pub(super) fn naming_into(&mut self, expired: u64, all: bool, out: &mut Vec<u64>) {
        out.clear();
        self.read_unread();
        if let Some(by) = self.named.by_object.get(&expired) {
            out.extend(by.iter().filter(|team| {
                self.slot_of
                    .get(team)
                    .and_then(|&idx| self.slots.get(idx as usize))
                    .and_then(|slot| slot.indexed_names)
                    .is_some_and(|names| names.holds(expired, all))
            }));
            if out.len() > 1 {
                out.sort_unstable();
            }
        }
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || out.iter().copied().eq(self
                    .iter()
                    .filter(|(_, team)| TeamScriptState::clone(team).forget(expired, all).0)
                    .map(|(&id, _)| id)),
            "the teams naming {expired} are not the {out:?} their index lists"
        );
    }

    /// Apply expiry of `expired` to `team_id`, updating the named-object index
    /// in place and dirtying derived tables only when team membership changed.
    pub(super) fn forget_expired(
        &mut self,
        team_id: u64,
        expired: u64,
        all: bool,
    ) -> Option<(bool, bool)> {
        let index = *self.slot_of.get(&team_id)? as usize;
        let (named, left_list) = {
            let slot = self.slots.get_mut(index)?;
            let team = slot.team.as_mut()?;
            let (named, left_list) = team.forget(expired, all);
            if !named {
                return Some((false, false));
            }
            self.writes += 1;
            slot.written = self.writes;
            if !self.named.all_unread && !slot.names_queued {
                let now = Some(Names::of(team));
                let before = std::mem::replace(&mut slot.indexed_names, now);
                self.named.update(team_id, before, now);
            }
            (named, left_list)
        };
        Self::wake_turn(&mut self.turn_wakes, index);
        if left_list {
            self.derived_writes += 1;
            self.mark_changed_slot(index);
        }
        Some((named, left_list))
    }

    #[cfg(test)]
    pub(super) fn naming(&mut self, expired: u64, all: bool) -> Vec<u64> {
        let mut naming = Vec::new();
        self.naming_into(expired, all, &mut naming);
        naming
    }

    /// Bring the index of named objects up to the teams marked unread.
    fn read_unread(&mut self) {
        if self.named.all_unread {
            self.named.all_unread = false;
            for slot in &mut self.slots {
                slot.names_queued = false;
                let now = slot.team.as_ref().map(Names::of);
                let before = std::mem::replace(&mut slot.indexed_names, now);
                self.named.update(slot.id, before, now);
            }
            return;
        }
        if self.named.unread.is_empty() {
            return;
        }
        let mut unread = std::mem::take(&mut self.named.unread);
        for id in unread.drain(..) {
            if let Some(&idx) = self.slot_of.get(&id) {
                let slot = &mut self.slots[idx as usize];
                slot.names_queued = false;
                let now = slot.team.as_ref().map(Names::of);
                let before = std::mem::replace(&mut slot.indexed_names, now);
                self.named.update(id, before, now);
            }
        }
        // The emptied list keeps its allocation.
        self.named.unread = unread;
    }
}

/// A test's read of a team it knows to be live.
#[cfg(test)]
impl std::ops::Index<&u64> for TeamArray {
    type Output = TeamScriptState;

    fn index(&self, id: &u64) -> &TeamScriptState {
        self.get(id).expect("the team is live")
    }
}

impl Serialize for TeamArray {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (id, team) in self.iter() {
            map.serialize_entry(id, team)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for TeamArray {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let teams = BTreeMap::<u64, TeamScriptState>::deserialize(deserializer)?;
        let mut array = Self::default();
        array.slots.extend(teams.into_iter().map(|(id, team)| {
            let team = Some(team);
            Slot {
                id,
                team,
                written: 0,
                indexed_names: None,
                names_queued: false,
                changed_queued: false,
            }
        }));
        array.index_from(0);
        array.mark_named_all();
        array.mark_changed_all();
        Ok(array)
    }
}

#[cfg(all(test, tests_sim_teams))]
mod tests {
    use super::*;
    use crate::sim::intern::InternedId;

    fn team(id: u64) -> TeamScriptState {
        let name = InternedId::from_index(1);
        TeamScriptState::new(id, name, None, None, name, 0)
    }

    #[test]
    fn ordered_writes_wake_only_their_slot_until_renumbering() {
        let mut teams = TeamArray::default();
        for id in 1..=89 {
            teams.insert(id, team(id));
        }
        teams.watch_turns();
        assert_eq!(teams.woken_turns(1), 0);
        teams.get_mut(&1).unwrap().altered = true;
        teams.get_mut(&64).unwrap().altered = true;
        teams.remove(&68);
        assert_eq!(teams.woken_turns(0), 1);
        assert_eq!(teams.woken_turns(1), 1 << 31);
        assert_eq!(teams.woken_turns(2), 8);
        teams.insert(68, team(68));
        assert_eq!(teams.woken_turns(0), u32::MAX);
        teams.watch_turns();
        assert_eq!(teams.woken_turns(2), 0);
        let _ = teams.values_mut();
        assert_eq!(teams.woken_turns(2), u32::MAX);
        teams.watch_turns();
        for id in 1..=58 {
            teams.remove(&id);
        }
        assert!(teams.slot_count() < 89);
        assert_eq!(teams.woken_turns(2), u32::MAX);
    }

    fn ids(array: &TeamArray) -> Vec<u64> {
        array.keys().copied().collect()
    }

    /// The array answers as the map of teams by id it is saved as: in id
    /// order whatever order the ids came in, through removals, an id's
    /// return to its gap, the closing of the gaps, and a save.
    #[test]
    fn the_array_answers_as_the_map_it_is_saved_as() {
        let mut array = TeamArray::default();
        let mut map = BTreeMap::new();
        for id in [3, 5, 9, 4, 1, 12] {
            assert!(array.insert(id, team(id)).is_none());
            map.insert(id, team(id));
        }
        assert_eq!(ids(&array), [1, 3, 4, 5, 9, 12]);
        assert_eq!(array.remove(&4).map(|team| team.id), Some(4));
        assert!(array.remove(&4).is_none());
        assert!(array.get(&4).is_none() && !array.contains_key(&4));
        assert_eq!(ids(&array), [1, 3, 5, 9, 12]);
        array.insert(4, team(4));
        array.get_mut(&4).expect("back in its gap").cursor = 7;
        map.get_mut(&4).expect("the map kept 4").cursor = 7;
        assert_eq!(array.insert(9, team(9)).map(|team| team.id), Some(9));
        assert_eq!(ids(&array), [1, 3, 4, 5, 9, 12]);
        let walked: Vec<u64> = array.values().map(|team| team.id).collect();
        assert_eq!(walked, ids(&array));
        let backwards: Vec<u64> = array.values_mut().rev().map(|team| team.id).collect();
        assert_eq!(backwards, [12, 9, 5, 4, 3, 1]);

        // Enough removals close the gaps; every team is still found.
        for id in 20..60 {
            array.insert(id, team(id));
            map.insert(id, team(id));
        }
        for id in 20..58 {
            array.remove(&id);
            map.remove(&id);
        }
        assert!(array.slots.len() < 20, "{} slots", array.slots.len());
        assert_eq!(array.len(), map.len());
        assert_eq!(ids(&array), map.keys().copied().collect::<Vec<_>>());
        for id in map.keys() {
            assert_eq!(array[id].id, *id);
        }
        assert_eq!(array[&4].cursor, 7);

        let saved = serde_json::to_string(&array).unwrap();
        assert_eq!(saved, serde_json::to_string(&map).unwrap());
        let loaded: TeamArray = serde_json::from_str(&saved).unwrap();
        assert_eq!(ids(&loaded), ids(&array));
        assert_eq!(loaded[&4].cursor, 7);
    }

    /// The teams `PointerExpired` of an object reaches, by a walk of every
    /// team.
    fn walked_naming(array: &TeamArray, expired: u64, all: bool) -> Vec<u64> {
        array
            .iter()
            .filter(|(_, team)| TeamScriptState::clone(team).forget(expired, all).0)
            .map(|(&id, _)| id)
            .collect()
    }

    /// An object many teams name, more than stay in place, is found by
    /// every team naming it, in team order, as teams take it up, drop it and
    /// go, as a walk of every team finds them.
    #[test]
    fn naming_finds_every_team_however_many_share_a_target() {
        const TARGET: u64 = 1_000;
        let mut array = TeamArray::default();
        for id in 1..=9 {
            let mut team = team(id);
            match id % 3 {
                0 => team.mission_target = Some(TeamTarget::Object(TARGET)),
                1 => team.focus = Some(TeamTarget::Object(TARGET)),
                _ => team.closest_member = Some(TARGET + id),
            }
            array.insert(id, team);
        }
        let check = |array: &mut TeamArray, expected: &[u64]| {
            for all in [false, true] {
                let naming = array.naming(TARGET, all);
                assert_eq!(naming, expected, "all: {all}");
                assert_eq!(naming, walked_naming(array, TARGET, all), "all: {all}");
            }
        };
        check(&mut array, &[1, 3, 4, 6, 7, 9]);
        for id in [2, 5, 8] {
            array.get_mut(&id).unwrap().zone = Some(TeamTarget::Object(TARGET));
        }
        check(&mut array, &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        array.get_mut(&1).unwrap().focus = None;
        array.get_mut(&6).unwrap().mission_target = Some(TeamTarget::Cell { x: 3, y: 4 });
        array.remove(&4);
        check(&mut array, &[2, 3, 5, 7, 8, 9]);
        for id in [2, 3, 5, 7, 8, 9] {
            let team = array.get_mut(&id).unwrap();
            team.zone = None;
            team.mission_target = None;
            team.focus = None;
        }
        check(&mut array, &[]);
        assert!(array.named.by_object.get(&TARGET).is_none());
    }

    /// A team's write stamp changes with every way to it for writing, even
    /// one that changes nothing, and with nothing else: a read and another
    /// team's write leave it.
    #[test]
    fn retaining_focus_does_not_invalidate_team_turns() {
        let mut array = TeamArray::default();
        let mut patrol = team(1);
        patrol.mission_target = Some(TeamTarget::Object(17));
        array.insert(1, patrol);
        let before = array.writes();
        assert!(array.focused_team(1, true).is_none());
        assert_eq!(array.writes(), before);
        for _ in 0..3 {
            assert_eq!(
                array.focused_team(1, false).unwrap().focus,
                Some(TeamTarget::Object(17))
            );
            assert_eq!(array.writes(), before + 1);
            assert_eq!(array.naming(17, false), [1]);
        }
    }

    #[test]
    fn center_writes_only_invalidate_the_dependencies_they_change() {
        let mut array = TeamArray::default();
        array.insert(1, team(1));
        array.publish_center(1, Some(TeamTarget::Object(3)), Some(4));
        let (_, stamp) = array.stamped(1).unwrap();
        assert_eq!(array.naming(3, false), [1]);
        assert_eq!(array.naming(4, false), [1]);
        array.publish_center(1, Some(TeamTarget::Object(3)), Some(4));
        assert_eq!(array.write_stamp(&1), Some(stamp));
        array.publish_center(1, Some(TeamTarget::Cell { x: 7, y: 7 }), Some(5));
        assert_ne!(array.write_stamp(&1), Some(stamp));
        assert!(array.naming(3, false).is_empty());
        assert!(array.naming(4, false).is_empty());
        assert_eq!(array.naming(5, false), [1]);
        let (_, stamp) = array.stamped(1).unwrap();
        array.publish_center(1, Some(TeamTarget::Cell { x: 7, y: 8 }), Some(5));
        assert_ne!(array.write_stamp(&1), Some(stamp));
        assert_eq!(array.naming(5, false), [1]);
    }

    #[test]
    fn a_write_stamp_changes_with_each_way_to_write_the_team() {
        let mut array = TeamArray::default();
        for id in [1, 2, 3] {
            array.insert(id, team(id));
        }
        let stamps = |array: &TeamArray| [1, 2, 3].map(|id| array.write_stamp(&id));
        let before = stamps(&array);
        assert!(array.get(&2).is_some());
        array.get_mut(&1).expect("team 1 is live");
        let after = stamps(&array);
        assert_ne!(after[0], before[0], "a write that changes nothing");
        assert_eq!(after[1..], before[1..], "a read and another team's write");
        array.insert(3, team(3));
        assert_ne!(stamps(&array)[2], after[2], "a replacement");
        let before = stamps(&array);
        for team in array.values_mut() {
            team.cursor = 0;
        }
        let after = stamps(&array);
        assert!(
            before
                .iter()
                .zip(&after)
                .all(|(before, after)| before != after),
            "a walk for writing reaches every team"
        );
        array.remove(&2);
        assert_eq!(array.write_stamp(&2), None);
        array.insert(2, team(2));
        assert!(
            array
                .write_stamp(&2)
                .is_some_and(|stamp| Some(stamp) != after[1])
        );
    }

    /// The derived tables' list of changed teams names each team that a way
    /// for writing, an addition or a removal reached, once per run of
    /// writes, and every team after a walk of all for writing or a load. A
    /// read, the centre's publication and the take-up of the focus leave it.
    #[test]
    fn the_changed_list_names_the_teams_a_write_reached() {
        let mut array = TeamArray::default();
        for id in [1, 2, 3] {
            array.insert(id, team(id));
        }
        let mut changed = Vec::new();
        assert!(array.take_changed(&mut changed));
        assert_eq!(changed, [1, 2, 3]);
        assert!(array.take_changed(&mut changed) && changed.is_empty());

        assert!(array.get(&2).is_some());
        array.publish_center(2, Some(TeamTarget::Cell { x: 3, y: 4 }), Some(9));
        assert!(
            array.take_changed(&mut changed) && changed.is_empty(),
            "a read and a centre"
        );

        array.get_mut(&3).unwrap().cursor = 4;
        array.get_mut(&3).unwrap().cursor = 5;
        array.get_mut(&1).unwrap().mission_target = Some(TeamTarget::Object(5));
        array.remove(&2);
        assert!(array.remove(&2).is_none());
        assert!(array.take_changed(&mut changed));
        assert_eq!(changed, [3, 1, 2]);

        assert!(array.focused_team(1, false).is_some());
        assert!(
            array.take_changed(&mut changed) && changed.is_empty(),
            "the focus take-up"
        );

        let _ = array.values_mut();
        assert!(
            !array.take_changed(&mut changed),
            "a walk of every team for writing"
        );
        assert!(array.take_changed(&mut changed) && changed.is_empty());

        let mut loaded: TeamArray =
            serde_json::from_str(&serde_json::to_string(&array).unwrap()).unwrap();
        assert!(!loaded.take_changed(&mut changed), "a load");
    }

    #[test]
    fn detach_target_and_target_only_expiry_leave_derived_tables_current() {
        let mut array = TeamArray::default();
        for id in 1..=5 {
            let mut t = team(id);
            t.mission_target = Some(TeamTarget::Object(500));
            t.focus = Some(TeamTarget::Cell { x: 4, y: 5 });
            array.insert(id, t);
        }
        let mut changed = Vec::new();
        assert!(array.take_changed(&mut changed));
        let derived_before = array.derived_writes();

        // Detaching an object target clears only mission_target/focus and updates
        // the reverse index without invalidating derived tables.
        let mut scratch = Vec::new();
        array.detach_target(TeamTarget::Object(500), None, &mut scratch);
        assert_eq!(array.derived_writes(), derived_before);
        assert!(array.take_changed(&mut changed) && changed.is_empty());
        assert!(array.naming(500, false).is_empty());
        for id in 1..=5 {
            assert_eq!(array[&id].mission_target, None);
            assert_eq!(array[&id].focus, Some(TeamTarget::Cell { x: 4, y: 5 }));
        }

        // Detaching a cell target also leaves derived tables untouched.
        array.detach_target(TeamTarget::Cell { x: 4, y: 5 }, None, &mut scratch);
        assert_eq!(array.derived_writes(), derived_before);
        assert!(array.take_changed(&mut changed) && changed.is_empty());
        for id in 1..=5 {
            assert_eq!(array[&id].focus, None);
        }

        // Target-only expiry updates the named index in place without dirtying derived tables.
        array.get_mut(&2).unwrap().zone = Some(TeamTarget::Object(700));
        assert!(array.take_changed(&mut changed));
        let derived_after_setup = array.derived_writes();
        assert_eq!(array.naming(700, false), [2]);
        assert_eq!(array.forget_expired(2, 700, false), Some((true, false)));
        assert_eq!(array.derived_writes(), derived_after_setup);
        assert!(array.take_changed(&mut changed) && changed.is_empty());
        assert!(array.naming(700, false).is_empty());
    }

    #[test]
    fn repeated_writes_deduplicate_without_spilling_into_full_scan() {
        let mut array = TeamArray::default();
        for id in 1..=4 {
            array.insert(id, team(id));
        }
        let mut changed = Vec::new();
        assert!(array.take_changed(&mut changed));
        for _ in 0..50 {
            array.get_mut(&1).unwrap().cursor += 1;
            array.get_mut(&2).unwrap().cursor += 1;
        }
        assert!(array.take_changed(&mut changed));
        assert_eq!(changed, [1, 2]);
        assert!(!array.named.all_unread);
    }
}
