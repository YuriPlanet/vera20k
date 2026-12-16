//! Evidence-bounded cloak and disguise runtime producers.

use std::collections::BTreeMap;

use crate::sim::intern::InternedId;
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;

/// Permanent instance stealth granted by CellClass::PickupCrate @0048294F.
/// HasStealthAbility @0070C5A0 reads the same Techno+3D2 byte that the
/// Unit/Infantry constructors seed from Cloakable= (@007355B4/@00517D86).
/// Types are immutable for a scenario; retain only the permanent instance
/// delta from that constructor seed. Keep it separate from cloak progress:
/// receiving it starts no timer
/// or transition, and leaving/re-entering the map cannot remove it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct StealthAbility {
    granted: bool,
}

/// Whether the constructor seeds `Techno+0x3D2` from the type's `Cloakable=`
/// (`type_seed` of [`StealthAbility::active`]): the Unit and Infantry
/// constructors copy it (`0x007355B4`, `0x00517D86`); Building and Aircraft
/// Init do not. Ares 3.0 copies it there too: BuildingClass_Init_Cloakable
/// (1005C4F0, hook 0x442CE0) and AircraftClass_Init_Cloakable (1005C2D0,
/// hook 0x413FA3), when Ares plays (`ares`, [`RuleSet::ares`]).
///
/// [`RuleSet::ares`]: crate::rules::ruleset::RuleSet::ares
pub(crate) fn type_seeds_stealth(
    category: crate::map::entities::EntityCategory,
    object: &crate::rules::object_type::ObjectType,
    ares: bool,
) -> bool {
    use crate::map::entities::EntityCategory;
    object.cloakable
        && (matches!(category, EntityCategory::Unit | EntityCategory::Infantry) || ares)
}

impl StealthAbility {
    /// The permanent capability: the type's seed or a crate's grant. An Ares
    /// attached-effect cloak is held in the object's Ares part, so ask
    /// [`GameEntity::cloak_ability_active`](crate::sim::game_entity::GameEntity::cloak_ability_active)
    /// where the object is at hand.
    pub(crate) fn active(self, type_seed: bool) -> bool {
        type_seed || self.granted
    }

    pub(crate) fn grant(&mut self) {
        self.granted = true;
    }

    pub(crate) fn granted(self) -> bool {
        self.granted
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
    const fn started(now: i32, speed: i32) -> Self {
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
pub(crate) enum BuildingFadeEdge {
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
    pub(crate) const fn forced(&self) -> bool {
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
pub(crate) fn visual_character(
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
fn hidden_unless_sensed(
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

/// `BuildingClass::GetVisualState @ 0x004544A0` for a nonzero fade stage
/// (`BuildingClass+0x6ED`): stages 1-5 are 1 and 6-10 are 2, then the fully
/// cloaked answer. A stage of 0 is the Techno base, [`visual_character`].
/// The stage is read before the type's `Invisible=`.
pub(crate) fn building_stage_visual_character(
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

impl CloakTickFacts {
    /// The object's progress stages (Ares per-type Cloakable.Stages).
    pub(crate) fn cloaking_stages(&self) -> i32 {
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
    /// The native state id: 0 uncloaked, 1 cloaking, 2 fully cloaked, 3
    /// uncloaking.
    pub fn state(&self) -> i32 {
        self.state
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
    pub(crate) fn set_depth_for_test(&mut self, depth: u32) {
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
    pub(crate) fn step_building_fade(&mut self) -> Option<BuildingFadeEdge> {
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
    pub(crate) fn restart_progress_after_player_load(&mut self, binary_frame: i32) {
        self.depth = 0;
        self.step_delta = 1;
        self.step_timer = CloakStepTimer::started(binary_frame, 0);
    }

    /// UnitClass::Unlimbo @ 0x00737BA0 sets only state 2 when runtime cloak
    /// ability is present and stored Techno+0x3D5 is clear.
    pub fn establish_unlimbo_fully_cloaked(&mut self) {
        self.state = 2;
    }

    fn advance_due_step(&mut self, now: i32) {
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

/// World-owned entity→CloakRuntime records. The entity's cloak box is a
/// derived read/save cache; this table is the only gameplay writer.
#[derive(Debug, Clone, Default)]
pub struct CloakStore {
    records: BTreeMap<u64, CloakRuntime>,
}

impl CloakStore {
    pub(crate) fn records(&self) -> &BTreeMap<u64, CloakRuntime> {
        &self.records
    }

    pub(crate) fn replace_records(&mut self, records: BTreeMap<u64, CloakRuntime>) {
        self.records = records;
    }

    /// Kratos `AnimationEffect::OnUpdate` (`AnimationEffect.cpp:194..228`)
    /// treats any non-`Uncloaked` state, including cloaking and uncloaking
    /// transitions, as cloaked.
    pub(crate) fn is_cloaked_or_changing(&self, id: u64) -> bool {
        self.records
            .get(&id)
            .is_some_and(|cloak| cloak.state != 0)
    }
}

impl ObjectSubstrate {
    pub(crate) fn cloak(&self, id: u64) -> Option<&CloakRuntime> {
        self.cloaks
            .records
            .get(&id)
            .or_else(|| self.entities.get(id)?.cloak())
    }

    pub(crate) fn update_cloak<T>(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut CloakRuntime) -> T,
    ) -> Option<T> {
        if !self.cloaks.records.contains_key(&id) {
            self.import_cloak_cache(id);
        }
        let result = update(self.cloaks.records.get_mut(&id)?);
        let cloak = *self.cloaks.records.get(&id)?;
        if self.entities.get(id).and_then(|entity| entity.cloak()) == Some(&cloak) {
            return Some(result);
        }
        if let Some(entity) = self.entities.get_mut(id) {
            if let Some(cached) = entity.cloak_mut() {
                *cached = cloak;
            } else {
                entity.install_cloak(Some(Box::new(cloak)));
            }
        }
        Some(result)
    }

    pub(crate) fn install_cloak_record(&mut self, id: u64, cloak: CloakRuntime) {
        let Some(entity) = self.entities.get_mut(id) else {
            return;
        };
        self.cloaks.records.insert(id, cloak);
        entity.install_cloak(Some(Box::new(cloak)));
    }

    pub(crate) fn install_cloak_state(&mut self, id: u64, current_frame: i32, fully_cloaked: bool) {
        let Some(mut cloak) = self.cloak(id).copied() else {
            let mut cloak = CloakRuntime::new(current_frame);
            if fully_cloaked {
                cloak.establish_unlimbo_fully_cloaked();
            }
            self.install_cloak_record(id, cloak);
            return;
        };
        if fully_cloaked {
            cloak.establish_unlimbo_fully_cloaked();
            self.install_cloak_record(id, cloak);
        }
    }

    pub(crate) fn install_cloak_if_absent(&mut self, id: u64, current_frame: i32) {
        if self.cloak(id).is_some() {
            return;
        }
        self.install_cloak_record(id, CloakRuntime::new(current_frame));
    }

    pub(crate) fn import_cloak_cache(&mut self, id: u64) {
        if let Some(cloak) = self
            .entities
            .get(id)
            .and_then(|entity| entity.cloak())
            .copied()
        {
            self.cloaks.records.insert(id, cloak);
        }
    }

    pub(crate) fn remove_cloak(&mut self, id: u64) {
        self.cloaks.records.remove(&id);
        if let Some(entity) = self.entities.get_mut(id) {
            entity.install_cloak(None);
        }
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_assert_cloaks(&self) {
        for (id, entity) in self.entities.iter_sorted() {
            debug_assert_eq!(
                entity.cloak().copied(),
                self.cloaks.records.get(&id).copied(),
                "cloak cache differs from its authoritative record"
            );
        }
        debug_assert_eq!(
            self.cloaks.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.cloak().is_some())
                .count(),
            "cloak table contains a missing entity"
        );
    }
}

/// `TechnoClass::Evaluate_Candidate @ 0x006F7DA9` — the whole cloak arm of the
/// per-candidate legality test, read from the disassembly:
///
/// ```text
/// if (candidate->CloakState(+0x220) == 2) {
///     idx  = attacker->pOwner->ArrayIndex(+0x30);
///     cell = Get_CellClass_At_Coord(candidate->GetCoords());
///     if (!CellClass::SensorCountForHouse(cell, idx)
///         && candidate->pOwner != attacker->pOwner) reject;
/// }
/// ```
///
/// Two things this is NOT: it is not an alliance test (an ALLIED submerged sub
/// is rejected too — only same-owner is exempt), and it does not look at
/// cloaking/uncloaking states.
pub fn cloak_rejects_candidate(
    candidate_fully_cloaked: bool,
    attacker_house_senses_candidate_cell: bool,
    same_owner: bool,
) -> bool {
    candidate_fully_cloaked && !attacker_house_senses_candidate_cell && !same_owner
}

/// `UnitClass::IsDisguisedTo @ 0x00746750` and the byte-identical
/// `InfantryClass::IsDisguisedTo @ 0x005227F0` (both vtable `+0xC8`).
///
/// ```text
/// if (!IsDisguised(vt+0xC4)) return 0;
/// if (IsAlliedWith(myOwner, house)) return 0;
/// if (DisguiseDetectCountForHouse(myCell, house->ArrayIndex)) return 0;
/// fake = DisguisedAsHouse(+0x51C);
/// if (fake && fake != house && !IsAlliedWith(house, fake)) return 0;
/// return 1;
/// ```
///
/// "Disguise revealed" is never a stored state in gamemd — it is this
/// per-observer predicate, re-evaluated per query. The last clause is why a
/// Spy wearing a third party's colours is still shot at: only a disguise as
/// the observer's own house or one of its allies actually hides it.
pub fn is_disguised_to(
    raw_disguised: bool,
    owner_allied_with_observer: bool,
    observer_detects_disguise_at_cell: bool,
    disguised_as_is_observer_or_ally: bool,
    disguised_as_house_present: bool,
) -> bool {
    if !raw_disguised || owner_allied_with_observer || observer_detects_disguise_at_cell {
        return false;
    }
    !disguised_as_house_present || disguised_as_is_observer_or_ally
}

impl crate::sim::game_entity::GameEntity {
    /// vtable `+0xC8` `IsDisguisedTo(observer)` for a represented object: the
    /// inputs of [`is_disguised_to`] read from live state. `HouseClass::IsAlliedWith
    /// @ 0x004F9A90` is one-way (the asker's ally bits): the object's owner asks
    /// about the observer, then the observer about the house it wears (`+0x51C`).
    /// Unit746750/Infantry5227F0; DrawExtras6F5357 also consumes this query.
    /// Callers: `Evaluate_Candidate` (`0x006F84B1`), `ShouldRetaliate`
    /// (`0x00708899`) and `UnitClass::Should_Crush_It` (`0x00743A26`).
    pub fn is_disguised_to(
        &self,
        observer: InternedId,
        fog: Option<&crate::sim::vision::FogState>,
        alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
        interner: &crate::sim::intern::StringInterner,
    ) -> bool {
        let Some(disguise) = self.seldom.disguise.as_ref() else {
            return false;
        };
        // Building and Aircraft keep the Techno base (`0x0041C020`): the raw
        // `+0x1D8` flag, whoever asks.
        if matches!(
            self.category(),
            crate::map::entities::EntityCategory::Structure
                | crate::map::entities::EntityCategory::Aircraft
        ) {
            return disguise.disguised;
        }
        let allied = |asker: InternedId, other: InternedId| {
            crate::sim::combat::combat_weapon::is_ally_by_object(alliances, interner, asker, other)
        };
        is_disguised_to(
            disguise.disguised,
            allied(self.owner(), observer),
            fog.is_some_and(|fog| {
                fog.detects_disguise_for_house(observer, self.position.rx(), self.position.ry())
            }),
            disguise
                .disguised_as_house
                .is_some_and(|fake| allied(observer, fake)),
            disguise.disguised_as_house.is_some(),
        )
    }

    /// vtable `+0xD0` `GetDisguiseHouse(skip_own)`: the house an observer
    /// reads off this object.
    /// - Unit `0x007465F0` and Infantry `0x005226C0` answer the owner when it
    ///   is allied with the current player (`0x004F9A50`) and `skip_own` is
    ///   false; otherwise the worn house (`+0x51C`), which Infantry replaces
    ///   with the current player's when NULL. So a Mirage worn as terrain
    ///   has none, a Spy always has one.
    /// - Building and Aircraft keep the Techno base (`0x0041BE70`): NULL.
    pub fn disguise_house(
        &self,
        skip_own: bool,
        current_player: Option<InternedId>,
        owner_allied_with_player: bool,
    ) -> Option<InternedId> {
        use crate::map::entities::EntityCategory;
        let worn = self
            .seldom
            .disguise
            .as_ref()
            .and_then(DisguiseRuntime::house);
        match self.category() {
            EntityCategory::Unit | EntityCategory::Infantry
                if owner_allied_with_player && !skip_own =>
            {
                Some(self.owner())
            }
            EntityCategory::Unit => worn,
            EntityCategory::Infantry => worn.or(current_player),
            EntityCategory::Structure | EntityCategory::Aircraft => None,
        }
    }

    /// Whether `player` sees this object disguised with no house behind it:
    /// `+0xC8` ([`Self::is_disguised_to`]) with `+0xD0(1)`
    /// ([`Self::disguise_house`]) NULL, as for a Mirage worn as terrain to an
    /// enemy that cannot see through it. DrawExtras then skips the hover
    /// health bar (`0x006F5E4B..0x006F5E70`), Flash skips its write and
    /// `ObjectClass::Is_Selectable` (`+0x138`, `0x005F6C30`) refuses.
    pub fn disguise_hides_house_from(
        &self,
        player: InternedId,
        fog: Option<&crate::sim::vision::FogState>,
        alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
        interner: &crate::sim::intern::StringInterner,
    ) -> bool {
        self.disguise_house(true, Some(player), false).is_none()
            && self.is_disguised_to(player, fog, alliances, interner)
    }
}

/// The disguise arm of `Evaluate_Candidate`, `0x006F84B1..0x006F854B`.
///
/// ```text
/// if (candidate->vt+0xC8(attacker->pOwner)) {          // IsDisguisedTo
///   if (attackerType->DetectDisguise(+0xD31) == 0) {
///     rem = candidate->+0x1F4;
///     if (candidate->+0x1EC != -1) { el = frame - +0x1EC;
///                                    if (rem <= el) reject; rem -= el; }
///     if (rem == 0) reject;                            // blink not running
///     if (IsControlledByHuman(attacker->pOwner)) reject;
///     if (RandomRanged(0,99) > Rules.DisabledDisguiseDetectionPercent[..])
///         reject;                                      // AI houses only
///   }
/// }
/// ```
///
/// Everything after the blink window is AI-only, so for a human-owned attacker
/// the whole gate collapses to: reject unless the attacker type carries
/// `DetectDisguise=`. `blink_frames_remaining` is the
/// `DisguiseFakeBlinkTime` window `UnitClass::Fire_At @ 0x00741340` arms after
/// each Mirage shot; a Spy never arms it, so a Spy is always rejected.
pub fn disguise_rejects_candidate(
    is_disguised_to_attacker: bool,
    attacker_detects_disguise: bool,
    blink_frames_remaining: i32,
    attacker_house_is_human: bool,
) -> DisguiseGateOutcome {
    if !is_disguised_to_attacker || attacker_detects_disguise {
        return DisguiseGateOutcome::Accept;
    }
    if blink_frames_remaining == 0 {
        return DisguiseGateOutcome::Reject;
    }
    if attacker_house_is_human {
        return DisguiseGateOutcome::Reject;
    }
    DisguiseGateOutcome::AiDetectionRoll
}

/// Outcome of [`disguise_rejects_candidate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisguiseGateOutcome {
    /// The candidate survives the disguise arm.
    Accept,
    /// Native rejects without drawing.
    Reject,
    /// Native reaches its one `RandomRanged(0, 99)` on the Scenario stream and
    /// compares against `[General] DisabledDisguiseDetectionPercent`. Only a
    /// computer attacking house gets here, while the candidate blinks.
    AiDetectionRoll,
}

#[path = "cloak_transitions.rs"]
pub(crate) mod transitions;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::capture_manager::update_disguise_ring_visibility;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
#[cfg(any(test, feature = "test-support"))]
use transitions::{StartCloakingResult, StartUncloakingResult};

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

impl crate::sim::game_entity::GameEntity {
    /// The disguise runtime, created at `frame` when the object has none yet.
    /// Native keeps the disguise fields inline; sparse Rust storage creates
    /// them on the first disguise write, stamped with that frame. A stored
    /// object's writer that puts a disguise on also calls
    /// `EntityStore::note_look`, which the atlas check reads.
    pub(crate) fn disguise_mut(&mut self, frame: u32) -> &mut DisguiseRuntime {
        self.seldom
            .disguise
            .get_or_insert_with(|| DisguiseRuntime::new(frame))
    }
}

impl DisguiseRuntime {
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

    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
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
    pub(crate) fn wear_from_construction(
        &mut self,
        disguise_type: Option<InternedId>,
        house: InternedId,
    ) {
        self.disguised = true;
        self.disguised_as_house = Some(house);
        self.disguise_type = disguise_type;
    }

    /// `TechnoClass::DisguiseAs @ 0x0070E280` for a non-null target: the flag
    /// (`+0x1D8`) and the frame it was raised (`+0x1DC`), keeping the type
    /// and house.
    fn raise(&mut self, frame: u32) {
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
    pub(crate) fn block_reacquisition(&mut self, current_frame: u32, duration: i32) {
        self.reveal_timer.start(current_frame as i32, duration);
    }

    /// Techno701FCB..70202E after an admitted nonfatal Object result.
    /// The caller owns CanDisguise/!PermaDisguise admission. Unit746720
    /// clears identity as well as the raw flag; Infantry5227E5 and the
    /// base41C030 arm retain identity. The final damage operand is doubled
    /// as a wrapping signed dword even when this actor was already revealed.
    pub(crate) fn receive_damage_reveal(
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
    pub(crate) fn clear(&mut self, category: crate::map::entities::EntityCategory) {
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
    pub(crate) fn start_fire_blink(&mut self, current_frame: u32, duration: i32) {
        self.blink_timer.start(current_frame as i32, duration);
    }

    /// The blink's remaining frames: IsClearlyVisibleTo (`0x0070EE39..0x0070EE5D`)
    /// and Evaluate_Candidate (`0x006F84DE..0x006F8503`) read it alike.
    pub fn blink_remaining(&self, current_frame: u32) -> i32 {
        self.blink_timer.remaining(current_frame as i32)
    }
}

impl crate::sim::world::Simulation {
    /// The class ClearDisguise of object `id` (`DisguiseRuntime::clear`),
    /// with the worn look's end noted for the atlas check. Whether `id` was
    /// disguised.
    pub fn clear_disguise(&mut self, id: u64) -> bool {
        let entities = &mut self.substrate.entities;
        let Some(category) = entities.get(id).and_then(|entity| {
            let disguise = entity.seldom.disguise.as_ref()?;
            disguise.is_disguised().then_some(entity.category())
        }) else {
            return false;
        };
        // A worn look ends: a new look for the atlas check.
        entities.note_look(id);
        if let Some(disguise) = entities
            .get_mut(id)
            .and_then(|entity| entity.seldom.disguise.as_mut())
        {
            disguise.clear(category);
        }
        true
    }

    /// Forced GetDisguise(1): Infantry522640 and Unit7465B0, Steam
    /// gamemd. It reads retained Techno+518 without testing
    /// Disguised+1D8. Infantry alone falls back to Rules+D58/D5C/D60 by
    /// PlayerPtr's planning side; NULL/other sides select the third slot.
    pub fn forced_disguise_type(
        &self,
        actor: u64,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Option<InternedId> {
        forced_disguise_type(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            actor,
            rules,
        )
    }
}

/// Forced GetDisguise(1): Infantry522640 and Unit7465B0, Steam
/// gamemd. It reads retained Techno+518 without testing
/// Disguised+1D8. Infantry alone falls back to Rules+D58/D5C/D60 by
/// PlayerPtr's planning side; NULL/other sides select the third slot.
pub(crate) fn forced_disguise_type(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    actor: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<InternedId> {
    use crate::map::entities::EntityCategory;
    let entity = entities.get(actor)?;
    if !matches!(
        entity.category(),
        EntityCategory::Infantry | EntityCategory::Unit
    ) {
        return None;
    }
    if let Some(kind) = entity
        .seldom
        .disguise
        .as_ref()
        .and_then(DisguiseRuntime::type_id)
    {
        return Some(kind);
    }
    if entity.category() != EntityCategory::Infantry {
        return None;
    }
    // VERA network adaptation, as HasOccurred53's: PlayerPtr differs per
    // client, so a network game answers the worn type alone. Dormant on
    // retail, whose only Agent (SPY) is built wearing its side's type.
    if session.execution_topology().is_lockstep() {
        return None;
    }
    let side = session
        .current_house()
        .and_then(|id| houses.get(&id))
        .map(|house| house.side_index());
    let worn = match side {
        Some(side) => match rules.side_disguise(side) {
            Some(value) => value,
            None => rules.general.infantry_disguises[match side {
                0 => 0,
                1 => 1,
                _ => 2,
            }]
            .as_deref(),
        },
        None => rules.general.infantry_disguises[2].as_deref(),
    };
    worn.and_then(|name| interner.get(name))
}

/// vt+0x46C `DisguiseAs(target)`: what the bullet's Owner does when a
/// `MakesDisguise=` warhead detonates (`0x00469A03..0x00469A2A`), with the
/// bullet's Target (`+0x10C`). `target` is that Target's object;
/// `target_present` is whether the Target was non-null at all, as a cell
/// is.
///
/// - `InfantryClass::DisguiseAs @ 0x00522700` takes an Infantry Target
///   only (WhatAmI 15). After the Techno base below, it wears the Target's
///   own disguise if the Target is disguised (vt+0xC4, `+0x1D8`), through
///   GetDisguise(1) and GetDisguiseHouse(1) (`0x00522640`, `0x005226C0`).
///   Otherwise it wears the Target's type (vt+0x88) and owner (vt+0x3C).
///   Null fields use the current player's default type/house through
///   those same getters, including a permanently disguised target that
///   has not yet used its MakeupKit.
/// - `TechnoClass::DisguiseAs @ 0x0070E280`, the Building and Aircraft
///   slot, raises the flag for any non-null Target.
/// - Each ends in vt+0x49C (`0x0070CCF0`), the radar's dirty mark, which
///   `RadarTracker` derives from this state. Neither body draws.
///
/// RESIDUAL: `UnitClass::DisguiseAs @ 0x00746670` (a Unit, cell overlay
/// or terrain Target) is not ported, so a vehicle's shot disguises
/// nothing. Trigger: a Unit firing a `MakesDisguise=` warhead. Frequency:
/// never with retail rules, where only `[SPY]` mounts one (`[MGTK]`'s
/// `Primary=TankMakeupKit` is commented out). Risk: modded rules only.
pub(crate) fn disguise_as(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    firer: u64,
    target: Option<u64>,
    target_present: bool,
    rules: &crate::rules::ruleset::RuleSet,
) {
    use crate::map::entities::EntityCategory;

    let Some(category) = entities.get(firer).map(|e| e.category()) else {
        return;
    };
    let worn = match category {
        EntityCategory::Infantry => {
            let Some(target) = target
                .and_then(|id| entities.get(id))
                .filter(|target| target.category() == EntityCategory::Infantry)
            else {
                return;
            };
            Some(
                match target.seldom.disguise.as_ref().filter(|d| d.is_disguised()) {
                    Some(disguise) => (
                        forced_disguise_type(
                            &*entities,
                            interner,
                            session,
                            houses,
                            target.stable_id(),
                            rules,
                        ),
                        // In lockstep multiplayer each peer has its own local
                        // current house, so only offline games fall back to it
                        // when a disguised target holds no disguise house.
                        disguise.house().or_else(|| {
                            (!session.execution_topology().is_lockstep())
                                .then(|| session.current_house())
                                .flatten()
                        }),
                    ),
                    None => (Some(target.type_ref()), Some(target.owner())),
                },
            )
        }
        EntityCategory::Structure | EntityCategory::Aircraft if target_present => None,
        EntityCategory::Structure | EntityCategory::Aircraft => return,
        EntityCategory::Unit => {
            log::debug!("UnitClass::DisguiseAs 746670 for {firer} is not ported");
            return;
        }
    };
    let frame = session.binary_frame();
    // A worn type and house are a new look for the atlas check.
    entities.note_look(firer);
    let disguise = entities
        .get_mut(firer)
        .expect("present firer")
        .disguise_mut(frame);
    match worn {
        Some((kind, house)) => disguise.acquire(frame, kind, house),
        None => disguise.raise(frame),
    }
}

/// What UpdateDisguise7468C0 does to a disguising Unit this frame
/// ([`unit_disguise_step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DisguiseStep {
    /// Nothing to change.
    Keep,
    /// Moving: the disguise worn is cleared (`Unit746720`).
    Clear,
    /// Standing beside an enemy infantryman: the re-disguise block restarts
    /// and the disguise is cleared.
    Reveal,
    /// Standing undisguised and unblocked: a disguise is picked, with a
    /// Scenario draw.
    Pick,
}

/// UpdateDisguise7468C0's decision for `id`: `None` for an object it does
/// not admit (no Unit, or no `CanDisguise=` without `PermaDisguise=`), which
/// then skips the ring tail too. A moving Unit's clear is `Keep` when nothing
/// is worn. It writes nothing but the shared Dummy, which its neighbour
/// lookups stamp off the map; Phase 3's planner (`combat::parallel_fire`)
/// asks it inside `detached_touches`, where such a stamp defers the Unit.
pub(crate) fn unit_disguise_step(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<DisguiseStep>, String> {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::map::entities::EntityCategory;
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::movement::locomotor::MovementLayer;

    // The category column first: most visitors are no Unit, and it spares
    // them the entity and type reads (VERA-only order; all only read).
    if entities.category_of(id) != Some(EntityCategory::Unit) {
        return Ok(None);
    }
    let Some(entity) = entities.get(id) else {
        return Ok(None);
    };
    let Some(object_type) = interner.object_type(entity.type_ref(), rules) else {
        return Ok(None);
    };
    if !object_type.can_disguise || object_type.perma_disguise {
        return Ok(None);
    }
    let frame = session.binary_frame();
    let worn = entity.seldom.disguise.as_ref();
    // Both original calls ask ILoco+10, not the queued Move/NavCom. The
    // predicate has no intervening simulation writer on this route.
    let moving = crate::sim::movement::motion_query::is_moving(entity)
        .ok_or_else(|| format!("UpdateDisguise7468C0: Unit {id} has no locomotor"))?;
    if moving {
        let wears =
            worn.is_some_and(|d| d.is_disguised() || d.type_id().is_some() || d.house().is_some());
        return Ok(Some(if wears {
            DisguiseStep::Clear
        } else {
            DisguiseStep::Keep
        }));
    }
    //74696F scans on seven of eight frames, including while already
    //revealed.47EC40 returns only the first Infantry on each selected
    //list; an allied first Infantry hides any hostile later member.
    //Ordinary live Logic runs with game-active A8E9A0=1. Modal/native
    //shutdown calls with that global cleared are outside this visit.
    if (frame as i32) % 8 != 0 {
        let terrain = resolved_terrain
            .ok_or_else(|| format!("UpdateDisguise7468C0: Unit {id} has no resolved map"))?;
        let position = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        //41BEA0 writes two narrowed signed cell words.5F6960 resolves
        //the current Cell independently from raw Object X/Y.
        let origin = ((position.x / 256) as i16, (position.y / 256) as i16);
        let query = NativeCellQuery::canonical(terrain);
        let current = query.lookup_world(position.x, position.y);
        let layer = if terrain.native_cell_is_concrete_bridge(current) {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
            let cell = query.lookup((
                origin.0.wrapping_add(dx as i16),
                origin.1.wrapping_add(dy as i16),
            ));
            //The shared fallback Cell has no registered object list.
            if matches!(cell, NativeCellIdentity::Dummy) {
                continue;
            }
            let (x, y) = query.coord(cell);
            if let Some(neighbor) = occupancy
                .first_category_on_layer(
                    x as u16,
                    y as u16,
                    layer,
                    EntityCategory::Infantry,
                    entities,
                )
                .and_then(|other| entities.get(other))
                && !crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(alliances),
                    interner,
                    entity.owner(),
                    neighbor.owner(),
                )
            {
                return Ok(Some(DisguiseStep::Reveal));
            }
        }
    }
    let acquire = !worn.is_some_and(|d| d.is_disguised())
        && object_type.disguise_when_still
        && entity.seldom.radio_contacts.slot(0).is_none();
    Ok(Some(
        if acquire && !worn.is_some_and(|d| d.reveal_blocks(frame)) {
            DisguiseStep::Pick
        } else {
            DisguiseStep::Keep
        },
    ))
}

/// Whether [`update_unit_disguise`] writes nothing for `id` this visit:
/// it does not admit him, or its step is [`DisguiseStep::Keep`] and he has
/// no mind-control ring whose visibility its tail sets. Phase 3's planner
/// asks it (`combat::parallel_fire`); an unsupported input, which the visit
/// reports, is no answer.
pub(crate) fn unit_disguise_update_writes_nothing(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    match unit_disguise_step(
        occupancy,
        entities,
        interner,
        session,
        alliances,
        resolved_terrain,
        id,
        rules,
    ) {
        Ok(None) => true,
        Ok(Some(DisguiseStep::Keep)) => entities
            .get(id)
            .is_some_and(|entity| !entity.seldom.mind_control.has_ring_anim()),
        Ok(Some(_)) | Err(_) => false,
    }
}

/// UnitAI736479..73649C, immediately after FootAI, admits the one
/// UpdateDisguise7468C0 owner ([`unit_disguise_step`] decides, this
/// writes). Original executable comparisons live in
/// `tools/spatial_oracle/mirage_disguise`; this is not a Techno pre-step.
pub(crate) fn update_unit_disguise(
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<(), String> {
    let Some(step) = unit_disguise_step(
        &substrate.occupancy,
        &substrate.entities,
        interner,
        session,
        alliances,
        resolved_terrain,
        id,
        rules,
    )?
    else {
        return Ok(());
    };
    let frame = session.binary_frame();
    match step {
        DisguiseStep::Keep => {}
        DisguiseStep::Clear => {
            if let Some(disguise) = substrate
                .entities
                .get_mut(id)
                .and_then(|e| e.seldom.disguise.as_mut())
            {
                disguise.clear_unit();
            }
        }
        DisguiseStep::Reveal => {
            let state = substrate
                .entities
                .get_mut(id)
                .expect("live disguise owner")
                .disguise_mut(frame);
            state.block_reacquisition(frame, rules.general.infantry_blink_disguise_time);
            state.clear_unit();
        }
        DisguiseStep::Pick => {
            //Native has no empty-vector guard and reaches an invalid slot.
            //Stop this unsupported input explicitly; do not invent a tree
            //or silently spend a different Scenario draw. Retail has4.
            let last = rules
                .general
                .default_mirage_disguises
                .len()
                .checked_sub(1)
                .ok_or_else(|| {
                    "UpdateDisguise7468C0: DefaultMirageDisguises is empty".to_owned()
                })?;
            let picked = rng.next_range_i32_inclusive(0, last as i32) as usize;
            let disguise_type = interner.intern(&rules.general.default_mirage_disguises[picked]);
            substrate.entities.note_look(id);
            substrate
                .entities
                .get_mut(id)
                .expect("live disguise owner")
                .disguise_mut(frame)
                .acquire(frame, Some(disguise_type), None);
        }
    }
    //Clear/acquire invoke native radar dirtiness70CCF0. RadarTracker owns
    //its derived winner/color refresh and reads this state on every update;
    //no second retained dirty flag belongs in simulation.
    update_disguise_ring_visibility(substrate, session, houses, id);
    Ok(())
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "cloak_sound_tests.rs"]
mod sound_tests;

#[cfg(all(test, any(tests_sim_c_g, tests_sim_world_techno)))]
#[path = "mirage_disguise_tests.rs"]
pub(in crate::sim) mod mirage_tests;

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn cloak_table_owns_writes_and_clears_the_entity_cache() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let id = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        sim.substrate
            .install_cloak_record(id, CloakRuntime::new(10));
        sim.substrate.update_cloak(id, |cloak| {
            cloak.set_state_for_test(2);
            cloak.set_depth_for_test(7);
        });
        let cached = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.cloak())
            .expect("derived cache");
        assert_eq!(cached.state(), 2);
        assert_eq!(cached.depth(), 7);
        assert_eq!(sim.substrate.cloak(id), Some(cached));

        sim.substrate.remove_cloak(id);
        assert!(sim.substrate.cloak(id).is_none());
        assert!(
            sim.substrate
                .entities
                .get(id)
                .and_then(|entity| entity.cloak())
                .is_none()
        );
    }

    #[test]
    fn install_cloak_state_applies_fully_cloaked_to_a_new_runtime() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let id = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        assert!(sim.substrate.cloak(id).is_none());

        sim.substrate.install_cloak_state(id, 10, true);

        assert_eq!(
            sim.substrate.cloak(id).map(|cloak| cloak.state()),
            Some(2),
            "UnitClass::Unlimbo establishes state 2 on a new runtime"
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .and_then(|entity| entity.cloak())
                .map(|cloak| cloak.state()),
            Some(2)
        );
    }

    #[test]
    fn cloak_transition_vectors() {
        let mut state = CloakRuntime::new(0);
        let mut rng = SimRng::new(1);
        let facts = |frame, can_auto, should_uncloak| CloakTickFacts {
            current_frame: frame,
            state_zero_head_allows: true,
            can_auto_cloak: can_auto,
            should_uncloak,
            health_above_red: true,
            cloaking_speed: 1,
            cloak_delay_frames: 18,
            cloaking_stages: 9,
            invisible: false,
            owned_by_current_house: false,
            is_building: false,
        };
        state.tick(facts(0, true, false), &mut rng);
        assert_eq!(state.state, 1);
        for frame in 1..=5 {
            state.tick(facts(frame, true, false), &mut rng);
        }
        assert_eq!(state.state, 2, "visual state 3 completes active YR cloak");
        state.tick(facts(6, false, true), &mut rng);
        assert_eq!(state.state, 3);
        for frame in 7..=14 {
            state.tick(facts(frame, false, false), &mut rng);
        }
        assert_eq!(state.state, 0);
        assert_eq!(state.recloak_delay.duration(), 18);
    }

    #[test]
    fn a_zero_rate_cloak_stage_restarts_at_the_current_frame() {
        let mut cloak = CloakRuntime::new(0);
        cloak.state = 1;
        let facts = CloakTickFacts {
            current_frame: 50,
            state_zero_head_allows: true,
            can_auto_cloak: true,
            should_uncloak: false,
            health_above_red: true,
            cloaking_speed: 0,
            cloak_delay_frames: 0,
            cloaking_stages: 9,
            invisible: false,
            owned_by_current_house: false,
            is_building: false,
        };
        cloak.tick(facts, &mut SimRng::new(1));
        assert_eq!(cloak.step_timer, CloakStepTimer::started(50, 1));
    }

    #[test]
    fn healthy_autocloak_does_not_advance_scenario_rng() {
        let mut cloak = CloakRuntime::new(0);
        let mut rng = SimRng::new(0xC10A_C001);
        let before = rng.logical_state();
        let result = cloak.tick(
            CloakTickFacts {
                current_frame: 0,
                state_zero_head_allows: true,
                can_auto_cloak: true,
                should_uncloak: false,
                health_above_red: true,
                cloaking_speed: 1,
                cloak_delay_frames: 18,
                cloaking_stages: 9,
                invisible: false,
                owned_by_current_house: false,
                is_building: false,
            },
            &mut rng,
        );
        assert!(result.transitioned && !result.consumed_scenario_rng);
        assert_eq!(rng.logical_state(), before);
    }

    #[test]
    fn cloaking_speed_five_delays_each_progress_step() {
        let mut state = CloakRuntime::new(0);
        let mut rng = SimRng::new(1);
        let facts = |frame| CloakTickFacts {
            current_frame: frame,
            state_zero_head_allows: true,
            can_auto_cloak: true,
            should_uncloak: false,
            health_above_red: true,
            cloaking_speed: 5,
            cloak_delay_frames: 18,
            cloaking_stages: 9,
            invisible: false,
            owned_by_current_house: false,
            is_building: false,
        };
        state.tick(facts(0), &mut rng);
        for frame in 1..5 {
            state.tick(facts(frame), &mut rng);
            assert_eq!(state.depth, 0);
        }
        state.tick(facts(5), &mut rng);
        assert_eq!(state.depth, 1);
    }

    /// `TechnoClass::VisualCharacter @ 0x00703860` answers an opaque 0 for a
    /// fully decloaked (state 0) object and for a transition frame whose
    /// progress is still zero. A screen observer whose sensors cover the cell
    /// must not turn either window into the Ghost Miner's 50% ghost: both are
    /// fully visible and attackable. Found in real-machine play of a mod with
    /// `[General] CloakingStages=1` and `CloakDelay=0`, where a unit that
    /// gained cloak at elite rank fired (state 0) and then sat at depth 0 for
    /// its type's `CloakingSpeed` window.
    #[test]
    fn decloaked_and_zero_progress_windows_are_opaque_under_a_sensor_grid() {
        let screen = |senses| VisualCharacterQuery::screen(true, true, senses, false, false, false);
        for owned in [true, false] {
            assert_eq!(
                visual_character(0, 0, 1, false, false, owned, true, screen(true)),
                0,
                "a decloaked (state-0) unit is opaque even under a sensor grid (owned={owned})"
            );
        }
        for state in [1, 3] {
            assert_eq!(
                visual_character(state, 0, 1, false, false, false, true, screen(true)),
                0,
                "state {state} at progress 0 is opaque (the CloakingSpeed window)"
            );
        }
        assert_eq!(
            visual_character(2, 0, 1, false, false, false, true, screen(true)),
            3,
            "a fully cloaked sensed unit keeps its 50% ghost"
        );
    }

    /// Drive the reported tuning through production code: a custom unit type
    /// (MYUNIT) sets `CloakingSpeed=150`, the rules set `[General]
    /// CloakingStages=1` and `CloakDelay=0`. After firing, the single-stage
    /// uncloak reaches state 0 in one frame and auto-cloak reopens state 1
    /// with depth 0. The step timer holds that window for 150 frames; every
    /// frame must draw an opaque body, and only the completed state 2 may
    /// become the sensed 50% ghost.
    #[test]
    fn a_zero_progress_cloaking_speed_window_stays_opaque_until_state_2() {
        let mut cloak = CloakRuntime::new(0);
        let mut rng = SimRng::new(1);
        let screen = |senses| VisualCharacterQuery::screen(true, true, senses, false, false, false);
        let facts = |frame, can_auto| CloakTickFacts {
            current_frame: frame,
            state_zero_head_allows: true,
            can_auto_cloak: can_auto,
            should_uncloak: false,
            health_above_red: true,
            cloaking_speed: 150,
            cloak_delay_frames: 0,
            cloaking_stages: 1,
            invisible: false,
            owned_by_current_house: false,
            is_building: false,
        };
        let body = |c: &CloakRuntime| {
            visual_character(
                c.state(),
                c.depth() as i32,
                1,
                false,
                false,
                false,
                true,
                screen(true),
            )
        };
        cloak.establish_unlimbo_fully_cloaked();
        assert_eq!(cloak.state(), 2);
        assert_eq!(body(&cloak), 3, "a fully cloaked sensed unit is a ghost");
        assert!(cloak.start_uncloaking(0, 150, 1, false).transitioned);
        cloak.tick(facts(1, false), &mut rng);
        assert_eq!(
            cloak.state(),
            0,
            "single-stage uncloak completes in one frame"
        );
        assert_eq!(body(&cloak), 0, "decloaked to fire: opaque");
        cloak.tick(facts(2, true), &mut rng);
        assert_eq!(cloak.state(), 1);
        assert_eq!(cloak.depth(), 0);
        for frame in 3..152 {
            cloak.tick(facts(frame, true), &mut rng);
            assert_eq!(cloak.state(), 1, "frame {frame}: still cloaking");
            assert_eq!(cloak.depth(), 0, "frame {frame}: no step yet");
            assert_eq!(body(&cloak), 0, "frame {frame}: opaque under sensors");
        }
        cloak.tick(facts(152, true), &mut rng);
        assert_eq!(cloak.state(), 2, "cloak completed after 150 frames");
        assert_eq!(body(&cloak), 3, "completed cloak is a sensed ghost again");
    }

    /// In lockstep multiplayer, copying a disguised infantryman whose disguise
    /// holds no explicit house must not fall back to each peer's local
    /// `current_house()` and diverge the `entities` state hash.
    #[test]
    fn disguise_as_does_not_leak_local_current_house_in_lockstep() {
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=SPY\n1=E1\n\
             [SPY]\nStrength=100\nAgent=yes\n\
             [E1]\nStrength=100\n\
             [Clear]\nBuildable=yes\nFoot=100%\n",
        );
        let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
        let run_peer = |local_house_name: &str| {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xD159);
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
            sim.intern_rule_type_ids(&rules);
            sim.resolve_type_handles(&rules);
            let local = sim.interner().get(local_house_name).unwrap();
            sim.session.install_current_house(Some(local));
            let spy = sim.spawn_object("SPY", "Americans", 5, 5, 0, &rules).unwrap();
            let target = sim.spawn_object("E1", "Russians", 6, 5, 0, &rules).unwrap();
            // Disguised infantryman with no explicit disguise house (e.g. bare raise).
            sim.entity_mut_for_test(target)
                .unwrap()
                .disguise_mut(0)
                .raise(0);
            disguise_as(
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                spy,
                Some(target),
                true,
                &rules,
            );
            let worn_house = sim
                .entities()
                .get(spy)
                .and_then(|e| e.seldom.disguise.as_ref())
                .and_then(DisguiseRuntime::house);
            (worn_house, sim.state_hash())
        };
        let (house_a, hash_a) = run_peer("Americans");
        let (house_b, hash_b) = run_peer("Russians");
        assert_eq!(house_a, None);
        assert_eq!(house_b, None);
        assert_eq!(hash_a, hash_b);
    }
}
