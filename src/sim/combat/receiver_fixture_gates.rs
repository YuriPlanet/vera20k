//! Test-fixture gate readers shared by [`super`] and sibling combat modules.
//!
//! In production `ReceiverFixture` is a zero-sized type and every gate reduces
//! to a constant.

#[cfg(any(test, feature = "test-support"))]
use super::TiberiumReductionRequest;
use crate::sim::world::gated::ReceiverFixture;

#[inline]
pub(in crate::sim::combat) fn callbacks_enabled(receiver_fixture: &ReceiverFixture) -> bool {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = receiver_fixture;
    #[cfg(any(test, feature = "test-support"))]
    if receiver_fixture.is_some() {
        return false;
    }
    true
}

#[inline]
pub(super) fn receiver_tick(receiver_fixture: &ReceiverFixture, binary_frame: u32) -> u64 {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = receiver_fixture;
    #[cfg(any(test, feature = "test-support"))]
    if let Some(fixture) = receiver_fixture.as_ref() {
        return fixture.current_tick;
    }
    u64::from(binary_frame)
}

#[inline]
pub(in crate::sim::combat) fn sound_enabled_in(receiver_fixture: &ReceiverFixture) -> bool {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = receiver_fixture;
    #[cfg(any(test, feature = "test-support"))]
    if let Some(fixture) = receiver_fixture.as_ref() {
        return fixture.sound_enabled;
    }
    true
}

#[inline]
pub(in crate::sim::combat) fn fog_enabled_in(receiver_fixture: &ReceiverFixture) -> bool {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = receiver_fixture;
    #[cfg(any(test, feature = "test-support"))]
    if let Some(fixture) = receiver_fixture.as_ref() {
        return fixture.fog_enabled;
    }
    true
}

#[inline]
pub(in crate::sim::combat) fn radiation_enabled(receiver_fixture: &ReceiverFixture) -> bool {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = receiver_fixture;
    #[cfg(any(test, feature = "test-support"))]
    if let Some(fixture) = receiver_fixture.as_ref() {
        return fixture.radiation_enabled;
    }
    true
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn append_fixture_tiberium(
    receiver_fixture: &mut ReceiverFixture,
    out: &mut Vec<TiberiumReductionRequest>,
) {
    if let Some(fixture) = receiver_fixture.as_mut() {
        out.append(&mut fixture.deferred_tiberium);
    }
}
