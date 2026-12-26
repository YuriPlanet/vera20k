//! Whether an object may stealth, which `cloak_disguise` grants.

use crate::sim::intern::InternedId;
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;

#[path = "cloak_transitions.rs"]
pub mod transitions;

/// Permanent instance stealth granted by CellClass::PickupCrate @0048294F.
/// HasStealthAbility @0070C5A0 reads the same Techno+3D2 byte that the
/// Unit/Infantry constructors seed from Cloakable= (@007355B4/@00517D86).
/// Types are immutable for a scenario; retain only the permanent instance
/// delta from that constructor seed. Keep it separate from cloak progress:
/// receiving it starts no timer
/// or transition, and leaving/re-entering the map cannot remove it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StealthAbility {
    granted: bool,
}

impl StealthAbility {
    /// The permanent capability: the type's seed or a crate's grant. An Ares
    /// attached-effect cloak is held in the object's Ares part, so ask
    /// [`GameEntity::cloak_ability_active`](crate::sim::game_entity::GameEntity::cloak_ability_active)
    /// where the object is at hand.
    pub fn active(self, type_seed: bool) -> bool {
        type_seed || self.granted
    }

    pub fn grant(&mut self) {
        self.granted = true;
    }

    pub fn granted(self) -> bool {
        self.granted
    }
}

/// Retained Techno disguise identity, re-disguise timer and firing blink
/// timer. Original `6F2CBE..6F2CDB` starts +1E0/+1E8 and +1EC/+1F4 at
/// construction with duration zero.
/// The intervening +1E4 word is uninitialized by that constructor and copied
/// from different stack slots by the two reveal writers. It has no established
/// behavioral meaning in this chain and is not deterministic cell state.
/// Native controls: `tools/spatial_oracle/mirage_disguise.{py,json,md}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DisguiseRuntime {
    disguised: bool,
    disguise_creation_frame: u32,
    disguise_type: Option<InternedId>,
    disguised_as_house: Option<InternedId>,
    reveal_timer: CdTimer,
    /// `+0x1EC`/`+0x1F4`: the frames a firing `DisguiseWhenStill=` Unit
    /// blinks (`UnitClass::Fire_At @ 0x0074143E..0x00741471`).
    blink_timer: CdTimer,
}

impl Default for DisguiseRuntime {
    fn default() -> Self {
        Self::new(0)
    }
}

impl DisguiseRuntime {
    /// `disguised_as_house`.
    pub fn disguised_as_house(&self) -> Option<InternedId> {
        self.disguised_as_house
    }

    /// `disguised`.
    pub fn disguised(&self) -> bool {
        self.disguised
    }

    pub const fn new(construction_frame: u32) -> Self {
        Self {
            disguised: false,
            disguise_creation_frame: 0,
            disguise_type: None,
            disguised_as_house: None,
            reveal_timer: CdTimer::started(construction_frame as i32, 0),
            blink_timer: CdTimer::started(construction_frame as i32, 0),
        }
    }

    pub const fn is_disguised(&self) -> bool {
        self.disguised
    }

    pub const fn creation_frame(&self) -> u32 {
        self.disguise_creation_frame
    }

    pub const fn type_id(&self) -> Option<InternedId> {
        self.disguise_type
    }

    pub const fn house(&self) -> Option<InternedId> {
        self.disguised_as_house
    }

    pub const fn reveal_timer(&self) -> CdTimer {
        self.reveal_timer
    }

    pub const fn blink_timer(&self) -> CdTimer {
        self.blink_timer
    }

    pub fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.disguised.hash(hasher);
        self.disguise_creation_frame.hash(hasher);
        self.disguise_type.hash(hasher);
        self.disguised_as_house.hash(hasher);
        self.reveal_timer.hash(hasher);
        self.blink_timer.hash(hasher);
    }

    /// `InfantryClass::DisguiseAs` / `UnitClass::DisguiseAs`.
    pub fn acquire(
        &mut self,
        frame: u32,
        disguise_type: Option<InternedId>,
        house: Option<InternedId>,
    ) {
        self.raise(frame);
        self.disguise_type = disguise_type;
        self.disguised_as_house = house;
    }

    /// `TechnoClass::Init_Managers @ 0x006F421C..0x006F4271` for a
    /// `CanDisguise=`/`PermaDisguise=` type: the flag (`+0x1D8`), house
    /// (`+0x51C`) and type (`+0x518`), leaving the constructor's creation
    /// frame (`+0x1DC`).
    pub fn wear_from_construction(&mut self, disguise_type: Option<InternedId>, house: InternedId) {
        self.disguised = true;
        self.disguised_as_house = Some(house);
        self.disguise_type = disguise_type;
    }

    /// `TechnoClass::DisguiseAs @ 0x0070E280` for a non-null target: the flag
    /// (`+0x1D8`) and the frame it was raised (`+0x1DC`), keeping the type
    /// and house.
    pub fn raise(&mut self, frame: u32) {
        self.disguised = true;
        self.disguise_creation_frame = frame;
    }

    /// `UnitClass::ClearDisguise` additionally clears type and house.
    pub fn clear_unit(&mut self) {
        self.disguised = false;
        self.disguise_type = None;
        self.disguised_as_house = None;
    }

    /// The two native writers keep signed dword durations: UpdateDisguise
    /// `746AE7` uses Rules+1014, ReceiveDamage `70201A` uses `damage << 1`.
    pub fn block_reacquisition(&mut self, current_frame: u32, duration: i32) {
        self.reveal_timer.start(current_frame as i32, duration);
    }

    /// Techno701FCB..70202E after an admitted nonfatal Object result.
    /// The caller owns CanDisguise/!PermaDisguise admission. Unit746720
    /// clears identity as well as the raw flag; Infantry5227E5 and the
    /// base41C030 arm retain identity. The final damage operand is doubled
    /// as a wrapping signed dword even when this actor was already revealed.
    pub fn receive_damage_reveal(
        &mut self,
        current_frame: u32,
        modified_damage: i32,
        category: crate::map::entities::EntityCategory,
    ) {
        self.clear(category);
        self.block_reacquisition(current_frame, modified_damage.wrapping_shl(1));
    }

    /// The class ClearDisguise of a disguised object: Unit746720 clears
    /// identity as well as the raw flag; Infantry5227E5 and the base41C030
    /// arm drop only the flag. An undisguised object is left as it is.
    pub fn clear(&mut self, category: crate::map::entities::EntityCategory) {
        if self.disguised {
            if category == crate::map::entities::EntityCategory::Unit {
                self.clear_unit();
            } else {
                self.disguised = false;
            }
        }
    }

    /// Whether the re-disguise block is still running.
    pub fn reveal_blocks(&self, current_frame: u32) -> bool {
        !self.reveal_timer.expired(current_frame as i32)
    }

    /// `UnitClass::Fire_At @ 0x0074143E..0x00741471`: after a launched shot,
    /// a `DisguiseWhenStill=` Unit starts the blink at the current frame for
    /// the weapon's `DisguiseFakeBlinkTime=`. The intervening `+0x1F0` word
    /// is copied from a stack slot no reader takes.
    pub fn start_fire_blink(&mut self, current_frame: u32, duration: i32) {
        self.blink_timer.start(current_frame as i32, duration);
    }

    /// The blink's remaining frames: IsClearlyVisibleTo (`0x0070EE39..0x0070EE5D`)
    /// and Evaluate_Candidate (`0x006F84DE..0x006F8503`) read it alike.
    pub fn blink_remaining(&self, current_frame: u32) -> i32 {
        self.blink_timer.remaining(current_frame as i32)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl DisguiseRuntime {
    /// A fixture's state with every field given.
    pub fn from_raw_for_test(
        disguised: bool,
        disguise_creation_frame: u32,
        disguise_type: Option<InternedId>,
        disguised_as_house: Option<InternedId>,
        reveal_timer: CdTimer,
        blink_timer: CdTimer,
    ) -> Self {
        Self {
            disguised,
            disguise_creation_frame,
            disguise_type,
            disguised_as_house,
            reveal_timer,
            blink_timer,
        }
    }
}

/// The cloak progress stage's timer (`TechnoClass+0x22C`/`+0x234`) and its
/// rate (`+0x238`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloakStepTimer {
    timer: CdTimer,
    speed: i32,
}

impl CloakStepTimer {
    /// The step timer.
    pub fn timer(&self) -> CdTimer {
        self.timer
    }

    /// The step rate (`+0x238`).
    pub fn speed(&self) -> i32 {
        self.speed
    }

    /// Started at `now` with `speed` as its rate and its first delay.
    pub const fn started(now: i32, speed: i32) -> Self {
        Self {
            timer: CdTimer::started(now, speed),
            speed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
/// Active `TechnoClass` cloak fields consumed by radar and tactical draw.
///
/// `CloakingTick @ 0x006FB740`, `StartCloaking @ 0x00703770`,
/// `StartUncloaking @ 0x007036C0`, `NoInit @ 0x006F4300`, and
/// `GetVisualState @ 0x00703860` establish
/// every state/progress/timer write below. Stock YR exercises this continuously
/// through DLPH/SUB/SQD/BSUB.
pub struct CloakRuntime {
    /// Native state id: 0 uncloaked, 1 cloaking, 2 fully cloaked, 3 uncloaking.
    state: i32,
    /// Native `CloakProgress +0x224`.
    depth: u32,
    /// Native signed progress delta, +1 cloaking and -1 uncloaking.
    step_delta: i32,
    step_timer: CloakStepTimer,
    /// **ReCloak delay, native `TechnoClass+0x240/+0x248`.** The offsets on
    /// this pair and on the rearm timer (`+0x2EC`, now
    /// [`GameEntity::rearm_timer`](crate::sim::game_entity::GameEntity::rearm_timer))
    /// used to be written the other way round; the writer settles it. `CloakingTick` state 3 → 0 at
    /// `0x006FB9F8..0x006FBA07` does `LEA EDX,[ESI+0x240]` and stores
    /// `ftol([Rules+0x1410] * 900.0)` — `[General] CloakDelay` in minutes ×
    /// 900 frames — into `+0x248`. `CanAutoCloak @ 0x006FBDC0` reads it as its
    /// LAST timer gate (`param_1[0x90]`/`[0x92]`).
    recloak_delay: CdTimer,
    /// A Building's fade stage, `BuildingClass+0x6ED`: 0 opaque to 15 faded
    /// out. The constructor zeroes it (`0x0043B9A9`) and only
    /// `BuildingClass::UpdateCloak @ 0x00454DB0` changes it
    /// ([`Self::step_building_fade`]). Other objects leave it 0.
    building_stage: u8,
}

/// The state edge one [`CloakRuntime::step_building_fade`] visit reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildingFadeEdge {
    /// Stage 15 in state 1: fully cloaked (`0x00454E72..0x00454E85`).
    Cloaked,
    /// Stage 0 in state 3: uncloaked (`0x00454F1B..0x00454F2F`).
    Uncloaked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloakTickFacts {
    pub current_frame: i32,
    /// State-zero head at6FB740: usable intrinsic cloak without EMP/paralysis/
    /// chrono activity, or the current rank's CLOAK ability, followed by the
    /// WeaponsFactory radio-contact exclusion. Retained-target range belongs
    /// to CanAutoCloak below.
    pub state_zero_head_allows: bool,
    /// `CanAutoCloak @ 0x006FBDC0` input from the current world adapter;
    /// its ability producers and remaining coverage are documented there.
    pub can_auto_cloak: bool,
    /// `ShouldUncloak @ 0x006FBC90` input from the same world adapter.
    pub should_uncloak: bool,
    /// Strict `ConditionRed < health_ratio` comparison.
    pub health_above_red: bool,
    pub cloaking_speed: i32,
    pub cloak_delay_frames: i32,
    cloaking_stages: i32,
    invisible: bool,
    owned_by_current_house: bool,
    is_building: bool,
}

/// Observer inputs to `TechnoClass::VisualCharacter @ 0x00703860`.
/// Derived query facts, not persistent gameplay state. Screen and explicit
/// sensor calls have different native admission rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualCharacterQuery {
    force_sensor: bool,
    graphical_client: bool,
    observer_present: bool,
    observer_senses_cell: bool,
    mutually_allied: bool,
    is_campaign: bool,
    map_editor: bool,
}

impl VisualCharacterQuery {
    /// The call's first argument: the sensor queries pass true, the screen's
    /// draw false.
    pub const fn forced(&self) -> bool {
        self.force_sensor
    }

    /// Screen `(0, NULL)` call; alliances must be true in both directions.
    pub const fn screen(
        graphical_client: bool,
        observer_present: bool,
        observer_senses_cell: bool,
        mutually_allied: bool,
        is_campaign: bool,
        map_editor: bool,
    ) -> Self {
        Self {
            force_sensor: false,
            graphical_client,
            observer_present,
            observer_senses_cell,
            mutually_allied,
            is_campaign,
            map_editor,
        }
    }

    /// Explicit `(1, house)` call used by GetFireError and cloak AI. A null
    /// house denies fully cloaked visibility, regardless of ownership/alliance.
    pub const fn sensor(
        observer_present: bool,
        observer_senses_cell: bool,
        map_editor: bool,
    ) -> Self {
        Self {
            force_sensor: true,
            graphical_client: true,
            observer_present,
            observer_senses_cell,
            mutually_allied: false,
            is_campaign: false,
            map_editor,
        }
    }
}

/// One complete native visual-character decision shared by AI, combat and drawing.
/// Original703860..703B0B, actual Unit4DA4E0/Drive55ABC0 callers. Native
/// executable controls: tools/procedural_drawing_oracle/translucent_blitter_a.json.
/// This query has no RNG, timer writes or detach calls. Rules owns the live
/// signed stage count; Techno discovery owns +41A, never the cloak component.
pub fn visual_character(
    state: i32,
    progress: i32,
    cloaking_stages: i32,
    invisible: bool,
    is_building: bool,
    owned_by_current_house: bool,
    owner_present: bool,
    query: VisualCharacterQuery,
) -> u8 {
    if invisible && owned_by_current_house {
        return 0;
    }
    if invisible && !query.map_editor {
        return 5;
    }
    if state == 0 || query.map_editor || is_building {
        return 0;
    }
    if state == 2 {
        return hidden_unless_sensed(owned_by_current_house, owner_present, query);
    }
    if progress <= 0 {
        return 0;
    }
    //703A79 FILD signed progress; FIDIV signed Rules+628; FMUL256;
    //7C5F00 FISTP signed64, with only EAX consumed. The rational numerator
    //fits signed64; integer truncation preserves the finite division result
    //without host floating-point state. A zero divisor produces masked
    //indefinite signed64, whose low32 bits are zero. Narrowing deliberately
    //wraps: large progress must not saturate at i32::MAX.
    //53-bit native truncation argument and replay coverage:
    //tools/procedural_drawing_oracle/translucent_blitter_a.md (CW0E7F).
    let scaled = if cloaking_stages == 0 {
        0
    } else {
        (i64::from(progress) * 256 / i64::from(cloaking_stages)) as i32
    };
    match scaled {
        ..=63 => 1,
        64..=127 => 2,
        128..=191 => 3,
        _ if !query.force_sensor && owned_by_current_house => 3,
        192..=254 => 4,
        _ => 5,
    }
}

/// The fully cloaked answer of `TechnoClass::GetVisualState @ 0x00703860`
/// (state 2), which `BuildingClass::GetVisualState @ 0x004544A0` repeats for
/// a stage of 11 or more: 3 (seen as cloaked) or 5 (unseen). An explicit
/// sensor query asks only the observer's sensors. A screen query sees it
/// without a window, for its owner, or under the player's sensors; otherwise
/// a skirmish player sees a mutual ally's.
pub fn hidden_unless_sensed(
    owned_by_current_house: bool,
    owner_present: bool,
    query: VisualCharacterQuery,
) -> u8 {
    if query.force_sensor {
        return if query.observer_present && query.observer_senses_cell {
            3
        } else {
            5
        };
    }
    if !query.graphical_client || owned_by_current_house || query.observer_senses_cell {
        return 3;
    }
    if !query.is_campaign && owner_present && query.observer_present && query.mutually_allied {
        3
    } else {
        5
    }
}

impl CloakTickFacts {
    /// The object's progress stages (Ares per-type Cloakable.Stages).
    pub fn cloaking_stages(&self) -> i32 {
        self.cloaking_stages
    }

    /// Capture live owner inputs once at the native AI visit.
    pub fn new(
        current_frame: i32,
        state_zero_head_allows: bool,
        can_auto_cloak: bool,
        should_uncloak: bool,
        health_above_red: bool,
        cloaking_speed: i32,
        cloak_delay_frames: i32,
        cloaking_stages: i32,
        invisible: bool,
        owned_by_current_house: bool,
        is_building: bool,
    ) -> Self {
        Self {
            current_frame,
            state_zero_head_allows,
            can_auto_cloak,
            should_uncloak,
            health_above_red,
            cloaking_speed,
            cloak_delay_frames,
            cloaking_stages,
            invisible,
            owned_by_current_house,
            is_building,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloakTickResult {
    pub transitioned: bool,
    pub consumed_scenario_rng: bool,
    /// An accepted `StartCloaking(0)` or `StartUncloaking(0)` transition owns
    /// one positional `[AudioVisual] CloakSound` request. Silent arg-one
    /// transitions and rejected state visits leave this clear.
    pub play_cloak_sound: bool,
    /// An accepted `StartCloaking @ 0x00703770`, which opens with
    /// `Detach_All(false)` (vtable +0xDC — Ghidra's `ObjectClass::Destroy`
    /// label at `0x005F5280` is drift; the body is the LineTrail/Deselect/
    /// LastRef teardown plus `DispatchPointerExpiredCleanup`). The caller owns
    /// dispatching that to every registered object.
    pub began_cloaking: bool,
    /// The state 1 → 2 completion at `0x006FBA98`, which snapshots the
    /// still-admitted targeters, runs `Detach_All(false)` again, then
    /// re-`Assign_Target`s each saved one.
    pub completed_cloak: bool,
    /// The state 3 → 0 completion: the object is wholly visible again.
    pub completed_uncloak: bool,
}

impl CloakRuntime {
    /// Install a fixture's step delta.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_step_delta_for_test(&mut self, step_delta: i32) {
        self.step_delta = step_delta;
    }

    /// Install a fixture's step timer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_step_timer_for_test(&mut self, step_timer: CloakStepTimer) {
        self.step_timer = step_timer;
    }

    /// The native state id: 0 uncloaked, 1 cloaking, 2 fully cloaked, 3
    /// uncloaking.
    pub fn state(&self) -> i32 {
        self.state
    }

    /// Kratos `AnimationEffect::OnUpdate` (`AnimationEffect.cpp:194..228`)
    /// treats any non-`Uncloaked` state, including cloaking and uncloaking
    /// transitions, as cloaked.
    pub fn is_cloaked_or_changing(&self) -> bool {
        self.state != 0
    }

    /// `CloakProgress +0x224`.
    pub fn depth(&self) -> u32 {
        self.depth
    }

    /// The signed progress delta.
    pub fn step_delta(&self) -> i32 {
        self.step_delta
    }

    /// The progress step timer and rate.
    pub fn step_timer(&self) -> CloakStepTimer {
        self.step_timer
    }

    /// The ReCloak delay (`+0x240/+0x248`).
    pub fn recloak_delay(&self) -> CdTimer {
        self.recloak_delay
    }

    /// Install a fixture's state.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_state_for_test(&mut self, state: i32) {
        self.state = state;
    }

    /// Install a fixture's progress.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_depth_for_test(&mut self, depth: u32) {
        self.depth = depth;
    }

    /// Install a fixture Building's fade stage.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_stage_for_test(&mut self, stage: u8) {
        self.building_stage = stage;
    }

    pub fn new(current_frame: i32) -> Self {
        Self {
            state: 0,
            depth: 0,
            step_delta: 0,
            step_timer: CloakStepTimer::started(current_frame, 0),
            recloak_delay: CdTimer::started(current_frame, 0),
            building_stage: 0,
        }
    }

    /// `BuildingClass+0x6ED`, the fade stage (0 opaque, 15 faded out).
    pub fn building_stage(&self) -> u8 {
        self.building_stage
    }

    /// The fade arms of `BuildingClass::UpdateCloak @ 0x00454DB0`
    /// (`0x00454E02..0x00455012`): one stage per AI visit, out in state 1 and
    /// back in state 3. Stage 15 makes state 2 and stage 0 makes state 0. The
    /// building never reads its CloakProgress clock, and neither edge starts
    /// the ReCloak delay.
    pub fn step_building_fade(&mut self) -> Option<BuildingFadeEdge> {
        match self.state {
            1 if self.building_stage < 15 => {
                self.building_stage += 1;
                if self.building_stage == 15 {
                    self.state = 2;
                    return Some(BuildingFadeEdge::Cloaked);
                }
            }
            3 => {
                // `0x00454EBA` skips a negative stage, which nothing writes.
                self.building_stage = self.building_stage.saturating_sub(1);
                if self.building_stage == 0 {
                    self.state = 0;
                    return Some(BuildingFadeEdge::Uncloaked);
                }
            }
            _ => {}
        }
        None
    }

    /// Original gamemd.exe TechnoClass::Constructor_NoInit @006F4300,
    /// 006F4335..006F4365: reset the progress and its clock after reading the
    /// object, retaining the cloak state and the separate re-cloak delay.
    pub fn restart_progress_after_player_load(&mut self, binary_frame: i32) {
        self.depth = 0;
        self.step_delta = 1;
        self.step_timer = CloakStepTimer::started(binary_frame, 0);
    }

    /// UnitClass::Unlimbo @ 0x00737BA0 sets only state 2 when runtime cloak
    /// ability is present and stored Techno+0x3D5 is clear.
    pub fn establish_unlimbo_fully_cloaked(&mut self) {
        self.state = 2;
    }

    pub fn advance_due_step(&mut self, now: i32) {
        if self.step_timer.speed == 0 || !self.step_timer.timer.expired(now) {
            return;
        }
        self.depth = if self.step_delta < 0 {
            self.depth.saturating_sub(self.step_delta.unsigned_abs())
        } else {
            self.depth.wrapping_add(self.step_delta as u32)
        };
        self.step_timer.timer.start(now, self.step_timer.speed);
    }

    /// Active state machine from `TechnoClass::CloakingTick @ 0x006FB740`.
    pub fn tick(&mut self, facts: CloakTickFacts, rng: &mut SimRng) -> CloakTickResult {
        let mut result = CloakTickResult {
            transitioned: false,
            consumed_scenario_rng: false,
            play_cloak_sound: false,
            began_cloaking: false,
            completed_cloak: false,
            completed_uncloak: false,
        };
        if self.state == 0 {
            if !facts.state_zero_head_allows || !facts.can_auto_cloak {
                return result;
            }
            let start = if facts.health_above_red {
                true
            } else {
                result.consumed_scenario_rng = true;
                rng.next_range_u32_inclusive(0, 99) < 4
            };
            if start {
                let start = self.start_cloaking(facts.current_frame, facts.cloaking_speed, false);
                result.transitioned = start.transitioned;
                result.play_cloak_sound = start.play_sound;
                result.began_cloaking = start.transitioned;
            }
            return result;
        }

        self.advance_due_step(facts.current_frame);
        match self.state {
            1 => {
                // `0x006FBA57`: a zero rate restarts at rate 1.
                if self.step_timer.speed == 0 {
                    self.step_timer = CloakStepTimer::started(facts.current_frame, 1);
                }
                match visual_character(
                    self.state,
                    self.depth as i32,
                    facts.cloaking_stages,
                    facts.invisible,
                    facts.is_building,
                    facts.owned_by_current_house,
                    true,
                    VisualCharacterQuery::sensor(false, false, false),
                ) {
                    2 if !facts.health_above_red => {
                        result.consumed_scenario_rng = true;
                        if rng.next_range_u32_inclusive(0, 99) <= 9 {
                            let start = self.start_uncloaking(
                                facts.current_frame,
                                facts.cloaking_speed,
                                facts.cloaking_stages,
                                true,
                            );
                            result.transitioned = start.transitioned;
                            result.play_cloak_sound = start.play_sound;
                        }
                    }
                    3 | 5 => {
                        self.state = 2;
                        self.depth = 0;
                        self.step_delta = 0;
                        self.step_timer = CloakStepTimer::started(facts.current_frame, 0);
                        result.transitioned = true;
                        result.completed_cloak = true;
                    }
                    _ => {}
                }
            }
            2 if facts.should_uncloak => {
                let start = self.start_uncloaking(
                    facts.current_frame,
                    facts.cloaking_speed,
                    facts.cloaking_stages,
                    false,
                );
                result.transitioned = start.transitioned;
                result.play_cloak_sound = start.play_sound;
            }
            3 => match visual_character(
                self.state,
                self.depth as i32,
                facts.cloaking_stages,
                facts.invisible,
                facts.is_building,
                facts.owned_by_current_house,
                true,
                VisualCharacterQuery::sensor(false, false, false),
            ) {
                0 => {
                    self.state = 0;
                    self.depth = 0;
                    self.step_delta = 0;
                    self.step_timer = CloakStepTimer::started(facts.current_frame, 0);
                    self.recloak_delay =
                        CdTimer::started(facts.current_frame, facts.cloak_delay_frames);
                    result.transitioned = true;
                    result.completed_uncloak = true;
                }
                1 if facts.can_auto_cloak => {
                    let start =
                        self.start_cloaking(facts.current_frame, facts.cloaking_speed, true);
                    result.transitioned = start.transitioned;
                    result.play_cloak_sound = start.play_sound;
                    result.began_cloaking = start.transitioned;
                }
                _ => {}
            },
            _ => {}
        }
        result
    }

    /// `CloakState == 2` — fully cloaked. The only state the native target
    /// legality gates reject; 1 (cloaking) and 3 (uncloaking) stay legal.
    pub fn is_fully_cloaked(&self) -> bool {
        self.state == 2
    }
}

/// `BuildingClass::GetVisualState @ 0x004544A0` for a nonzero fade stage
/// (`BuildingClass+0x6ED`): stages 1-5 are 1 and 6-10 are 2, then the fully
/// cloaked answer. A stage of 0 is the Techno base, [`visual_character`].
/// The stage is read before the type's `Invisible=`.
pub fn building_stage_visual_character(
    stage: u8,
    owned_by_current_house: bool,
    owner_present: bool,
    query: VisualCharacterQuery,
) -> u8 {
    debug_assert!(stage != 0);
    match stage {
        ..=5 => 1,
        6..=10 => 2,
        _ => hidden_unless_sensed(owned_by_current_house, owner_present, query),
    }
}
