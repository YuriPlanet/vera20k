//! The oil derrick's ProduceCash timer, which `credit_income` arms.

use crate::sim::anim_class::AnimId;
use crate::sim::timer::CdTimer;

/// `BuildingClass+0x6D0`/`+0x6D8` ProduceCash timer (oil derricks).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProduceCash {
    /// Seeded to the constructor's dead state (`start = construction frame`,
    /// `duration = 0`, `BuildingClass::Constructor @ 0x0043B92B..0x0043B937`);
    /// only a capture from a `MultiplayPassive` house (`BuildingClass::
    /// ChangeOwner @ 0x004482DB..0x004482F9`), Grand_Opening
    /// (`0x00445FA5..0x00445FC8`) and the re-arm in `BuildingClass::Update @
    /// 0x0043FD5B..0x0043FD86` give it a duration. `+0x6D4`, the middle dword,
    /// is scratch the fire test never reads. Zero-duration on every
    /// non-derrick object. Hashed (v135) and persisted.
    timer: CdTimer,
}

impl ProduceCash {
    /// The constructor's dead timer, started at `construction_frame`.
    pub fn new(construction_frame: u32) -> Self {
        Self {
            timer: CdTimer::started(construction_frame as i32, 0),
        }
    }

    /// The ProduceCash timer.
    pub fn timer(&self) -> CdTimer {
        self.timer
    }

    /// The timer, for `credit_income`'s walk over a building's cash timers.
    pub fn timer_mut(&mut self) -> &mut CdTimer {
        &mut self.timer
    }

    /// Start the timer at `frame` with `delay` (`ProduceCashDelay`).
    pub fn arm(&mut self, frame: u32, delay: i32) {
        self.timer = CdTimer::started(frame as i32, delay);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn arm_for_test(&mut self, frame: u32, delay: i32) {
        self.arm(frame, delay);
    }
}

/// The Floating Disc drain link pair, `TechnoClass+0x1CC`/`+0x1D0`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Drain {
    /// `TechnoClass+0x1CC DrainTarget`: the building this object is draining
    /// (Floating Disc). Set by `Fire_At`'s `DrainWeapon` arm
    /// (`install_drain_link`), cleared by `UnitClass::AI`'s cell recheck,
    /// the ally check in `AI_Update`, pointer expiry and the death arm of
    /// `TechnoClass::ReceiveDamage` (`0x007020B1`, `0x00702102`). Hashed
    /// (v135) and persisted.
    target: Option<u64>,
    /// `TechnoClass+0x1D0 DrainingMe`: the object draining this one, the
    /// reciprocal of `target`. The victim's `AI_Update` reads it for the money
    /// transfer. Hashed (v135) and persisted.
    draining_me: Option<u64>,
    /// `TechnoClass+0x1D4 DrainAnim`: the drainer's `DrainAnimationType=`
    /// anim (`attach_drain_anim`), un-initialized by every native break of
    /// the link. Persisted (v422); not hashed, since the anim and its owner
    /// are hashed with the anims.
    anim: Option<AnimId>,
}

impl crate::util::sparse::SparseDefault for Drain {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<Drain> = std::sync::LazyLock::new(Drain::default);
        &DEFAULT
    }
}

impl Drain {
    /// The drainer's `DrainAnimationType=` anim, if any.
    pub fn anim(&self) -> Option<AnimId> {
        self.anim
    }

    /// `Fire_At`'s `DrainWeapon` arm links the victim (`+0x1D0`) to its
    /// drainer, in `credit_income::install_drain_link`.
    pub fn drained_by(&mut self, drainer: u64) {
        self.draining_me = Some(drainer);
    }

    /// The same arm links the drainer (`+0x1CC`) to its victim.
    pub fn drain(&mut self, victim: u64) {
        self.target = Some(victim);
    }

    /// A break of the link clears the victim's `+0x1D0`.
    pub fn end_drained(&mut self) {
        self.draining_me = None;
    }

    /// A break of the link clears the drainer's `+0x1CC`.
    pub fn end_drain(&mut self) {
        self.target = None;
    }

    /// The drainer's new `DrainAnimationType=` anim (`+0x1D4`).
    pub fn attach_anim(&mut self, anim: AnimId) {
        self.anim = Some(anim);
    }

    /// Every native break of the link un-initializes `+0x1D4`.
    pub fn take_anim(&mut self) -> Option<AnimId> {
        self.anim.take()
    }

    /// The building this object is draining.
    pub fn target(&self) -> Option<u64> {
        self.target
    }

    /// The object draining this one.
    pub fn draining_me(&self) -> Option<u64> {
        self.draining_me
    }

    /// Neither drain step can act: no link either way and no ray
    /// (`drain_common_step`, `drain_unit_ai_step`).
    pub fn is_idle(&self) -> bool {
        self.target.is_none() && self.draining_me.is_none() && self.anim.is_none()
    }

    /// The anim's own expiry clears the matching `+0x1D4`: its owner
    /// callback (`0x00710427..0x0071042F`) and PointerExpired
    /// (`0x00707930..0x00707938`).
    pub fn expire_anim(&mut self, anim: AnimId) {
        if self.anim == Some(anim) {
            self.anim = None;
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drain {
    pub fn set_target_for_test(&mut self, target: Option<u64>) {
        self.target = target;
    }

    pub fn set_draining_me_for_test(&mut self, draining_me: Option<u64>) {
        self.draining_me = draining_me;
    }
}
