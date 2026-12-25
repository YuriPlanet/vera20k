//! An infantryman's fear, prone posture, psycho state and idle timer, which
//! `infantry` advances.

use crate::sim::mission::timer::MissionTimer;

/// An infantryman's fear, stance, idle timer and failed-path answer.
/// - Fear: `infantry`'s fear receiver raises and decays it.
/// - Prone (`+0x6DB`): `InfantryClass::Do_Action` lies down on Down and
///   stands up on Up or Deploy ([`Self::lie_down`], [`Self::stand_up`]); Limbo
///   stands a boarding man up.
/// - The idle timer: `infantry`'s idle receiver re-arms it.
/// - The failed-path answer (`+0x6DC`, [`Self::record_cell_entry`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InfantryRuntime {
    /// Infantry+6D8, initialized0 at517A92. The native5220F0 receiver
    /// (Infantry vt+514, Execute91 at6DDB46) latches1 without a timer,
    /// mission change or RNG draw. Distinct from Techno Berserk+298.
    psycho: bool,
    fear_level: u16,
    is_prone: bool,
    /// Countdown to this man's next idle fidget.
    ///
    /// Re-armed to a fresh random wait every time the idle action fires, and
    /// only then — the same one-shot timer gamemd keeps on the infantry object.
    /// Its default is the unarmed sentinel, which reads as already due, so a
    /// freshly built infantryman is eligible on his first idle turn.
    #[serde(default)]
    idle_action_timer: MissionTimer,
    /// Infantry+6DC. `InfantryClass` failed-path receiver `0x0051DAF0`
    /// (Infantry vtable +0x500, called from `FootClass::Find_Path` failure
    /// `0x004D4044` and `Do_Action` `0x0051D6F0` at zero health) writes the
    /// current-cell `Can_Enter_Cell` answer here: 1 when the answer is nonzero
    /// (`0x51DBBE`), otherwise the zero answer byte (`0x51DBAC`). Readers:
    /// Infantry Mission_Move restart `0x00520FF1` and save/load `0x00521D0F`.
    #[serde(default)]
    cell_entry_blocked: bool,
    /// Whether a web has held this man. The web timer itself is a
    /// `WebTimer` in the object's seldom part; this byte, in the record's
    /// padding, spares every man never webbed that read. Only
    /// `GameEntity::renew_web` sets it, with the timer.
    #[serde(default)]
    webbed: bool,
}

impl Default for InfantryRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl InfantryRuntime {
    /// Whether a web has held this man (see the `webbed` field).
    pub fn webbed(&self) -> bool {
        self.webbed
    }

    /// `GameEntity::renew_web` marks the man webbed, with the web timer.
    pub fn web(&mut self) {
        self.webbed = true;
    }

    /// Fear jumps to `level`: Panic (`0x00521C10`), a FireAt fright and the
    /// first sourced hit of `InfantryClass::ReceiveDamage` (`0x00518C5C`).
    pub fn frighten(&mut self, level: u16) {
        self.fear_level = level;
    }

    /// Unpanic's fear 0 (`0x00521C40`).
    pub fn calm(&mut self) {
        self.fear_level = 0;
    }

    /// `InfantryClass::ReceiveDamage`'s health-band ladder, within its fear
    /// write (`0x00518C5C..0x00518D40`): fear rises by `add`, at most to `max`.
    pub fn add_fear(&mut self, add: u16, max: u16) {
        self.fear_level = self.fear_level.saturating_add(add).min(max);
    }

    /// `infantry`'s idle receiver re-arms the timer for the next fidget.
    pub fn defer_idle_action(&mut self, frame: u32, wait: u32) {
        self.idle_action_timer.defer(frame, wait);
    }

    pub fn is_psycho(&self) -> bool {
        self.psycho
    }

    /// Infantry5220F0, Steam gamemd.
    pub fn make_psycho(&mut self) {
        self.psycho = true;
    }

    /// The fear level.
    pub fn fear_level(&self) -> u16 {
        self.fear_level
    }

    /// Decay `fear_level` by one during a pure parallel fear visit
    /// (`InfantryClass::Update_Panic @ 0x005200CF`).
    #[inline]
    pub fn decrement_fear_level(&mut self) {
        self.fear_level = self.fear_level.saturating_sub(1);
    }

    /// The man is prone (`+0x6DB`).
    pub fn is_prone(&self) -> bool {
        self.is_prone
    }

    /// The idle fidget timer.
    pub fn idle_action_timer(&self) -> MissionTimer {
        self.idle_action_timer
    }

    /// `+0x6DC`, the failed-path receiver's Can_Enter_Cell answer.
    pub fn cell_entry_blocked(&self) -> bool {
        self.cell_entry_blocked
    }

    /// Do_Action's Down.
    pub fn lie_down(&mut self) {
        self.is_prone = true;
    }

    /// Do_Action's Up or Deploy, and Limbo's reset of a boarding man.
    pub fn stand_up(&mut self) {
        self.is_prone = false;
    }

    /// The failed-path receiver's write (`0x0051DAF0`): set for a nonzero
    /// Can_Enter_Cell answer (`0x0051DBBE`), clear for zero (`0x0051DBAC`).
    pub fn record_cell_entry(&mut self, blocked: bool) {
        self.cell_entry_blocked = blocked;
    }

    /// Install a fixture's fear.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_fear_level_for_test(&mut self, fear: u16) {
        self.fear_level = fear;
    }

    /// Install a fixture's stance.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_prone_for_test(&mut self, prone: bool) {
        self.is_prone = prone;
    }

    /// Install a fixture's idle timer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_idle_action_timer_for_test(&mut self, timer: MissionTimer) {
        self.idle_action_timer = timer;
    }

    /// Install a fixture's failed-path answer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cell_entry_blocked_for_test(&mut self, blocked: bool) {
        self.cell_entry_blocked = blocked;
    }

    pub fn new() -> Self {
        Self {
            psycho: false,
            fear_level: 0,
            is_prone: false,
            idle_action_timer: MissionTimer::default(),
            cell_entry_blocked: false,
            webbed: false,
        }
    }
}

/// The Tiberian Sun web timer, Firestorm 2.0 InfantryClass `+0x370` (ctor
/// `0x004D1F50`: Delay 0, expired), kept as the frame it runs out: a web
/// never pauses, so its start plus its delay is all its readers need. It
/// sits in the object's seldom part (`Seldom::web`); only a `Webby=` warhead
/// sets it ([`GameEntity::renew_web`]), and its remainder holds the man
/// ([`GameEntity::is_immobilized`]). Zero, which a save written without it
/// decodes to, has run out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WebTimer(i32);

impl WebTimer {
    /// A web that runs out at `frame`.
    pub const fn until(frame: i32) -> Self {
        Self(frame)
    }

    /// The frame the web runs out.
    pub const fn expires(self) -> i32 {
        self.0
    }
}
