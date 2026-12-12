//! Per-entity parasite and grapple component state owned by `vera20k-sim-world`.

use crate::rules::object_type::ObjectType;
use crate::sim::authority_tokens::AnimHolderAuthority;
use crate::sim::timer::CdTimer;

/// Frames after firing before another parasite shot at the same target is admitted.
pub const LAUNCH_LOCK_FRAMES: u32 = 0x14;

/// Forced-release suppression timer duration in frames.
pub const FORCED_RELEASE_SUPPRESSION_FRAMES: i32 = 50;

/// Chrono-warp suppression timer duration for a naval eater in frames.
pub const CHRONO_WARP_SUPPRESSION_FRAMES: i32 = 500;

/// Retained grapple animation and phase progression for naval organic parasites.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct GrappleState {
    anim: Option<u64>,
    phase: i32,
    stage: i32,
    delay: i32,
    invalidated: bool,
}

impl GrappleState {
    pub fn anim(&self) -> Option<u64> {
        self.anim
    }

    pub fn phase(&self) -> i32 {
        self.phase
    }

    pub fn stage(&self) -> i32 {
        self.stage
    }

    pub fn delay(&self) -> i32 {
        self.delay
    }

    pub fn invalidated(&self) -> bool {
        self.invalidated
    }

    /// Clear phase, stage, and delay back to idle while returning any held animation id.
    pub fn reset_progress(&mut self) -> Option<u64> {
        self.phase = 0;
        self.stage = 0;
        self.delay = 0;
        self.anim
    }

    /// Reset all grapple fields to default.
    pub fn clear_all(&mut self) {
        *self = Self::default();
    }

    /// Advance the grapple delay counter by one frame; returns `Some((stage, anim))`
    /// when a cadence boundary advances the stage, or `None` while waiting.
    pub fn step_cadence(&mut self, cadence: i32) -> Option<(i32, Option<u64>)> {
        self.delay = self.delay.wrapping_add(1);
        if self.delay < cadence {
            return None;
        }
        self.delay = 0;
        self.stage = self.stage.wrapping_add(1);
        Some((self.stage, self.anim))
    }

    /// Transition to a new grapple phase with zeroed stage and delay.
    pub fn enter_phase(&mut self, phase: i32) {
        self.phase = phase;
        self.stage = 0;
        self.delay = 0;
    }

    /// Mark the held grapple animation expired if it matches `expired`.
    pub fn expire_anim(&mut self, expired: u64) -> bool {
        if self.anim == Some(expired) {
            self.anim = None;
            self.invalidated = true;
            true
        } else {
            false
        }
    }
}

/// Retained per-owner parasite manager fields.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ParasiteState {
    victim: Option<u64>,
    suppression: CdTimer,
    damage: CdTimer,
    grapple: GrappleState,
}

impl std::hash::Hash for ParasiteState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.victim.hash(state);
        self.suppression.hash(state);
        self.damage.hash(state);
        if self.grapple != Default::default() {
            b"parasite-grapple-v371".hash(state);
            self.grapple.hash(state);
        }
    }
}

impl ParasiteState {
    pub fn constructed(frame: u32) -> Self {
        Self {
            victim: None,
            suppression: CdTimer::started(frame as i32, 0),
            damage: CdTimer::started(frame as i32, 0),
            grapple: Default::default(),
        }
    }

    pub fn victim(&self) -> Option<u64> {
        self.victim
    }

    pub fn attach_victim(&mut self, victim: u64) {
        self.victim = Some(victim);
    }

    pub fn detach_victim(&mut self) {
        self.victim = None;
    }

    pub fn is_suppressed(&self, frame: u32) -> bool {
        self.suppression.remaining(frame as i32) != 0
    }

    pub fn damage_due(&self, frame: u32) -> bool {
        self.damage.expired(frame as i32)
    }

    pub fn arm_damage_timer(&mut self, frame: u32, duration: i32) {
        self.damage = CdTimer::started(frame as i32, duration);
    }

    pub fn grapple(&self) -> &GrappleState {
        &self.grapple
    }

    pub fn grapple_mut(&mut self) -> &mut GrappleState {
        &mut self.grapple
    }

    pub fn grapple_anim(&self) -> Option<u64> {
        self.grapple.anim()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_victim_for_test(&mut self, victim: Option<u64>) {
        self.victim = victim;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn suppression(&self) -> &CdTimer {
        &self.suppression
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn grapple_timers_for_test(&self) -> (CdTimer, CdTimer) {
        (self.suppression, self.damage)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn grapple_progress_for_test(&self) -> (i32, i32, i32, bool) {
        let progress = &self.grapple;
        (
            progress.phase,
            progress.stage,
            progress.delay,
            progress.invalidated,
        )
    }

    pub fn suppress(&mut self, frame: u32, duration: i32) {
        self.suppression = CdTimer::started(frame as i32, duration);
    }

    pub fn restart_timers_after_load(&mut self, frame: u32) {
        self.suppression = CdTimer::started(frame as i32, 0);
        self.damage = CdTimer::started(frame as i32, 0);
    }
}

/// Per-unit parasite ownership, attached eater link, launch lock, paralysis,
/// and reselect-after-limbo memo.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct FootParasite {
    class: Option<Box<ParasiteState>>,
    eater: Option<u64>,
    launch_lock: u32,
    paralysis: CdTimer,
    limbo_reselect: bool,
}

impl FootParasite {
    pub fn new(construction_frame: u32) -> Self {
        Self {
            paralysis: CdTimer::started(construction_frame as i32, 0),
            ..Self::default()
        }
    }

    pub fn class(&self) -> Option<&ParasiteState> {
        self.class.as_deref()
    }

    pub fn class_mut(&mut self) -> Option<&mut ParasiteState> {
        self.class.as_deref_mut()
    }

    pub fn eater(&self) -> Option<u64> {
        self.eater
    }

    pub fn attach_eater(&mut self, owner: u64) {
        self.eater = Some(owner);
    }

    pub fn clear_eater(&mut self) {
        self.eater = None;
    }

    pub fn is_infested(&self) -> bool {
        self.eater.is_some()
    }

    pub fn launch_lock(&self) -> u32 {
        self.launch_lock
    }

    pub fn arm_launch_lock(&mut self, frame: u32) {
        self.launch_lock = frame.wrapping_add(LAUNCH_LOCK_FRAMES);
    }

    pub fn limbo_reselect(&self) -> bool {
        self.limbo_reselect
    }

    pub fn mark_limbo_reselect(&mut self) {
        self.limbo_reselect = true;
    }

    pub fn clear_limbo_reselect(&mut self) {
        self.limbo_reselect = false;
    }

    pub fn suppress_parasite(&mut self, frame: u32, duration: i32) {
        if let Some(class) = self.class_mut() {
            class.suppress(frame, duration);
        }
    }

    pub fn paralysis(&self) -> CdTimer {
        self.paralysis
    }

    pub fn is_paralyzed(&self, frame: u32) -> bool {
        self.paralysis.remaining(frame as i32) != 0
    }

    pub fn arm_paralysis(&mut self, frame: u32, duration: i32) {
        self.paralysis = CdTimer::started(frame as i32, duration);
    }

    pub fn allocate_class(&mut self, frame: u32) {
        self.class = Some(Box::new(ParasiteState::constructed(frame)));
    }

    pub fn end_paralysis(&mut self, frame: u32) {
        self.paralysis = CdTimer::started(frame as i32, 0);
    }

    pub fn restart_timers_after_load(&mut self, frame: u32) {
        if let Some(class) = self.class_mut() {
            class.restart_timers_after_load(frame);
        }
    }

    /// Begin a naval organic grapple with an optional held animation handle.
    pub fn begin_grapple(&mut self, anim: Option<u64>, _: AnimHolderAuthority) -> Option<()> {
        let grapple = &mut self.class_mut()?.grapple;
        grapple.anim = anim;
        grapple.phase = 1;
        grapple.stage = 0;
        grapple.delay = 0;
        Some(())
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FootParasite {
    pub fn set_eater_for_test(&mut self, eater: Option<u64>) {
        crate::sim::authority_tokens::NameNote::fixture();
        self.eater = eater;
    }

    pub fn set_paralysis_for_test(&mut self, paralysis: CdTimer) {
        self.paralysis = paralysis;
    }
}

/// Naval+Organic owners use the grapple progression instead of ordinary bites.
pub fn owner_uses_grapple(object: &ObjectType) -> bool {
    object.naval && object.organic
}
