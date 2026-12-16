//! Pure combat component state and event data structs owned by
//! `vera20k-sim-world` and shared across sibling simulation crates.

use crate::sim::combat::target_kind::TargetKind;
use crate::sim::intern::InternedId;
use crate::sim::projectile::coord::ProjectileCoord;
use crate::sim::timer::CdTimer;

/// Presentation combat-light requests emitted in deterministic receiver order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatLightRequest {
    /// Impact light (invulnerability, bright projectiles, and warhead impacts).
    Impact {
        target_id: Option<u64>,
        damage: i32,
        warhead_ref: InternedId,
        coord: ProjectileCoord,
        force_create: bool,
        flags: u32,
    },
    /// Persistent spark spotlight request.
    Spark {
        coord: ProjectileCoord,
        base_size: i32,
    },
    /// Shield hit-flash light request with optional channel masks.
    ShieldHitFlash {
        coord: ProjectileCoord,
        base_size: i32,
        flags: u32,
    },
}

impl CombatLightRequest {
    /// Phobos `DoFlash_CombatLightOptions` (`Misc/Hooks.LightEffects.cpp`,
    /// hook `0x48A62E`): with the Phobos switch on, every flash that carries a
    /// warhead consumes one `Randomizer::Global` draw (`main_rng`, the process
    /// Main cell) before anything else in the hook; the flash is skipped when
    /// `CombatLightChance < rolled double`. Default 1.0 still consumes the
    /// draw. Without Phobos, or for a null warhead, the hook does not draw.
    pub fn phobos_flash_chance_passes(
        phobos: bool,
        warhead: Option<&crate::rules::warhead_type::WarheadType>,
        main_rng: &mut crate::sim::rng::SimRng,
    ) -> bool {
        let (true, Some(warhead)) = (phobos, warhead) else {
            return true;
        };
        !(warhead.combat_light_chance() < main_rng.random_double())
    }
}

/// One projectile detonation's screen-shake writes, in X-then-Y order.
/// `None` leaves that axis' prior value untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenShakeUpdate {
    pub x: Option<i32>,
    pub y: Option<i32>,
}

/// Client-local tactical battlefield rectangle in VERA world pixels.
///
/// The app copies it onto the simulation before each tick so local
/// presentation rules can ask whether a detonation point is on screen without
/// the simulation depending on the camera or render layers. It is not saved,
/// hashed, or part of the simulation state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalTacticalView {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

impl LocalTacticalView {
    /// Build the view from its top-left corner and extent in world pixels, the
    /// same form as the presentation layer's tactical admission rectangle.
    pub fn from_corner_size(corner: [f32; 2], size: [f32; 2]) -> Self {
        Self {
            left: corner[0],
            top: corner[1],
            width: size[0],
            height: size[1],
        }
    }

    /// Top-left corner and extent in world pixels, for the presentation
    /// layer's matching tactical admission rectangle.
    pub fn corner_and_size(self) -> ([f32; 2], [f32; 2]) {
        ([self.left, self.top], [self.width, self.height])
    }

    /// Whether `point` is visible to native `TacticalClass::CoordsToClient`
    /// (`0x006D2140`, inlined in YRpp): the tactical battlefield padded by 360
    /// world pixels left/right and 180 up/down, with inclusive edges.
    pub fn contains_world_point(self, point: (f32, f32)) -> bool {
        let x = point.0 - self.left;
        let y = point.1 - self.top;
        x >= -360.0 && x <= self.width + 360.0 && y >= -180.0 && y <= self.height + 180.0
    }
}

/// Which weapon slot a unit is using for an engagement.
///
/// Used to resolve the firing offset from art rules:
/// Primary -> `PrimaryFireFLH`, Secondary -> `SecondaryFireFLH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum WeaponSlot {
    Primary,
    Secondary,
    /// Battle Bunker crew selection. Value 2 is already the delayed support-beam hash tag.
    BunkerAir = 3,
}

/// Sentinel weapon index for garrisoned Battle Bunker air-targeting guns.
pub const BUNKER_AIR_WEAPON: i32 = i32::MAX;

impl WeaponSlot {
    pub fn from_index(index: i32) -> Self {
        match index {
            BUNKER_AIR_WEAPON => Self::BunkerAir,
            1 => Self::Secondary,
            _ => Self::Primary,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            Self::Primary => 0,
            Self::Secondary => 1,
            Self::BunkerAir => BUNKER_AIR_WEAPON,
        }
    }
}

/// Per-entity berserk status and countdown timer.
///
/// The time is the exact distance-zero damage kernel result, so it
/// deliberately remains signed rather than becoming a Rust duration type.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct BerserkState {
    active: bool,
    timer: i32,
}

impl BerserkState {
    /// Not berserk, with no time left. Equal to the `Default` value.
    pub const CALM: Self = Self {
        active: false,
        timer: 0,
    };

    /// The object is berserk.
    pub const fn is_active(self) -> bool {
        self.active
    }

    /// The time left.
    pub const fn timer(self) -> i32 {
        self.timer
    }

    /// A fixture's state.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(active: bool, timer: i32) -> Self {
        Self { active, timer }
    }

    /// Install a fixture's byte.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_active_for_test(&mut self, active: bool) {
        self.active = active;
    }

    /// Install a fixture's time.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_timer_for_test(&mut self, timer: i32) {
        self.timer = timer;
    }

    /// Start or refresh berserk duration. Returns true if this hit turned the
    /// object berserk for the first time.
    pub fn start(&mut self, time: i32) -> bool {
        self.timer = time;
        !std::mem::replace(&mut self.active, true)
    }

    /// Phobos Psychedelic transition write: install the combined `duration`;
    /// `activates` is true when the hook resumes the stock active/team/target
    /// block (`duration > 0`). A zero/negative Phobos result writes the timer
    /// and jumps past `0x701D71..0x701DB9`, leaving `active` untouched.
    pub fn apply_psychedelic(&mut self, duration: i32, activates: bool) {
        self.timer = duration;
        if activates {
            self.active = true;
        }
    }

    /// Advance the per-frame berserk countdown; returns true when it expires.
    pub fn count_down(&mut self) -> bool {
        if !self.active {
            return false;
        }
        self.timer = self.timer.wrapping_sub(1);
        if self.timer > 0 {
            return false;
        }
        *self = Self::default();
        true
    }
}

/// Retained kill-attribution and destruction-booked guard on an entity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KillRecord {
    #[serde(skip)]
    killed_by: Option<InternedId>,
    #[serde(default)]
    destruction_recorded: bool,
}

impl KillRecord {
    /// The house credited with the kill.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn killer(self) -> Option<InternedId> {
        self.killed_by
    }

    /// The object's destruction is closed: credited or removed.
    pub const fn is_recorded(self) -> bool {
        self.destruction_recorded
    }

    /// UnInit or Destroy closed the record, booking nothing.
    pub fn close(&mut self) {
        self.destruction_recorded = true;
    }

    /// Record killer credit and optionally mark destruction booked.
    pub fn record_credit(&mut self, killer: Option<InternedId>, mark_recorded: bool) {
        self.killed_by = killer;
        if mark_recorded {
            self.destruction_recorded = true;
        }
    }

    /// Drop the credit and the guard.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The construction boundary's fact: no loss booked.
    pub fn reset_constructed(&mut self) {
        self.destruction_recorded = false;
    }

    /// Install a fixture's killer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_killed_by_for_test(&mut self, killer: Option<InternedId>) {
        self.killed_by = killer;
    }

    /// Install a fixture's guard.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_destruction_recorded_for_test(&mut self, recorded: bool) {
        self.destruction_recorded = recorded;
    }
}

/// Frame of the entity's last shot; initialized to -100 at construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct LastFireFrame {
    frame: i64,
}

impl Default for LastFireFrame {
    fn default() -> Self {
        Self { frame: -100 }
    }
}

impl LastFireFrame {
    /// The frame of the last shot.
    pub const fn frame(self) -> i64 {
        self.frame
    }

    /// Record a shot at `frame`.
    pub fn record(&mut self, frame: u32) {
        self.frame = i64::from(frame);
    }

    /// Install a fixture's frame.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, frame: i64) {
        self.frame = frame;
    }
}

/// Narrow-scan latch set when a stopped unit cannot fire at its current target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct RetargetAfterStop(bool);

impl RetargetAfterStop {
    /// Whether the next scans narrow.
    pub const fn get(self) -> bool {
        self.0
    }

    /// A stop with a held target it cannot fire at.
    pub fn mark_stopped_cannot_fire(&mut self) {
        self.0 = true;
    }

    /// Clear when the completed base scan found nothing.
    pub fn finish_scan(&mut self, found: bool) {
        if !found {
            self.0 = false;
        }
    }

    /// Reset before a direct rescue scan.
    pub fn clear_for_rescue(&mut self) {
        self.0 = false;
    }

    /// Coerce scan mask bits when active.
    pub const fn coerce_mask(self, mask: u32) -> u32 {
        if self.0 { (mask & !2) | 1 } else { mask }
    }
}

/// Per-entity recruitment flags, archive target, and base-defense response cooldown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BaseDefenseResponseState {
    recruitable_a: bool,
    recruitable_b: bool,
    archive_target: Option<TargetKind>,
    cooldown: CdTimer,
}

impl Default for BaseDefenseResponseState {
    fn default() -> Self {
        Self {
            recruitable_a: true,
            recruitable_b: true,
            archive_target: None,
            cooldown: CdTimer::from_raw(-1, 0),
        }
    }
}

impl BaseDefenseResponseState {
    pub fn recruitable_a(&self) -> bool {
        self.recruitable_a
    }

    pub fn recruitable_b(&self) -> bool {
        self.recruitable_b
    }

    pub fn author_recruitable(&mut self, recruitable_a: bool, recruitable_b: bool) {
        self.recruitable_a = recruitable_a;
        self.recruitable_b = recruitable_b;
    }

    pub fn set_team_recruitable(&mut self, recruitable: bool) {
        self.recruitable_b = recruitable;
    }

    pub fn cooldown_expired(&self, current_frame: i32) -> bool {
        self.cooldown.expired(current_frame)
    }

    pub fn start_cooldown(&mut self, current_frame: i32, duration: i32) {
        self.cooldown.start(current_frame, duration);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cooldown(&self) -> CdTimer {
        self.cooldown
    }

    pub fn archive_target(&self) -> Option<TargetKind> {
        self.archive_target
    }

    pub fn set_archive_target(&mut self, target: Option<TargetKind>) {
        self.archive_target = target;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_recruitable_a_for_test(&mut self, recruitable: bool) {
        self.recruitable_a = recruitable;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_recruitable_b_for_test(&mut self, recruitable: bool) {
        self.recruitable_b = recruitable;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cooldown_for_test(&mut self, cooldown: CdTimer) {
        self.cooldown = cooldown;
    }
}
