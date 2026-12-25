//! State that `airstrike` owns.

use crate::rules::airstrike::AirstrikeSettings;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Techno+294 has one identity: an owned manager or a borrowed aircraft link.
/// Phobos' target marker is a separate single owner, so a non-building target
/// never borrows the aircraft link's meaning. The manager ID is the owning
/// Techno's stable ID, not a second entity. The manager is boxed: only a type
/// with an airstrike team constructs one, and every object carries this state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AirstrikeState {
    link: Option<u64>,
    /// Phobos `TechnoExt::AirstrikeTargetingMe`: one manager owns the target
    /// marker, not every manager whose target happens to equal this object.
    /// Native writers: `Fire` 0x41D97B, `ResetTarget` old 0x41DAA4 / new
    /// 0x41DAD4, `Stop_ResetForTarget` 0x41DBD4, `PointerGotInvalid` 0x41D604.
    marker_owner: Option<u64>,
    manager: Option<Box<AirstrikeManager>>,
}

impl crate::util::sparse::SparseDefault for AirstrikeState {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<AirstrikeState> =
            std::sync::LazyLock::new(AirstrikeState::default);
        &DEFAULT
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AirstrikeManager {
    settings: AirstrikeSettings,
    aircraft: Vec<u64>,
    remaining: i32,
    busy: bool,
    active: bool,
    target: Option<u64>,
    /// Native +40 is undefined before the first completed sortie; no admission
    /// reads it consequentially then because the initial target differs.
    returned_at: Option<i32>,
}

impl AirstrikeManager {
    /// A fresh manager for an `AirstrikeTeam=` owner.
    pub fn new(settings: AirstrikeSettings) -> Self {
        Self {
            settings,
            aircraft: Vec::new(),
            remaining: 0,
            busy: false,
            active: false,
            target: None,
            returned_at: None,
        }
    }

    /// A strike begins: the manager is busy and active.
    pub fn begin_strike(&mut self) {
        self.busy = true;
        self.active = true;
    }

    /// The strike's spawned aircraft and how many are out.
    pub fn launch(&mut self, count: i32, aircraft: Vec<u64>) {
        self.remaining = count;
        self.aircraft = aircraft;
    }

    /// The strike's target.
    pub fn aim_at(&mut self, target: u64) {
        self.target = Some(target);
    }

    /// The strike has no target.
    pub fn clear_target(&mut self) {
        self.target = None;
    }

    /// The manager is active again.
    pub fn activate(&mut self) {
        self.active = true;
    }

    /// The manager is idle.
    pub fn deactivate(&mut self) {
        self.active = false;
    }

    /// Aircraft `index` came home at `frame`: the last one ends the strike.
    pub fn aircraft_returned(&mut self, index: usize, frame: i32) {
        self.aircraft.remove(index);
        self.remaining = self.remaining.wrapping_sub(1);
        if self.remaining <= 0 {
            self.busy = false;
            self.active = false;
            self.returned_at = Some(frame);
        }
    }

    /// A spawned aircraft joins the front of the roster.
    pub fn enlist_aircraft(&mut self, aircraft: u64) {
        self.aircraft.insert(0, aircraft);
    }

    /// `active`.
    pub fn active(&self) -> bool {
        self.active
    }

    /// `remaining`.
    pub fn remaining(&self) -> i32 {
        self.remaining
    }

    /// `aircraft`.
    pub fn aircraft(&self) -> &Vec<u64> {
        &self.aircraft
    }

    /// `target`.
    pub fn target(&self) -> Option<u64> {
        self.target
    }

    /// `returned_at`.
    pub fn returned_at(&self) -> Option<i32> {
        self.returned_at
    }

    /// `busy`.
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// `settings`.
    pub fn settings(&self) -> &AirstrikeSettings {
        &self.settings
    }
}

impl AirstrikeState {
    /// The owner's manager, to change.
    pub fn manager_mut(&mut self) -> Option<&mut AirstrikeManager> {
        self.manager.as_deref_mut()
    }

    /// The owner's manager, installed when the owner is built.
    pub fn install_manager(&mut self, manager: AirstrikeManager) {
        self.manager = Some(Box::new(manager));
    }

    /// The link (`Techno+0x294`) points at `owner`.
    pub fn attach_link(&mut self, owner: u64) {
        self.link = Some(owner);
    }

    /// The link moves to `owner`, or clears.
    pub fn move_link(&mut self, owner: Option<u64>) {
        self.link = owner;
    }

    /// The link clears.
    pub fn detach_link(&mut self) {
        self.link = None;
    }

    /// Phobos' `AirstrikeTargetingMe` marker points at `owner`.
    pub fn mark_targeted_by(&mut self, owner: u64) {
        self.marker_owner = Some(owner);
    }

    /// The marker moves to `owner`, or clears.
    pub fn move_marker(&mut self, owner: Option<u64>) {
        self.marker_owner = owner;
    }

    /// The marker clears.
    pub fn clear_marker(&mut self) {
        self.marker_owner = None;
    }

    /// `manager`.
    pub fn manager(&self) -> &Option<Box<AirstrikeManager>> {
        &self.manager
    }

    /// `marker_owner`.
    pub fn marker_owner(&self) -> Option<u64> {
        self.marker_owner
    }

    /// `link`.
    pub fn link(&self) -> Option<u64> {
        self.link
    }

    /// Whether this aircraft carries a borrowed Airstrike link (`+0x294`).
    pub fn is_linked(&self) -> bool {
        self.link.is_some()
    }

    /// Whether Techno+294 names `id`, as a designating Techno's own link does.
    pub fn links_to(&self, id: u64) -> bool {
        self.link == Some(id)
    }
    pub fn owns_manager(&self) -> bool {
        self.manager.is_some()
    }
    pub fn referenced_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.link.into_iter().chain(self.marker_owner).chain(
            self.manager
                .iter()
                .flat_map(|m| m.target.into_iter().chain(m.aircraft.iter().copied())),
        )
    }
    pub fn hash_state(&self, h: &mut impl Hasher) {
        if self.link.is_none() && self.marker_owner.is_none() && self.manager.is_none() {
            return;
        }
        b"airstrike-294".hash(h);
        self.link.hash(h);
        self.marker_owner.hash(h);
        if let Some(m) = &self.manager {
            m.settings.normal_count.hash(h);
            m.settings.elite_count.hash(h);
            m.settings.normal_type.hash(h);
            m.settings.elite_type.hash(h);
            m.settings.normal_recharge.hash(h);
            m.settings.elite_recharge.hash(h);
            m.aircraft.hash(h);
            m.remaining.hash(h);
            m.busy.hash(h);
            m.active.hash(h);
            m.target.hash(h);
            m.returned_at.hash(h);
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_test_link(&mut self, link: Option<u64>) {
        self.link = link;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_test_marker(&mut self, marker_owner: Option<u64>) {
        self.marker_owner = marker_owner;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl AirstrikeManager {
    /// A fixture's manager with every field given.
    pub fn from_raw_for_test(
        settings: AirstrikeSettings,
        aircraft: Vec<u64>,
        remaining: i32,
        busy: bool,
        active: bool,
        target: Option<u64>,
        returned_at: Option<i32>,
    ) -> Self {
        Self {
            settings,
            aircraft,
            remaining,
            busy,
            active,
            target,
            returned_at,
        }
    }

    /// A fixture's handle on the roster.
    pub fn aircraft_mut_for_test(&mut self) -> &mut Vec<u64> {
        &mut self.aircraft
    }
}
