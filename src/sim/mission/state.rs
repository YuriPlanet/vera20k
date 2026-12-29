//! Lossless mission selector values used by Mission authority.
//!
//! Native Mission selectors are signed dwords. This wrapper preserves every
//! raw bit while allowing checked access to the known `MissionType` vocabulary.

use super::{MISSION_COUNT, MissionDispatchTimer, MissionType};

/// A native-width Mission selector.
///
/// `-1` is the native no-mission sentinel. Values outside `0..=31` are retained
/// verbatim because native state and save data can contain unknown dwords.
#[repr(transparent)]
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct MissionId(i32);

impl MissionId {
    /// The native signed no-mission sentinel.
    pub const NONE: Self = Self(-1);

    /// Preserve a raw native selector without validation or normalization.
    #[inline]
    pub const fn from_raw(raw: i32) -> Self {
        Self(raw)
    }

    /// Return the raw signed dword.
    #[inline]
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Convert a known mission while translating the Rust vocabulary's idle
    /// discriminant to the native signed sentinel.
    #[inline]
    pub const fn from_known(known: MissionType) -> Self {
        if matches!(known, MissionType::None) {
            Self::NONE
        } else {
            Self(known as i32)
        }
    }

    /// Return the known mission represented by this selector.
    ///
    /// Unknown values and the signed no-mission sentinel remain distinguishable
    /// through [`MissionId::raw`] and are never normalized to `MissionType::None`.
    pub fn known(self) -> Option<MissionType> {
        let raw = self.0;
        if !(0..MISSION_COUNT as i32).contains(&raw) {
            return None;
        }
        MissionType::from_id(raw as u8)
    }

    /// Return the dispatch-table index only for known dispatched missions.
    #[cfg(any(test, feature = "test-support"))]
    pub fn dispatch_index(self) -> Option<usize> {
        let raw = self.0;
        (0..MISSION_COUNT as i32)
            .contains(&raw)
            .then_some(raw as usize)
    }
}

/// Exact native-width Mission state owned by one game object.
///
/// Field order mirrors the deterministic snapshot/hash contract.  The fields
/// stay private so all gameplay writes pass through a named compatibility or
/// exact-authority transition.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct MissionCom {
    current: MissionId,
    suspended: MissionId,
    queued: MissionId,
    movement_bypass_latch: u8,
    // Use existing alignment slack; never widen the dense mission column.
    // Packed ticket + two phase bits: armed (1), queued (2), current (3).
    // Phase 0 with a NONZERO ticket is a witnessed native pending raise;
    // the entire word zero (and only that word) means no trace.
    // Process-local diagnostics only, excluded from save/hash/equality.
    #[serde(skip)]
    deploy_trace: u16,
    handler_state: u32,
    mission_start_frame: u32,
    /// The mission AI counter (`MissionClass+0xC4`), which every techno
    /// steps on every AI visit. The store steps it without a mutable
    /// hand-out of the object ([`crate::sim::entity_store::EntityStore::count_mission_ai_visit`]).
    ai_counter: u32,
    dispatch_timer: MissionDispatchTimer,
}

// Pre-trace MissionCom: 32 bytes of 4-byte-aligned fields + one u8,
// rounded up to 36. Keep both the dense SoA column and HotRow within
// their original budgets; do not rely on a particular repr(Rust) field order.
const _: () = {
    assert!(std::mem::size_of::<MissionCom>() == 36);
    assert!(std::mem::align_of::<MissionCom>() == 4);
};

impl PartialEq for MissionCom {
    fn eq(&self, other: &Self) -> bool {
        self.current == other.current && self.suspended == other.suspended
            && self.queued == other.queued
            && self.movement_bypass_latch == other.movement_bypass_latch
            && self.handler_state == other.handler_state
            && self.mission_start_frame == other.mission_start_frame
            && self.ai_counter == other.ai_counter
            && self.dispatch_timer == other.dispatch_timer
    }
}
impl Eq for MissionCom {}

impl Default for MissionCom {
    #[inline]
    fn default() -> Self {
        Self::at_frame(0)
    }
}

impl MissionCom {
    /// Nonzero, monotonically allocated diagnostic tickets per CLI session.
    /// Fourteen ticket bits plus two continuation-state bits fit in u16.
    /// Exhaustion must reject traced admission, never wrap/reuse a ticket.
    pub const MAX_DEPLOY_TRACE_TICKET: u64 = (u16::MAX >> 2) as u64;

    /// Shared range check for CLI admission, native admission and packing.
    pub const fn valid_deploy_trace_ticket(ticket: u64) -> bool {
        ticket != 0 && ticket <= Self::MAX_DEPLOY_TRACE_TICKET
    }

    /// Construct native Mission state at the entity's construction frame.
    pub const fn at_frame(frame: u32) -> Self {
        Self {
            current: MissionId::NONE,
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(frame),
            deploy_trace: 0,
        }
    }

    pub const fn current(&self) -> MissionId {
        self.current
    }

    pub const fn suspended(&self) -> MissionId {
        self.suspended
    }

    pub const fn queued(&self) -> MissionId {
        self.queued
    }

    pub const fn movement_bypass_latch(&self) -> u8 {
        self.movement_bypass_latch
    }

    pub const fn handler_state(&self) -> u32 {
        self.handler_state
    }

    pub const fn mission_start_frame(&self) -> u32 {
        self.mission_start_frame
    }

    pub const fn ai_counter(&self) -> u32 {
        self.ai_counter
    }

    pub const fn dispatch_timer(&self) -> MissionDispatchTimer {
        self.dispatch_timer
    }

    /// Native effective selector: current when present, otherwise queued.
    pub fn effective(&self) -> MissionId {
        if self.current == MissionId::NONE {
            self.queued
        } else {
            self.current
        }
    }

    /// Committed known mission, mapping `MissionId::NONE` and unknown selectors
    /// to `MissionType::None`.
    #[inline]
    pub fn known_current(&self) -> MissionType {
        self.current.known().unwrap_or(MissionType::None)
    }

    /// Whether the effective mission is building construction.
    #[inline]
    pub fn is_construction(&self) -> bool {
        self.effective().known() == Some(MissionType::Construction)
    }

    /// Whether the effective mission is building sale.
    #[inline]
    pub fn is_selling(&self) -> bool {
        self.effective().known() == Some(MissionType::Selling)
    }

    /// Whether the effective mission is building construction or sale.
    #[inline]
    pub fn is_constructing_or_selling(&self) -> bool {
        matches!(
            self.effective().known(),
            Some(MissionType::Construction | MissionType::Selling)
        )
    }

    /// Whether the effective mission is gate `Open`.
    #[inline]
    pub fn is_open(&self) -> bool {
        self.effective().known() == Some(MissionType::Open)
    }

    /// Arm only around the exact native Deploy receiver's queue call.
    /// The queue write itself (not its Result) decides whether provenance
    /// transfers; a guarded/no-write repeated D cannot claim an old mission.
    pub fn arm_deploy_trace(&mut self, ticket: u64) {
        self.deploy_trace = if Self::valid_deploy_trace_ticket(ticket) {
            ((ticket as u16) << 2) | 1
        } else { 0 };
    }

    pub fn finish_deploy_trace_arm(&mut self) {
        if self.deploy_trace & 3 == 1 { self.deploy_trace = 0; }
    }

    pub fn current_deploy_trace_ticket(&self) -> u64 {
        if matches!(self.deploy_trace & 3, 0 | 3)
            && self.current.known() == Some(MissionType::Unload)
        {
            u64::from(self.deploy_trace >> 2)
        } else { 0 }
    }

    /// Evidence of a real native pending raise by this Unload continuation.
    /// A caller must additionally observe the live native pending flag.
    pub fn pending_deploy_trace_ticket(&self) -> u64 {
        if self.deploy_trace & 3 == 0 { self.current_deploy_trace_ticket() } else { 0 }
    }

    /// A fresh Unload attempt may use a current ticket; a retry must carry
    /// the actual pending-raise provenance. A stale tag after native clear
    /// cannot be used for a fresh attempt.
    pub fn deploy_trace_ticket_for_attempt(&self, native_pending: bool) -> u64 {
        if native_pending {
            self.pending_deploy_trace_ticket()
        } else if self.deploy_trace & 3 == 3 {
            self.current_deploy_trace_ticket()
        } else { 0 }
    }

    /// Called at the actual native flag raise, after reading its old value.
    /// An untraced/competing raise must not inherit another attempt's ticket.
    /// Existing pending intent is never claimed by a fresh ticket.
    pub fn note_deploy_trace_pending_raise(&mut self, ticket: u64, was_pending: bool) {
        let current = self.current_deploy_trace_ticket();
        if ticket != 0 && ticket == current
            && ticket == self.deploy_trace_ticket_for_attempt(was_pending)
        {
            self.deploy_trace &= !3;
        } else if current != 0 {
            self.deploy_trace = 0;
        }
    }

    pub fn assign_transition(&mut self, requested: MissionId, now: u32) {
        self.deploy_trace = 0;
        self.current = requested;
        self.queued = MissionId::NONE;
        self.movement_bypass_latch = 0;
        self.handler_state = 0;
        self.mission_start_frame = now;
        self.ai_counter = 0;
        self.dispatch_timer = MissionDispatchTimer::at_frame(now);
    }

    pub fn write_queue_and_clear_b8(&mut self, requested: MissionId) {
        self.deploy_trace = if self.deploy_trace & 3 == 1
            && requested.known() == Some(MissionType::Unload)
        { (self.deploy_trace & !3) | 2 } else { 0 };
        self.queued = requested;
        self.movement_bypass_latch = 0;
    }

    pub fn promote_queue(&mut self, now: u32) {
        self.deploy_trace = if self.deploy_trace & 3 == 2
            && self.queued.known() == Some(MissionType::Unload)
        { (self.deploy_trace & !3) | 3 } else { 0 };
        self.current = self.queued;
        self.queued = MissionId::NONE;
        self.movement_bypass_latch = 0;
        self.handler_state = 0;
        self.mission_start_frame = now;
        self.ai_counter = 0;
        self.dispatch_timer = MissionDispatchTimer::at_frame(now);
    }

    pub fn override_transition(&mut self, requested: MissionId) {
        self.deploy_trace = 0;
        self.suspended = if self.queued == MissionId::NONE {
            self.current
        } else {
            self.queued
        };
        self.current = requested;
        self.movement_bypass_latch = 0;
    }

    /// `+0xB0 = -1` outside a Restore: an object leaving its team drops its
    /// suspended mission (`TeamClass::Remove_Member @ 0x006EA9A3`).
    pub fn clear_suspended(&mut self) {
        self.suspended = MissionId::NONE;
    }

    pub fn restore_transition(&mut self) {
        self.deploy_trace = 0;
        self.current = self.suspended;
        self.suspended = MissionId::NONE;
        self.movement_bypass_latch = 0;
    }

    /// `+0xC4 += 1`, wrapping, for one AI visit (`0x006FA646..0x006FA64F`).
    pub fn count_ai_visit(&mut self) {
        self.ai_counter = self.ai_counter.wrapping_add(1);
    }

    /// Undo the single visit counted while checking an idle turn's hash.
    pub fn undo_probe_visit(&mut self) {
        self.ai_counter = self.ai_counter.wrapping_sub(1);
    }

    /// `+0xC4 = 0` outside an assignment: Unit and Infantry PerCellProcess
    /// zero it as the object enters a transport or building (`0x0073A6FC`,
    /// `0x0073A29E`, `0x0051A40E`, `0x0051A2B0`); a building's Mission_Attack
    /// and Mission_Guard zero it after their Gattling calls and on
    /// Mission_Attack's drop, CLOAKED and aim-only arms
    /// (`world::techno_ai::building_missions`).
    pub fn clear_ai_counter(&mut self) {
        self.ai_counter = 0;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn write_dispatch_epilogue_for_test(&mut self, start_frame: i32, delay: i32) {
        self.write_dispatch_epilogue(start_frame, delay)
    }

    pub fn write_dispatch_epilogue(&mut self, start_frame: i32, delay: i32) {
        self.dispatch_timer = MissionDispatchTimer::from_raw(start_frame, delay);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_handler_state_for_test(&mut self, value: u32) {
        self.set_handler_state(value)
    }

    /// Handler-owned FSM cursor write at the dispatch commit. Native mission
    /// handlers write the handler-state dword directly while executing; this is
    /// that write, performed by the host when it commits a handler step.
    pub fn set_handler_state(&mut self, value: u32) {
        self.handler_state = value;
    }

    /// Handler-owned `+0xB8 = 1` write. `UnitClass::Mission_Unload` state 4
    /// (`0x0073DCC7`) sets it immediately after its `Queue_Mission(Guard)`
    /// cleared it, so the queued Guard promotes past the moving-defer gate.
    pub fn set_movement_bypass_latch(&mut self) {
        self.movement_bypass_latch = 1;
    }

    /// `+0xB8 = 1` after an exact `Queue_Mission` its caller verified
    /// (`JumpjetLocomotionClass::Move_To`'s lift tail, `0x0054B496`).
    pub fn set_movement_bypass_after_verified_queue(&mut self) {
        self.set_movement_bypass_latch();
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy)]
pub struct MissionTestFixture {
    pub current: MissionId,
    pub suspended: MissionId,
    pub queued: MissionId,
    pub movement_bypass_latch: u8,
    pub handler_state: u32,
    pub mission_start_frame: u32,
    pub ai_counter: u32,
    pub dispatch_timer: MissionDispatchTimer,
}

#[cfg(any(test, feature = "test-support"))]
impl MissionCom {
    /// A handler mid-mission: `current` holding Mission+0xBC `handler_state`,
    /// the other fields kept.
    pub fn set_current_for_test(&mut self, current: MissionId, handler_state: u32) {
        self.deploy_trace = 0;
        self.current = current;
        self.handler_state = handler_state;
    }

    pub fn apply_test_fixture(&mut self, fixture: MissionTestFixture) {
        self.deploy_trace = 0;
        self.current = fixture.current;
        self.suspended = fixture.suspended;
        self.queued = fixture.queued;
        self.movement_bypass_latch = fixture.movement_bypass_latch;
        self.handler_state = fixture.handler_state;
        self.mission_start_frame = fixture.mission_start_frame;
        self.ai_counter = fixture.ai_counter;
        self.dispatch_timer = fixture.dispatch_timer;
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;

    #[test]
    fn deploy_trace_follows_actual_queue_write_and_promotion_only() {
        let unload = MissionId::from_known(MissionType::Unload);
        let guard = MissionId::from_known(MissionType::Guard);
        let mut m = MissionCom::at_frame(0);
        let original = m;
        m.arm_deploy_trace(7);
        assert_eq!(m, original); // diagnostics never change native equality
        assert_eq!(crate::util::save_codec::serialize(&m).unwrap(),
                   crate::util::save_codec::serialize(&original).unwrap());
        m.finish_deploy_trace_arm();
        assert_eq!(m.current_deploy_trace_ticket(), 0);
        m.arm_deploy_trace(7);
        m.write_queue_and_clear_b8(unload);
        m.finish_deploy_trace_arm();
        assert_eq!(m.current_deploy_trace_ticket(), 0);
        m.promote_queue(4);
        assert_eq!(m.current_deploy_trace_ticket(), 7);
        m.write_queue_and_clear_b8(guard);
        assert_eq!(m.current_deploy_trace_ticket(), 0);
        m.arm_deploy_trace(8);
        m.write_queue_and_clear_b8(unload);
        m.finish_deploy_trace_arm();
        m.promote_queue(5);
        assert_eq!(m.current_deploy_trace_ticket(), 8);
        m.override_transition(guard);
        m.restore_transition();
        assert_eq!(m.current_deploy_trace_ticket(), 0);
    }

    #[test]
    fn deploy_pending_provenance_requires_real_raise_and_live_matching_mission() {
        let unload = MissionId::from_known(MissionType::Unload);
        let guard = MissionId::from_known(MissionType::Guard);
        let start = |ticket| {
            let mut m = MissionCom::at_frame(0);
            m.arm_deploy_trace(ticket);
            m.write_queue_and_clear_b8(unload);
            m.finish_deploy_trace_arm();
            m.promote_queue(4);
            m
        };

        // A promoted mission is not yet proof of a native pending raise.
        let mut m = start(7);
        assert_eq!(m.deploy_trace_ticket_for_attempt(false), 7);
        assert_eq!(m.deploy_trace_ticket_for_attempt(true), 0);
        assert_eq!(m.pending_deploy_trace_ticket(), 0);
        let untagged = start(0);
        m.note_deploy_trace_pending_raise(7, false);
        assert_eq!(m.pending_deploy_trace_ticket(), 7);
        assert_eq!(m.current_deploy_trace_ticket(), 7);
        assert_eq!(m.deploy_trace_ticket_for_attempt(true), 7);
        assert_eq!(m.deploy_trace_ticket_for_attempt(false), 0);
        assert_eq!(m, untagged);
        let bytes = crate::util::save_codec::serialize(&m).unwrap();
        assert_eq!(bytes, crate::util::save_codec::serialize(&untagged).unwrap());
        let restored: MissionCom = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored.pending_deploy_trace_ticket(), 0);

        // Tagged retry retains its own provenance.
        m.note_deploy_trace_pending_raise(7, true);
        assert_eq!(m.pending_deploy_trace_ticket(), 7);
        // A competing/untraced raise cannot claim the old ticket.
        m.note_deploy_trace_pending_raise(0, true);
        assert_eq!(m.pending_deploy_trace_ticket(), 0);
        // Preexisting native intent cannot be attributed to a fresh command.
        let mut m = start(8);
        m.note_deploy_trace_pending_raise(8, true);
        assert_eq!(m.pending_deploy_trace_ticket(), 0);
        let mut m = start(9);
        m.note_deploy_trace_pending_raise(9, false);
        // Native clear followed by a new raise without a valid provenance.
        m.note_deploy_trace_pending_raise(0, false);
        assert_eq!(m.pending_deploy_trace_ticket(), 0);
        let mut m = start(10);
        m.note_deploy_trace_pending_raise(10, false);
        m.write_queue_and_clear_b8(guard);
        assert_eq!(m.pending_deploy_trace_ticket(), 0);
        let mut m = start(11);
        m.note_deploy_trace_pending_raise(11, false);
        m.override_transition(guard);
        m.restore_transition();
        assert_eq!(m.pending_deploy_trace_ticket(), 0);
        assert_eq!(std::mem::size_of::<MissionCom>(), 36);
    }

    #[test]
    fn deploy_trace_ticket_bounds_never_alias_and_save_drops_provenance() {
        let max = MissionCom::MAX_DEPLOY_TRACE_TICKET;
        assert_eq!(max, 16_383);
        assert_eq!(std::mem::size_of::<MissionCom>(), 36);
        assert_eq!(std::mem::align_of::<MissionCom>(), 4);
        let unload = MissionId::from_known(MissionType::Unload);

        let promote = |ticket| {
            let mut m = MissionCom::at_frame(0);
            m.arm_deploy_trace(ticket);
            m.write_queue_and_clear_b8(unload);
            m.finish_deploy_trace_arm();
            m.promote_queue(4);
            m
        };
        for ticket in [1, max - 1, max] {
            assert!(MissionCom::valid_deploy_trace_ticket(ticket));
            let m = promote(ticket);
            assert_eq!(m.current_deploy_trace_ticket(), ticket);
            let untraced = promote(0);
            assert_eq!(m, untraced);
            let bytes = crate::util::save_codec::serialize(&m).unwrap();
            assert_eq!(bytes, crate::util::save_codec::serialize(&untraced).unwrap());
            let restored: MissionCom = crate::util::save_codec::deserialize(&bytes).unwrap();
            assert_eq!(restored, m);
            assert_eq!(restored.current_deploy_trace_ticket(), 0);
        }
        // max+2 would alias ticket 1 if truncated without validation.
        for ticket in [0, max + 1, max + 2, u64::MAX] {
            assert!(!MissionCom::valid_deploy_trace_ticket(ticket));
            assert_eq!(promote(ticket).current_deploy_trace_ticket(), 0);
        }
    }

    #[test]
    fn none_is_signed_minus_one_not_enum_ff() {
        assert_eq!(MissionId::NONE.raw(), -1);
        assert_eq!(MissionId::from_known(MissionType::None), MissionId::NONE);
        assert_eq!(MissionId::NONE.known(), None);
        assert_eq!(MissionId::NONE.dispatch_index(), None);
        assert_ne!(MissionId::NONE.raw(), MissionType::None as i32);
    }

    #[test]
    fn high_bit_and_enum_idle_raw_values_remain_unknown() {
        for raw in [i32::MIN, -2, MissionType::None as i32, i32::MAX] {
            let id = MissionId::from_raw(raw);

            assert_eq!(id.raw(), raw);
            assert_eq!(id.known(), None);
            assert_eq!(id.dispatch_index(), None);
        }
    }

    #[test]
    fn mission_state_constructor_uses_exact_native_initial_values() {
        let state = MissionCom::at_frame(37);

        assert_eq!(state.current(), MissionId::NONE);
        assert_eq!(state.suspended(), MissionId::NONE);
        assert_eq!(state.queued(), MissionId::NONE);
        assert_eq!(state.movement_bypass_latch(), 0);
        assert_eq!(state.handler_state(), 0);
        assert_eq!(state.mission_start_frame(), 0);
        assert_eq!(state.ai_counter(), 0);
        assert_eq!(state.dispatch_timer(), MissionDispatchTimer::at_frame(37));
    }

    #[test]
    fn mission_state_serde_preserves_unknown_raw_selectors() {
        let mut state = MissionCom::at_frame(37);
        state.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_raw(i32::MIN),
            suspended: MissionId::from_raw(0x1234_5678),
            queued: MissionId::from_raw(i32::MAX),
            movement_bypass_latch: 0xa5,
            handler_state: 0x1122_3344,
            mission_start_frame: 0x5566_7788,
            ai_counter: 0x99aa_bbcc,
            dispatch_timer: MissionDispatchTimer::from_raw(-17, -29),
        });

        let bytes = crate::util::save_codec::serialize(&state).expect("serialize Mission state");
        let restored: MissionCom =
            crate::util::save_codec::deserialize(&bytes).expect("deserialize Mission state");

        assert_eq!(restored, state);
    }
}
