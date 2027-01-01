//! The scenario's House array: every House's state and its registration order.
//!
//! Native House ids are indices into the HouseClass array, which the House
//! constructor extends; map ordering by name id is not an equivalent
//! substitute. A House is never removed during a scenario, so registration
//! is the only structural write: lookup by name id and iteration in
//! registration order read one owner instead of a map and a separate order
//! list that every writer had to extend in step.

use std::collections::BTreeMap;
use std::collections::btree_map;
use std::sync::OnceLock;

use crate::rules::rule_policy::RulePolicy;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;

/// The House array. Iteration through [`Self::iter`] and [`Self::values`] is
/// in name-id order; [`Self::order`] and [`Self::in_order`] give the native
/// registration order.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "SavedHouses")]
pub struct Houses {
    /// Derived from the loaded map and rebuilt before post-load gameplay.
    #[serde(skip)]
    cell_grid: crate::map::cell_index::CellGrid,
    states: BTreeMap<InternedId, HouseState>,
    /// Registration order. Holds each key of `states` exactly once.
    order: Vec<InternedId>,
    /// The Houses in which a Wasm module claims a domain (RFC 0001 6i
    /// "seats"), in registration order: each keeps a sight map as a player's
    /// (`shroud_refresh::fog_viewers`). Derived from the module claims
    /// (`ext_modules::claims::sync_module_seats`, which every claim writer
    /// and the load call), so it is not saved; a match without a claim
    /// holds none.
    #[serde(skip)]
    module_seats: Vec<InternedId>,
    /// The Houses currently marked as bot seats ([`HouseState::bot_seat`]),
    /// in registration order. Derived from launch/claims (never saved) so
    /// per-tick `sync_module_seats` returns in O(1) when empty or unchanged.
    #[serde(skip)]
    bot_seats: Vec<InternedId>,
    /// Derived summary `(any_is_human, any_player_control)` built lazily on
    /// first read and cleared on any mutable house access so AI-only skirmish
    /// matches skip `BTreeMap` lookups in `owner_is_human` / `is_human`.
    #[serde(skip)]
    human_flags: OnceLock<(bool, bool)>,
    /// Monotonic counter bumped on mutable House access (never saved or hashed).
    #[serde(skip)]
    writes: u64,
}

/// [`Houses::display_name`], for the world's method of the same name.
pub fn house_display_name<'a>(
    houses: &'a Houses,
    interner: &'a crate::sim::intern::StringInterner,
    owner: InternedId,
) -> &'a str {
    houses.display_name(owner, interner)
}

impl Houses {
    #[inline]
    fn note_write(&mut self) {
        self.writes = self.writes.wrapping_add(1);
        if self.human_flags.get().is_some() {
            self.human_flags = OnceLock::new();
        }
    }

    #[inline]
    pub fn writes(&self) -> u64 {
        self.writes
    }

    #[inline]
    fn cached_human_flags(&self) -> (bool, bool) {
        *self.human_flags.get_or_init(|| {
            let mut any_human = false;
            let mut any_player_control = false;
            for house in self.states.values() {
                any_human |= house.is_human();
                any_player_control |= house.player_control();
                if any_human && any_player_control {
                    break;
                }
            }
            (any_human, any_player_control)
        })
    }

    /// Whether any registered House has `is_human() == true`.
    #[inline]
    pub(crate) fn any_human(&self) -> bool {
        self.cached_human_flags().0
    }

    /// Whether any registered House satisfies `is_controlled_by_human(policy)`.
    #[inline]
    pub(crate) fn any_human_controlled(&self, policy: RulePolicy) -> bool {
        let (any_human, any_player_control) = self.cached_human_flags();
        any_human || (policy.counts_player_control_as_human() && any_player_control)
    }
    pub(crate) fn configure_cell_grid(&mut self, grid: crate::map::cell_index::CellGrid) {
        self.cell_grid = grid;
        for house in self.states.values_mut() {
            house.configure_spatial_threat_grid(grid);
        }
    }

    #[inline]
    pub(crate) fn cell_grid(&self) -> crate::map::cell_index::CellGrid {
        self.cell_grid
    }
    /// Append a constructed House to the array under its interned owner key.
    ///
    /// Panics when that key is already registered. Map `[Houses]` entries that
    /// repeat a stored name still get distinct roster keys from
    /// `HouseRoster::house_key`, while their native scenario name stays the
    /// authored stored name.
    #[track_caller]
    pub fn register(&mut self, mut house: HouseState) -> &mut HouseState {
        self.note_write();
        house.configure_spatial_threat_grid(self.cell_grid);
        let name = house.name();
        let is_bot_seat = house.bot_seat();
        match self.states.entry(name) {
            btree_map::Entry::Vacant(slot) => {
                self.order.push(name);
                if is_bot_seat {
                    self.bot_seats.push(name);
                }
                slot.insert(house)
            }
            btree_map::Entry::Occupied(_) => panic!("House {name:?} is already registered"),
        }
    }

    pub fn get(&self, name: &InternedId) -> Option<&HouseState> {
        self.states.get(name)
    }

    /// Name for telemetry, logs and diagnostics. Internal keys of repeated
    /// `[Houses]` entries (`\0HOUSE:{index}:{name}`) resolve to the House's
    /// native stored scenario name; ordinary owner keys and every lookup,
    /// alliance, colour and save identity stay as interned.
    pub fn display_name<'a>(
        &'a self,
        owner: InternedId,
        interner: &'a crate::sim::intern::StringInterner,
    ) -> &'a str {
        let key = interner.resolve(owner);
        let Some(rest) = key.strip_prefix(crate::map::houses::INTERNAL_HOUSE_KEY_PREFIX) else {
            return key;
        };
        if let Some(name) = self
            .states
            .get(&owner)
            .and_then(HouseState::native_scenario_name)
        {
            return name;
        }
        rest.split_once(':').map_or(key, |(_, name)| name)
    }

    /// Mobile objects on revealed ground need current sight under Fog of War
    /// unless the viewer has a map-wide reveal. Gap generators can invalidate
    /// the repeat-reveal check without ending that reveal. The caller still
    /// checks the actual cell for shroud and hostile gaps.
    pub fn requires_local_sight(&self, viewer: InternedId, fog_of_war: bool) -> bool {
        fog_of_war && !self.get(&viewer).is_some_and(HouseState::map_is_clear)
    }

    pub fn get_mut(&mut self, name: &InternedId) -> Option<&mut HouseState> {
        self.note_write();
        self.states.get_mut(name)
    }

    pub fn contains_key(&self, name: &InternedId) -> bool {
        self.states.contains_key(name)
    }

    pub fn len(&self) -> usize {
        self.states.len()
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// Houses in name-id order.
    pub fn iter(&self) -> btree_map::Iter<'_, InternedId, HouseState> {
        self.states.iter()
    }

    /// Houses in name-id order.
    pub fn iter_mut(&mut self) -> btree_map::IterMut<'_, InternedId, HouseState> {
        self.note_write();
        self.states.iter_mut()
    }

    pub fn keys(&self) -> btree_map::Keys<'_, InternedId, HouseState> {
        self.states.keys()
    }

    pub fn values(&self) -> btree_map::Values<'_, InternedId, HouseState> {
        self.states.values()
    }

    pub fn values_mut(&mut self) -> btree_map::ValuesMut<'_, InternedId, HouseState> {
        self.note_write();
        self.states.values_mut()
    }

    /// Name ids in native registration order; a House's index here is its
    /// native House id.
    pub fn order(&self) -> &[InternedId] {
        &self.order
    }

    /// Houses in native registration order.
    pub fn in_order(&self) -> impl Iterator<Item = &HouseState> {
        self.order.iter().map(|name| &self.states[name])
    }

    /// YRpp `HouseClass::FindNeutral`: the first House in registration
    /// order whose country is `Neutral`; none without one.
    pub fn find_neutral(
        &self,
        interner: &crate::sim::intern::StringInterner,
    ) -> Option<InternedId> {
        let neutral = interner.get("Neutral")?;
        self.in_order()
            .find(|house| house.house_type_id() == neutral)
            .map(HouseState::name)
    }

    /// Capture each house in isolation, preserving both the pass stamp
    /// and the cached human control flags.
    pub(crate) fn presentation_copy(&mut self) -> Self {
        let mut entries: Vec<_> = self.states.iter_mut().collect();
        let states = crate::sim::parallel::map_mut(&mut entries, |(key, house)| {
            (**key, house.presentation_copy())
        });
        Self {
            cell_grid: self.cell_grid,
            states: states.into_iter().collect(),
            order: self.order.clone(),
            module_seats: self.module_seats.clone(),
            bot_seats: self.bot_seats.clone(),
            human_flags: OnceLock::new(),
            writes: 0,
        }
    }

    /// Request the House+0x1FC tech-tree recheck for a registered house.
    pub(super) fn request_house_tech_tree_recheck(&mut self, owner: InternedId) {
        if let Some(house) = self.get_mut(&owner) {
            house.request_tech_recheck();
        }
    }

    /// Execute106 (0x006DF64F..0x006DF661) marks every registered House,
    /// from the last native House index to the first.
    pub(super) fn request_tech_tree_recheck_for_all(&mut self) {
        for index in (0..self.order.len()).rev() {
            self.request_house_tech_tree_recheck(self.order[index]);
        }
    }

    /// One House, mutably, beside the registration order.
    pub fn get_mut_with_order(
        &mut self,
        name: &InternedId,
    ) -> Option<(&mut HouseState, &[InternedId])> {
        self.note_write();
        let house = self.states.get_mut(name)?;
        Some((house, &self.order))
    }

    /// The Houses a Wasm module plays a seat in ([`Self::module_seats`]
    /// field docs), in registration order.
    pub fn module_seats(&self) -> &[InternedId] {
        &self.module_seats
    }

    /// Whether a Wasm module plays a seat in `name` ([`Self::module_seats`]).
    pub fn is_module_seat(&self, name: InternedId) -> bool {
        self.module_seats.contains(&name)
    }

    /// The Houses at registration indices `indices` (ascending) become the
    /// module seats, in place of any other ([`Self::module_seats`] field
    /// docs; `ext_modules::claims::sync_module_seats` passes the claimed
    /// ones). Returns those that were not seats before, in House order.
    pub fn seat_module_houses(
        &mut self,
        indices: impl IntoIterator<Item = usize>,
    ) -> Vec<InternedId> {
        let seats: Vec<InternedId> = indices
            .into_iter()
            .filter_map(|index| self.order.get(index).copied())
            .collect();
        if seats == self.module_seats {
            return Vec::new();
        }
        let added = seats
            .iter()
            .copied()
            .filter(|seat| !self.module_seats.contains(seat))
            .collect();
        self.module_seats = seats;
        added
    }

    /// The Houses currently marked as bot seats, in registration order.
    pub fn bot_seats(&self) -> &[InternedId] {
        &self.bot_seats
    }

    /// The Houses at registration indices `indices` (ascending) are bot seats'
    /// (RFC 0001 6j, [`HouseState::bot_seat`]) and no other is. Returns without
    /// allocating or mutating when the set is unchanged.
    pub fn mark_bot_seats(&mut self, indices: impl IntoIterator<Item = usize>) {
        let mut resolved = indices
            .into_iter()
            .filter_map(|index| self.order.get(index).copied());
        let mut prefix = 0usize;
        let mut mismatch = None;
        for name in resolved.by_ref() {
            if self.bot_seats.get(prefix) == Some(&name) {
                prefix += 1;
            } else {
                mismatch = Some(name);
                break;
            }
        }
        if mismatch.is_none() && prefix == self.bot_seats.len() {
            return;
        }
        let mut seats = Vec::with_capacity(prefix + 1);
        seats.extend_from_slice(&self.bot_seats[..prefix]);
        if let Some(first) = mismatch {
            seats.push(first);
            seats.extend(resolved);
        }
        self.bot_seats = seats;
        self.note_write();
        for (&name, house) in self.states.iter_mut() {
            let is_bot = self.bot_seats.contains(&name);
            if house.bot_seat() != is_bot {
                house.seat_bot(is_bot);
            }
        }
    }

    /// The native House id: the House's index in registration order.
    pub fn index_of(&self, name: InternedId) -> Option<usize> {
        self.order.iter().position(|&registered| registered == name)
    }

    /// The House registered under `name`, registering `make()` first when
    /// the fixture has none.
    #[cfg(any(test, feature = "test-support"))]
    pub fn get_or_register_for_test(
        &mut self,
        name: InternedId,
        make: impl FnOnce() -> HouseState,
    ) -> &mut HouseState {
        if !self.states.contains_key(&name) {
            let house = make();
            assert_eq!(
                house.name(),
                name,
                "fixture House registered under its name"
            );
            self.register(house);
        }
        self.note_write();
        self.states.get_mut(&name).expect("registered House")
    }

    /// Register `house`, or replace the registered House of its name in
    /// place: a map insert's semantics, for fixtures that rebuild a House.
    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_for_test(&mut self, house: HouseState) -> Option<HouseState> {
        self.note_write();
        match self.states.get_mut(&house.name()) {
            Some(slot) => {
                let is_bot = house.bot_seat();
                let prev = std::mem::replace(slot, house);
                if prev.bot_seat() != is_bot {
                    self.bot_seats = self
                        .order
                        .iter()
                        .copied()
                        .filter(|id| self.states.get(id).is_some_and(HouseState::bot_seat))
                        .collect();
                }
                Some(prev)
            }
            None => {
                self.register(house);
                None
            }
        }
    }

    /// Replace a registered House's whole state, keeping its array slot.
    #[cfg(any(test, feature = "test-support"))]
    pub fn replace_for_test(&mut self, house: HouseState) {
        self.note_write();
        let slot = self
            .states
            .get_mut(&house.name())
            .expect("replaced House is registered");
        let changed = slot.bot_seat() != house.bot_seat();
        *slot = house;
        if changed {
            self.bot_seats = self
                .order
                .iter()
                .copied()
                .filter(|id| self.states.get(id).is_some_and(HouseState::bot_seat))
                .collect();
        }
    }

    /// Drop a House from the array, for fixtures of a missing House.
    #[cfg(any(test, feature = "test-support"))]
    pub fn remove_for_test(&mut self, name: &InternedId) -> Option<HouseState> {
        self.note_write();
        self.order.retain(|registered| registered != name);
        self.bot_seats.retain(|registered| registered != name);
        self.module_seats.retain(|registered| registered != name);
        self.states.remove(name)
    }

    /// Re-sequence the registered Houses. `order` must name each registered
    /// House exactly once.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reorder_for_test(&mut self, order: &[InternedId]) {
        let mut sorted = order.to_vec();
        sorted.sort_unstable();
        assert!(
            sorted.iter().copied().eq(self.states.keys().copied()),
            "fixture order {order:?} must name each registered House once"
        );
        self.order = order.to_vec();
    }

    /// Empty the array, for fixtures that rebuild it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_for_test(&mut self) {
        self.note_write();
        self.states.clear();
        self.order.clear();
        self.bot_seats.clear();
        self.module_seats.clear();
    }

    /// Exchange two Houses' registration slots.
    #[cfg(any(test, feature = "test-support"))]
    pub fn swap_order_for_test(&mut self, a: usize, b: usize) {
        self.order.swap(a, b);
    }
}

/// A saved array before its invariant is checked.
#[derive(serde::Deserialize)]
struct SavedHouses {
    states: BTreeMap<InternedId, HouseState>,
    order: Vec<InternedId>,
}

impl TryFrom<SavedHouses> for Houses {
    type Error = String;

    fn try_from(saved: SavedHouses) -> Result<Self, String> {
        let mut seen = std::collections::BTreeSet::new();
        for name in &saved.order {
            if !seen.insert(*name) || !saved.states.contains_key(name) {
                return Err(format!(
                    "House array order names {name:?} twice or without a House"
                ));
            }
        }
        if seen.len() != saved.states.len() {
            return Err("House array order omits a registered House".to_owned());
        }
        if let Some((key, _)) = saved
            .states
            .iter()
            .find(|(key, house)| **key != house.name())
        {
            return Err(format!("House {key:?} is saved under another House's name"));
        }
        Ok(Self {
            states: saved.states,
            order: saved.order,
            cell_grid: Default::default(),
            module_seats: Vec::new(),
            bot_seats: Vec::new(),
            human_flags: OnceLock::new(),
            writes: 0,
        })
    }
}

impl std::ops::Index<&InternedId> for Houses {
    type Output = HouseState;

    fn index(&self, name: &InternedId) -> &HouseState {
        &self.states[name]
    }
}

/// Registers each House in iteration order.
impl FromIterator<HouseState> for Houses {
    fn from_iter<I: IntoIterator<Item = HouseState>>(houses: I) -> Self {
        let mut array = Self::default();
        for house in houses {
            array.register(house);
        }
        array
    }
}

impl<'a> IntoIterator for &'a Houses {
    type Item = (&'a InternedId, &'a HouseState);
    type IntoIter = btree_map::Iter<'a, InternedId, HouseState>;

    fn into_iter(self) -> Self::IntoIter {
        self.states.iter()
    }
}

impl<'a> IntoIterator for &'a mut Houses {
    type Item = (&'a InternedId, &'a mut HouseState);
    type IntoIter = btree_map::IterMut<'a, InternedId, HouseState>;

    fn into_iter(self) -> Self::IntoIter {
        self.note_write();
        self.states.iter_mut()
    }
}
