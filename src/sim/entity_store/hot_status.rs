//! Packed 8-byte hot per-frame lifecycle and status flags column owned by
//! [`super::EntityStore`].
//!
//! All fields stay private so every underlying component owner (`ObjectLifecycle`,
//! `TerminalLifetime`, `PlayfieldMembership`, `OnBridge`, `Deactivation`, and
//! warp-out transitions) keeps closed ownership while hot movement, targeting,
//! combat, AI, and presentation scans read all six flags from a single dense
//! 8-byte `Copy` register without touching the cold `GameEntity` record.
//!
//! ## Dependency rules
//! - Part of `sim/`; depends only on `sim/` component owner types.
//! - `sim/` NEVER depends on `render/`, `ui/`, `audio/`, `net/`.

use crate::sim::movement::movement_bridge::OnBridge;
use crate::sim::powered_unit::Deactivation;
use crate::sim::world::{ObjectLifecycle, PlayfieldMembership, TerminalLifetime};

/// Hot per-frame lifecycle and status flags packed into one 8-byte `Copy`
/// SoA column element.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HotStatus {
    lifecycle: ObjectLifecycle,
    death: TerminalLifetime,
    in_playfield: PlayfieldMembership,
    on_bridge: OnBridge,
    deactivated: Deactivation,
    being_warped_out: bool,
}

const _: () = {
    assert!(std::mem::size_of::<HotStatus>() == 8);
};

impl HotStatus {
    /// Reconstruct from every wire-decoded status component.
    #[inline]
    pub(in crate::sim) const fn from_parts(
        lifecycle: ObjectLifecycle,
        death: TerminalLifetime,
        in_playfield: PlayfieldMembership,
        on_bridge: OnBridge,
        deactivated: Deactivation,
        being_warped_out: bool,
    ) -> Self {
        Self {
            lifecycle,
            death,
            in_playfield,
            on_bridge,
            deactivated,
            being_warped_out,
        }
    }

    #[inline]
    pub const fn lifecycle(self) -> ObjectLifecycle {
        self.lifecycle
    }

    #[inline]
    pub const fn death(self) -> TerminalLifetime {
        self.death
    }

    #[inline]
    pub(in crate::sim) const fn playfield_membership(self) -> PlayfieldMembership {
        self.in_playfield
    }

    /// Stored playfield membership flag.
    #[inline]
    pub const fn in_playfield(self) -> bool {
        self.in_playfield.get()
    }

    #[inline]
    pub const fn on_bridge_state(self) -> OnBridge {
        self.on_bridge
    }

    /// Whether the object currently stands on a bridge deck.
    #[inline]
    pub const fn on_bridge(self) -> bool {
        self.on_bridge.get()
    }

    #[inline]
    pub const fn deactivated(self) -> Deactivation {
        self.deactivated
    }

    /// Whether the object is offline for want of a powering building.
    #[inline]
    pub const fn is_offline(self) -> bool {
        self.deactivated.is_offline()
    }

    /// Whether the object is currently warped out (Temporal, ChronoWarp, or
    /// Ares building chronoshift).
    #[inline]
    pub const fn is_warped_out(self) -> bool {
        self.being_warped_out
    }

    /// Whether the object's lifecycle alive flag is set (independent of health
    /// and the death-sequence latch).
    #[inline]
    pub const fn is_object_alive(self) -> bool {
        self.lifecycle.object_alive()
    }

    /// Whether the object is off the map in limbo (factory, transport, etc.).
    #[inline]
    pub const fn in_limbo(self) -> bool {
        self.lifecycle.in_limbo()
    }

    /// Whether cell-list marking currently owns this object's cell membership.
    #[inline]
    pub const fn cell_marked(self) -> bool {
        self.lifecycle.cell_marked()
    }

    /// Whether the object is on a non-infantry death sequence or past UnInit.
    #[inline]
    pub const fn is_dying(self) -> bool {
        self.death.is_dying()
    }

    /// Alive lifecycle flag without the dying mark.
    #[inline]
    pub const fn is_active(self) -> bool {
        self.lifecycle.object_alive() && !self.death.is_dying()
    }

    /// Alive, cell-marked, outside limbo, and positive health.
    #[inline]
    pub const fn is_live_on_map(self, alive_health: bool) -> bool {
        self.lifecycle.object_alive()
            && self.lifecycle.cell_marked()
            && !self.lifecycle.in_limbo()
            && alive_health
    }

    /// Reachable during a cell-list scan (positive health, not dying, not in
    /// limbo, and alive lifecycle).
    #[inline]
    pub const fn reachable_in_cell_list(self, alive_health: bool) -> bool {
        alive_health
            && !self.death.is_dying()
            && !self.lifecycle.in_limbo()
            && self.lifecycle.object_alive()
    }

    /// Alive as per-object AI and unit firing evaluate it (active, and either
    /// positive health or currently crashing).
    #[inline]
    pub const fn is_ai_alive(self, alive_health: bool, crashing: bool) -> bool {
        self.is_active() && (alive_health || crashing)
    }

    #[inline]
    pub(crate) fn lifecycle_mut(&mut self) -> &mut ObjectLifecycle {
        &mut self.lifecycle
    }

    #[inline]
    pub(crate) fn death_mut(&mut self) -> &mut TerminalLifetime {
        &mut self.death
    }

    #[inline]
    pub(crate) fn in_playfield_mut(&mut self) -> &mut PlayfieldMembership {
        &mut self.in_playfield
    }

    #[inline]
    pub(crate) fn on_bridge_mut(&mut self) -> &mut OnBridge {
        &mut self.on_bridge
    }

    #[inline]
    pub(crate) fn deactivated_mut(&mut self) -> &mut Deactivation {
        &mut self.deactivated
    }

    /// Enter the shared warp-out state (Temporal erase head, ChronoWarp
    /// departure, or Ares building chronoshift).
    #[inline]
    pub(crate) fn enter_warp_out(&mut self) {
        self.being_warped_out = true;
    }

    /// Leave the shared warp-out state (Temporal chain release, ChronoWarp
    /// departure completion, or Ares building chronoshift finish).
    #[inline]
    pub(crate) fn exit_warp_out(&mut self) {
        self.being_warped_out = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn lifecycle_mut_for_test(&mut self) -> &mut ObjectLifecycle {
        &mut self.lifecycle
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn death_mut_for_test(&mut self) -> &mut TerminalLifetime {
        &mut self.death
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn on_bridge_mut_for_test(&mut self) -> &mut OnBridge {
        &mut self.on_bridge
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn deactivated_mut_for_test(&mut self) -> &mut Deactivation {
        &mut self.deactivated
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn set_in_playfield_for_test(&mut self, in_playfield: bool) {
        self.in_playfield.store(in_playfield);
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn set_on_bridge_for_test(&mut self, on_bridge: bool) {
        self.on_bridge.store(on_bridge);
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn set_warped_out_for_test(&mut self, warped: bool) {
        self.being_warped_out = warped;
    }
}
