//! Teleport and Chronosphere warp locomotor runtime state owned by `vera20k-sim-world`.

use crate::sim::sim_geo::DriveCoord;
use crate::sim::timer::CdTimer;

/// Phase within the ordinary teleport state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TeleportPhase {
    Relocate,
    ChronoDelay,
}

/// State for an in-progress ordinary teleport.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TeleportState {
    phase: TeleportPhase,
    destination: Option<DriveCoord>,
    delay_timer: CdTimer,
}

impl TeleportState {
    pub fn new(phase: TeleportPhase, destination: Option<DriveCoord>, delay_timer: CdTimer) -> Self {
        Self {
            phase,
            destination,
            delay_timer,
        }
    }

    pub fn phase(&self) -> TeleportPhase {
        self.phase
    }

    pub fn destination_coord(&self) -> Option<DriveCoord> {
        self.destination
    }

    pub fn delay_timer(&self) -> CdTimer {
        self.delay_timer
    }

    pub fn start_delay(&mut self, frame: i32, duration: i32) {
        self.delay_timer.start(frame, duration);
    }

    pub fn enter_chrono_delay(&mut self) {
        self.phase = TeleportPhase::ChronoDelay;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn chrono_delay_ticks(&self) -> u32 {
        self.delay_timer.duration().max(0) as u32
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn destination(&self) -> Option<DriveCoord> {
        self.destination
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn target_cell(&self) -> Option<(u16, u16)> {
        self.destination
            .map(|coord| ((coord.x / 256) as u16, (coord.y / 256) as u16))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(phase: TeleportPhase, rx: u16, ry: u16, ticks: u32) -> Self {
        Self {
            phase,
            destination: Some(DriveCoord::cell(rx, ry, 0)),
            delay_timer: CdTimer::started(0, ticks as i32),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_destination_for_test(&mut self, destination: DriveCoord) {
        self.destination = Some(destination);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ticks_for_test(&mut self, ticks: u32) {
        self.delay_timer = CdTimer::from_raw(self.delay_timer.start_frame(), ticks as i32);
    }

    pub fn warp_in_active(&self) -> bool {
        self.phase == TeleportPhase::ChronoDelay && self.delay_timer.duration() > 0
    }
}

/// Frames a Chronosphere warp-in waits before returning to active control.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct ChronoWarpDelay(i32);

impl ChronoWarpDelay {
    pub const fn get(self) -> i32 {
        self.0
    }

    pub fn store(&mut self, frames: i32) {
        self.0 = frames;
    }
}

/// Phobos `FootExt::LastWarpInDelay`: frames a Chronosphere warp-in keeps the
/// object frozen after its state machine ends (`0x719BD9`). Phobos'
/// `FootClass::AI` tail (`0x004DA54E`) takes one per frame, so a live count
/// freezes that frame and the object resumes on the frame after it reaches
/// zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct WarpInExtraDelay(i32);

impl WarpInExtraDelay {
    pub const fn get(self) -> i32 {
        self.0
    }

    /// Phobos' `max(delay, LastWarpInDelay)`: a new latch never shortens the
    /// delay an earlier one left running.
    pub fn keep_until(&mut self, frames: i32) {
        if frames > self.0 {
            self.0 = frames;
        }
    }

    /// One frame off, answering whether this frame's AI is frozen.
    pub fn take_frame(&mut self) -> bool {
        if self.0 > 0 {
            self.0 -= 1;
            true
        } else {
            false
        }
    }
}

/// Chronosphere warp progression carried on a piggybacked Teleport locomotor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChronoWarp {
    state: u8,
    pending_state: u8,
    timer: CdTimer,
    destination: DriveCoord,
    latched: bool,
    #[serde(rename = "warped_out")]
    legacy_warped_out: bool,
    warping_in: bool,
}

impl std::hash::Hash for ChronoWarp {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.state.hash(state);
        self.timer.hash(state);
        self.destination.hash(state);
        self.latched.hash(state);
        self.is_departing().hash(state);
        self.warping_in.hash(state);
        if self.pending_state != 0 {
            b"chrono-pending-v376".hash(state);
            self.pending_state.hash(state);
        }
    }
}

impl ChronoWarp {
    pub fn new(destination: DriveCoord, frame: u32) -> Self {
        Self {
            state: 0,
            pending_state: 0,
            timer: CdTimer::started(frame as i32, 0),
            destination,
            latched: true,
            legacy_warped_out: false,
            warping_in: false,
        }
    }

    pub fn reinforcement(destination: DriveCoord, frame: u32) -> Self {
        Self {
            latched: false,
            warping_in: true,
            ..Self::new(destination, frame)
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pending_state_for_test(&self) -> u8 {
        self.pending_state()
    }

    pub fn pending_state(&self) -> u8 {
        self.pending_state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_pending_state_for_test(&mut self, state: u8) {
        self.set_pending_state(state)
    }

    pub fn set_pending_state(&mut self, state: u8) {
        self.pending_state = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn state_for_test(&self) -> u8 {
        self.state()
    }

    pub fn state(&self) -> u8 {
        self.state
    }

    pub fn set_state(&mut self, state: u8) {
        self.state = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn timer_for_test(&self) -> CdTimer {
        self.timer()
    }

    pub fn timer(&self) -> CdTimer {
        self.timer
    }

    pub fn start_timer(&mut self, frame: u32, duration: i32) {
        self.timer.start(frame as i32, duration);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn destination_for_test(&self) -> DriveCoord {
        self.destination()
    }

    pub fn destination(&self) -> DriveCoord {
        self.destination
    }

    pub fn set_destination(&mut self, destination: DriveCoord) {
        self.destination = destination;
    }

    pub fn latched(&self) -> bool {
        self.latched
    }

    pub fn take_legacy_warp_out(&mut self) -> bool {
        std::mem::take(&mut self.legacy_warped_out)
    }

    pub fn is_departing(&self) -> bool {
        self.latched && matches!(self.state, 1 | 2)
    }

    pub fn warping_in(&self) -> bool {
        self.warping_in
    }

    pub fn set_bytes(&mut self, latched: bool, warping_in: bool) {
        self.latched = latched;
        self.warping_in = warping_in;
    }

    pub fn set_warping_in(&mut self, warping_in: bool) {
        self.warping_in = warping_in;
    }
}

/// Complete teleport locomotor runtime state.
#[derive(Debug, Default, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TeleportRuntime {
    resolved: Option<DriveCoord>,
    requested: bool,
    warp: Option<TeleportState>,
    #[serde(default)]
    chrono: Option<ChronoWarp>,
}

impl TeleportRuntime {
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_moving_for_test(&self) -> bool {
        self.is_moving()
    }

    pub fn is_moving(&self) -> bool {
        self.requested
    }

    pub fn warp(&self) -> Option<&TeleportState> {
        self.warp.as_ref()
    }

    pub fn take_warp(&mut self) -> Option<TeleportState> {
        self.warp.take()
    }

    pub fn clear_warp(&mut self) {
        self.warp = None;
    }

    pub fn install_warp(&mut self, warp: TeleportState) {
        self.warp = Some(warp);
    }

    pub fn arm_warp(&mut self, destination: DriveCoord, warp: TeleportState) {
        self.resolved = Some(destination);
        self.requested = true;
        self.warp = Some(warp);
    }

    pub fn mark_requested(&mut self) {
        self.requested = true;
    }

    pub fn clear_requested(&mut self) {
        self.requested = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn warp_mut_for_test(&mut self) -> Option<&mut TeleportState> {
        self.warp.as_mut()
    }

    pub fn store_resolved_option(&mut self, resolved: Option<DriveCoord>) {
        self.resolved = resolved;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_state_for_test(&mut self, state: Option<TeleportState>) {
        self.resolved = state.as_ref().and_then(|s| s.destination_coord());
        self.requested = state
            .as_ref()
            .is_some_and(|s| s.phase() == TeleportPhase::Relocate);
        self.warp = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn resolved_destination_for_test(&self) -> Option<DriveCoord> {
        self.resolved_destination()
    }

    pub fn resolved_destination(&self) -> Option<DriveCoord> {
        self.resolved
    }

    pub fn armed_destination(&self) -> Option<DriveCoord> {
        self.warp.as_ref().and_then(|warp| warp.destination)
    }

    pub fn chrono(&self) -> Option<&ChronoWarp> {
        self.chrono.as_ref()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn chrono_mut_for_test(&mut self) -> Option<&mut ChronoWarp> {
        self.chrono_mut()
    }

    pub fn chrono_mut(&mut self) -> Option<&mut ChronoWarp> {
        self.chrono.as_mut()
    }

    pub fn arm_chrono(&mut self, warp: ChronoWarp) {
        self.warp = None;
        self.chrono = Some(warp);
    }

    pub fn end_chrono(&mut self) {
        self.chrono = None;
        self.requested = false;
    }

    pub fn set_resolved_destination(&mut self, coord: DriveCoord) {
        self.resolved = Some(coord);
    }

    pub fn forget_resolved_destination(&mut self) {
        self.resolved = None;
    }

    pub fn stop(&mut self) {
        self.requested = false;
        if let Some(warp) = self.warp.as_mut() {
            warp.destination = None;
            if warp.phase == TeleportPhase::Relocate {
                self.warp = None;
            }
        }
    }
}
