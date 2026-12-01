//! Infantry fear, prone stance, idle actions, and Crawls speed helpers.
//!
//! This module owns Infantry fear decisions. Stance requests call the shared
//! `InfantryClass::Do_Action` owner; only an accepted action changes prone and
//! restarts the actor's retained stage. Combat and movement read that stance.
//!
//! ## Idle-action residuals
//! Mission Guard, Hunt and AreaGuard call the object receiver at their native
//! dispatch point. The receiver owns its admission, wait timer, Scenario draws
//! and facing change; fidgets synchronously call the existing Do_Action owner.
//! Remaining mechanisms are explicit:
//!
//! - Infantry actions and completion use the single Doing/Stage owner in
//!   `movement::infantry_action`; this fear receiver requests actions without
//!   advancing or copying that clock.
//! - The second fidget's one-in-three `VoiceComment=` draws on Main, not the
//!   Scenario stream: its gate is local-player-only and therefore
//!   client-dependent ([`crate::sim::world::Simulation::infantry_idle_comment`]).
//! - The idle NULL-source Scatter (`51D0D0`, from the panic and roll-8 arms)
//!   drops the owner's bridge-state answer: none of the three native callers
//!   reads the idle result, and a Guard/AreaGuard/Hunt civilian's first Walk
//!   Process has no Enter mission to change bridge state with.
//!
//! The actor-local fear receiver executes at InfantryAI51BF0B after Process.
//! It reads NavCom and the actual locomotor motion query independently.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::{Ability, ObjectType};
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::veterancy::has_weapon_ability;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::mission::timer::MissionTimer;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::infantry_action::infantry_do_action_random_start;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::client_world;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_is_human_player;
use crate::sim::world::owner_is_human;
use crate::util::fixed_math::{SIM_ZERO, SimFixed};

/// An infantryman's fear, stance, idle timer and failed-path answer.
/// - Fear: this module's fear receiver raises and decays it.
/// - Prone (`+0x6DB`): `InfantryClass::Do_Action` lies down on Down and
///   stands up on Up or Deploy ([`Self::lie_down`], [`Self::stand_up`]); Limbo
///   stands a boarding man up.
/// - The idle timer: this module's idle receiver re-arms it.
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
    /// [`WebTimer`] in the object's seldom part; this byte, in the record's
    /// padding, spares every man never webbed that read. Only
    /// [`GameEntity::renew_web`] sets it, with the timer.
    #[serde(default)]
    webbed: bool,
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

impl GameEntity {
    /// The web timer's remainder at `frame`, the value Firestorm 2.0 inlines
    /// at every reader of InfantryClass `+0x370`; 0 for a man never webbed
    /// and for every other object.
    pub fn web_remaining(&self, frame: i32) -> i32 {
        if !self
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.webbed)
        {
            return 0;
        }
        self.seldom.web.0.wrapping_sub(frame).max(0)
    }

    /// Whether an infantryman's web timer still runs at `frame`.
    pub fn is_webbed(&self, frame: i32) -> bool {
        self.web_remaining(frame) > 0
    }

    /// Firestorm 2.0's fresh-web test, inlined in `Evaluate_Object`
    /// (`0x0062D583..0x0062D5B6`) and `UnitClass::Firing_AI`
    /// (`0x0064E81D..0x0064E851`): more is left of the web than a quarter of
    /// the attacker's warhead `WebDuration=` (signed, toward zero).
    pub(crate) fn web_outlasts_quarter(&self, frame: i32, web_duration: i32) -> bool {
        self.web_remaining(frame) > web_duration / 4
    }

    /// The frame the web runs out (0 before any web), for the world hash.
    pub(crate) fn web_end(&self) -> i32 {
        self.seldom.web.0
    }

    /// Firestorm 2.0 `InfantryClass::Take_Damage` `0x004D2420..0x004D2476`:
    /// a new web of `duration` frames restarts an infantryman's timer only
    /// when the current remainder is not longer (`rem <= new`); otherwise
    /// the old one is kept.
    pub(crate) fn renew_web(&mut self, frame: i32, duration: i32) {
        if self.infantry.is_none() || self.web_remaining(frame) > duration {
            return;
        }
        self.seldom.web = WebTimer(frame.wrapping_add(duration));
        if let Some(infantry) = self.infantry.as_mut() {
            infantry.webbed = true;
        }
    }
}

impl Default for InfantryRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl InfantryRuntime {
    pub(crate) fn is_psycho(&self) -> bool {
        self.psycho
    }

    /// Infantry5220F0, Steam gamemd.
    pub(crate) fn make_psycho(&mut self) {
        self.psycho = true;
    }

    /// The fear level.
    pub fn fear_level(&self) -> u16 {
        self.fear_level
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
    pub(crate) fn lie_down(&mut self) {
        self.is_prone = true;
    }

    /// Do_Action's Up or Deploy, and Limbo's reset of a boarding man.
    pub(crate) fn stand_up(&mut self) {
        self.is_prone = false;
    }

    /// The failed-path receiver's write (`0x0051DAF0`): set for a nonzero
    /// Can_Enter_Cell answer (`0x0051DBBE`), clear for zero (`0x0051DBAC`).
    pub(crate) fn record_cell_entry(&mut self, blocked: bool) {
        self.cell_entry_blocked = blocked;
    }

    /// Install a fixture's fear.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_fear_level_for_test(&mut self, fear: u16) {
        self.fear_level = fear;
    }

    /// Install a fixture's stance.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_is_prone_for_test(&mut self, prone: bool) {
        self.is_prone = prone;
    }

    /// Install a fixture's idle timer.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_idle_action_timer_for_test(&mut self, timer: MissionTimer) {
        self.idle_action_timer = timer;
    }

    /// Install a fixture's failed-path answer.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_cell_entry_blocked_for_test(&mut self, blocked: bool) {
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

const MAX_FEAR: u16 = 300;
const FIRST_HIT_FEAR: u16 = 100;
/// Highest fear a damaging hit still latches back up to `FIRST_HIT_FEAR`.
///
/// gamemd's fear setter takes the repeated-hit ladder only when the hit has no
/// damager *or* fear is already above this value; every other damaging hit
/// re-latches. So the latch is not a first-hit special case — it fires on every
/// hit taken while fear sits anywhere in `0..=99`, which is the whole three-second
/// window after an infantryman stands back up.
const FEAR_LATCH_CEILING: u16 = 99;
const REPEATED_RED_ADD: u16 = 50;
const REPEATED_YELLOW_ADD: u16 = 25;
const PRONE_THRESHOLD: u16 = 50;

/// `InfantryClass::ReceiveDamage @ 0x00517FA0`'s fear gate: InfantryType `+0xEBC`
/// Fearless, then `HasWeaponAbility(0xD)` (`0x0070D0D0`; `0x00518CC8..0x00518CE3`).
pub fn is_fear_application_blocked(obj: &ObjectType, entity: &GameEntity) -> bool {
    obj.fearless || has_weapon_ability(entity.veterancy.rank_kind(), obj, Ability::Fearless)
}

/// InfantryClass::FireAt @0x0051DF60, retail gamemd.exe instructions:
/// 51DF82..51DFAA, after the base returns a Bullet. This write has no
/// Fearless/FEARLESS gate; mission queuing remains with the FireAt caller.
pub(crate) fn apply_empty_magazine_panic(obj: &ObjectType, entity: &mut GameEntity) -> bool {
    if entity.lifecycle.in_limbo()
        || !obj.fraidycat
        || entity.ammo().is_none_or(|ammo| ammo.current() != 0)
    {
        return false;
    }
    entity
        .infantry
        .as_mut()
        .expect("Infantry FireAt requires its class runtime")
        .fear_level = MAX_FEAR;
    true
}

pub fn can_decay_fear(obj: &ObjectType) -> bool {
    !obj.fearless
}

/// `gamemd.exe` Infantry521C10..521C3B (Foot virtual +518).
pub fn apply_panic_force(obj: &ObjectType, entity: &mut GameEntity) {
    if is_fear_application_blocked(obj, entity) {
        return;
    }
    if let Some(infantry) = entity.infantry.as_mut() {
        infantry.fear_level = MAX_FEAR;
    }
}

/// `gamemd.exe` Infantry521C40..521C5A (Foot virtual +51C): type Fearless
/// vetoes the fear0 write. Unlike Panic, this does not test the FEARLESS
/// ability or change stance, Doing, Stage, timers, targets or mission.
/// Unit/Aircraft inherit the empty Foot41C110 receiver.
pub(crate) fn apply_unpanic_force(obj: &ObjectType, entity: &mut GameEntity) {
    if obj.fearless {
        return;
    }
    if let Some(infantry) = entity.infantry.as_mut() {
        infantry.fear_level = 0;
    }
}

/// `InfantryClass::ReceiveDamage @ 0x00517FA0`'s fear write to `+0x6D4`
/// (`0x00518C5C..0x00518D40`): the latch, else the ConditionRed/Yellow ladder.
pub fn apply_fear_from_damage(
    obj: &ObjectType,
    entity: &mut GameEntity,
    damage_landed: i32,
    damager_present: bool,
    condition_red_ratio: f64,
    condition_yellow_ratio: f64,
) {
    if damage_landed == 0 || entity.health.current() == 0 {
        return;
    }
    let latch = damager_present
        && entity
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.fear_level <= FEAR_LATCH_CEILING);
    // Retail gamemd.exe InfantryClass::ReceiveDamage @0x00517FA0:
    //518C5C..518C91 returns from the sourced Fraidycat latch before the
    //Fearless/FEARLESS gates at518C94/518CC8. Panic keeps its shared gate.
    if !(latch && obj.fraidycat) && is_fear_application_blocked(obj, entity) {
        return;
    }
    let Some(infantry) = entity.infantry.as_mut() else {
        return;
    };
    // gamemd: a hit that names a damager and finds fear at or below the latch
    // ceiling *sets* fear outright — 300 for a Fraidycat, 100 otherwise — instead
    // of adding to it. Only a hit with no damager, or one taken while fear is
    // already above the ceiling, runs the health-band ladder below.
    if latch {
        infantry.fear_level = if obj.fraidycat {
            MAX_FEAR
        } else {
            FIRST_HIT_FEAR
        };
        return;
    }

    let add = repeated_fear_add(
        entity.health.ratio(obj.strength),
        condition_red_ratio,
        condition_yellow_ratio,
    );
    infantry.fear_level = infantry.fear_level.saturating_add(add).min(MAX_FEAR);
}

fn repeated_fear_add(
    ratio: crate::util::native_x87::MaskedX87Value,
    condition_red_ratio: f64,
    condition_yellow_ratio: f64,
) -> u16 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
    // Infantry518CEC..518D29: independent Greater predicates. Unordered
    // retains50 at the red compare and skips the yellow halving.
    let red = X87::load_f64(NativeF64Bits::from_bits(condition_red_ratio.to_bits()));
    let yellow = X87::load_f64(NativeF64Bits::from_bits(condition_yellow_ratio.to_bits()));
    let mut add = if X87::compare(ratio, red) == MaskedX87Ordering::Greater {
        REPEATED_YELLOW_ADD
    } else {
        REPEATED_RED_ADD
    };
    if X87::compare(ratio, yellow) == MaskedX87Ordering::Greater {
        add /= 2;
    }
    add
}

/// Firestorm 2.0 `InfantryClass::Take_Damage` 0x004D2380, its web arm
/// (`0x004D23D1..0x004D24A0`), after the prone head: a `Webby=` warhead
/// webs an infantryman whose type is not `IsWebImmune=`. In order:
/// - one Scenario call for `-WebDurationVariation..=WebDurationVariation`
///   (`0x004D2410`, Scenario `+0x218`), made even when the web is not
///   renewed;
/// - the web timer restarts at `WebDuration` plus that, unclamped, unless
///   more is left ([`GameEntity::renew_web`]);
/// - a forced Struggle that starts at a random stage (`0x004D2493`,
///   vt+0x3C0); its answer is ignored.
///
/// Answers whether it webbed him, which makes the hit's damage 0, so the
/// rest of the receiver does nothing (`0x004D24D4`). Not ported: the tag's
/// TEvent 53 (Paralyzed, `0x0061E6D0`), whose number is another event in
/// gamemd.
pub(crate) fn infantry_take_web(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut crate::sim::rng::SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    web: &crate::rules::warhead_type::WarheadWeb,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let Some(target) = substrate.entities.get(id) else {
        return false;
    };
    // VERA's receivers can find a man killed earlier in the same batch;
    // Firestorm's callers reach only one above zero strength
    // (`0x004467D6`), and a forced Struggle must not replace his death.
    if target.infantry.is_none()
        || target.health.current() <= 0
        || interner
            .object_type(target.type_ref(), rules)
            .is_none_or(|object| object.is_web_immune)
    {
        return false;
    }
    let variation = web.duration_variation;
    let extra = rng.next_range_i32_inclusive(variation.wrapping_neg(), variation);
    let duration = web.duration.wrapping_add(extra);
    let frame = session.binary_frame() as i32;
    if let Some(target) = substrate.entities.get_mut(id) {
        target.renew_web(frame, duration);
    }
    let struggle = crate::sim::movement::infantry_action::DO_STRUGGLE;
    if let Err(cause) = infantry_do_action_random_start(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        triggers,
        id,
        struggle,
        true,
        rules,
    ) {
        log::debug!("infantry {id} Struggle: {cause}");
    }
    true
}

impl crate::sim::world::Simulation {
    /// gamemd.exe `InfantryClass__Fear_Decay_Handler @ 0x005200B0`, called by InfantryAI at
    /// 51BF0B after Foot Process and before FireAtTarget5206B0/sequencer520AE0.
    /// Caller owns survival/warped admission. Returns the existing NULL Scatter
    /// owner's immediate Process bridge-state-change result.
    ///
    /// `infantry_movement_action --fear` records original accepted/refused
    /// Up/Down, actual House50B730/Walk75AB30 queries, scalar/clock writes and
    /// three complete RNG states. The comparison covers ordinary unlimited-
    /// ammo ground Infantry and supplied gate controls, not the whole AI.
    pub(crate) fn infantry_fear_turn(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let Some(actor) = self.substrate.entities.get(id) else {
            return Ok(false);
        };
        if actor.category() != crate::map::entities::EntityCategory::Infantry {
            return Ok(false);
        }
        let ares = rules.ares_form();
        // Ares InfantryClass_UpdatePanic1004CC80 (hook5200B3): a
        // Deactivated infantryman only counts its fear down, even Fearless,
        // and takes none of the stance, refill or Scatter work.
        if ares && actor.deactivated.is_offline() {
            if let Some(infantry) = self
                .substrate
                .entities
                .get_mut(id)
                .and_then(|actor| actor.infantry.as_mut())
                && infantry.fear_level > 0
            {
                infantry.fear_level -= 1;
            }
            return Ok(false);
        }
        let infantry = actor
            .infantry
            .as_ref()
            .ok_or("Infantry fear requires its class runtime")?;
        let object = self
            .object_type(actor.type_ref(), rules)
            .ok_or("Infantry fear requires its native type")?;
        let fraidycat = object.fraidycat;
        if infantry.fear_level > 0 {
            //5200CF: Fearless skips only the decrement, not stance requests.
            if can_decay_fear(object) {
                self.substrate
                    .entities
                    .get_mut(id)
                    .expect("retained fear receiver")
                    .infantry
                    .as_mut()
                    .expect("retained Infantry runtime")
                    .fear_level -= 1;
            }
            // InfantryClass__Fear_Decay_Handler @0x005200B0, retail gamemd.exe:
            //5200E1..520105: only this positive-fear visit reaching zero can refill an empty
            // armed actor. Copy the current type's signed Ammo; no reload
            // timer, RNG draw or detach belongs to this arm. Installed Ares
            // InfantryClass_UpdatePanic_DontReload (5200D7) resumes at 52010B.
            if !ares {
                let refill = self.substrate.entities.get(id).and_then(|actor| {
                    if actor.infantry.as_ref()?.fear_level != 0 || actor.ammo()?.current() != 0 {
                        return None;
                    }
                    let object = self.object_type(actor.type_ref(), rules)?;
                    crate::sim::combat::combat_weapon::is_armed(
                        actor,
                        object,
                        &self.substrate.entities,
                        rules,
                        &self.interner,
                    )
                    .then_some(object.ammo)
                });
                if let Some(type_ammo) = refill {
                    self.substrate
                        .entities
                        .get_mut(id)
                        .expect("retained fear receiver")
                        .ammo_mut()
                        .expect("empty Techno ammo was read above")
                        .refill_empty_from_type(type_ammo);
                }
            }
            let actor = self
                .substrate
                .entities
                .get(id)
                .expect("retained fear receiver");
            let infantry = actor.infantry.as_ref().expect("retained Infantry runtime");
            let fear = infantry.fear_level;
            let prone = infantry.is_prone;
            let doing = actor
                .mission_leaf
                .as_infantry()
                .ok_or("Infantry fear requires its Doing leaf")?
                .doing();
            //520124..145/520165..17D: actual Doing27..30, independently
            // of a deploy adapter. Undeploy31 still asks the class receiver,
            // whose uninterruptible-action admission can refuse it.
            if !matches!(doing, 27..=30) {
                if prone && fear < PRONE_THRESHOLD {
                    //520150..158: neither NavCom nor motion gates Up.
                    let answer = infantry_do_action(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &self.team_script_vm,
                        &self.houses,
                        self.map.zone_grid.as_ref(),
                        &self.map.path_grid,
                        &self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        self.map.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        &self.trigger_runtime,
                        id,
                        7,
                        false,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    answer?;
                } else if !prone && fear >= PRONE_THRESHOLD {
                    let human = self
                        .houses
                        .get(&actor.owner())
                        .ok_or("Infantry fear requires its native House")?
                        .is_controlled_by_human(self.session.rule_policy());
                    //52018E..1BA: only a human owner tests these separate
                    // inputs. A movement order is not IsMoving+10.
                    let under_way = human
                        && (actor.navigation.nav_com().is_some()
                            || crate::sim::movement::motion_query::is_moving(actor)
                                .ok_or("Infantry fear requires active IsMoving state")?);
                    // Ares 3.0 InfantryClass_UpdatePanic_ProneWater 100256F0
                    // (hook 0x005201CC): no prone Down on a Beach or Water
                    // cell (GetCell's LandType); the tail at 0x005201DC runs.
                    let wet = if ares {
                        use crate::rules::terrain_rules::LandType;
                        self.map
                            .resolved_terrain
                            .as_ref()
                            .and_then(|terrain| {
                                terrain.cell(actor.position.rx(), actor.position.ry())
                            })
                            .is_some_and(|cell| {
                                cell.land_type == LandType::Beach.as_index()
                                    || cell.land_type == LandType::Water.as_index()
                            })
                    } else {
                        false
                    };
                    if !under_way && !fraidycat && !wet {
                        //5201CE..1D6: Crawls and accepted/refused prone/clock
                        // writes belong solely to Infantry51D6F0.
                        let answer = infantry_do_action(
                            self.playfield_bounds(),
                            self.playfield_size_height(),
                            self.object_placement_scope_depth(),
                            &mut self.substrate,
                            &mut self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.debug_tools,
                            &mut self.scenario_rng,
                            &self.fog,
                            &self.house_alliances,
                            &mut self.lifecycle_test_events,
                            &mut self.sound_events,
                            &self.team_script_vm,
                            &self.houses,
                            self.map.zone_grid.as_ref(),
                            &self.map.path_grid,
                            &self.map.resolved_terrain,
                            &self.map.shared_cell_dummy,
                            self.map.overlay_grid.as_ref(),
                            &self.ares_firestorm,
                            &self.trigger_runtime,
                            id,
                            5,
                            false,
                            rules,
                        );
                        self.apply_call_follow_ups(rules, effects);
                        answer?;
                    }
                }
            }
        }
        //5201DC..254: this tail is outside the positive-fear/decay branch.
        if !fraidycat {
            return Ok(false);
        }
        let Some(actor) = self.substrate.entities.get(id) else {
            return Ok(false);
        };
        let fear = actor
            .infantry
            .as_ref()
            .ok_or("Infantry panic requires its class runtime")?
            .fear_level;
        if fear <= PRONE_THRESHOLD {
            return Ok(false);
        }
        let doing = actor
            .mission_leaf
            .as_infantry()
            .ok_or("Infantry panic requires its Doing leaf")?
            .doing();
        if matches!(doing, 27..=30) || actor.is_falling_down() {
            return Ok(false);
        }
        //520236 queries motion before52023D reads NavCom.
        if crate::sim::movement::motion_query::is_moving(actor)
            .ok_or("Infantry panic requires active IsMoving state")?
            || actor.navigation.nav_com().is_some()
        {
            return Ok(false);
        }
        self.scatter(
            id,
            None,
            crate::sim::movement::ScatterFlags::new(true, false),
            rules,
            registry,
            effects,
        )
    }
}

// ---------------------------------------------------------------------------
// Idle actions
// ---------------------------------------------------------------------------

/// Inclusive top of the draw gamemd uses as the idle wait's random fraction,
/// scaled by the recorded native reciprocal at `0x007E3570`.
const IDLE_WAIT_FRACTION_MAX: u32 = 0x7fff_fffe;
/// Inclusive top of the idle action roll. Eleven outcomes, one of which (0) is
/// the do-nothing arm — the reason infantry do not fidget on every timer expiry.
const IDLE_ROLL_MAX: u32 = 10;
/// Inclusive top of the idle facing draw — the eight infantry facings.
const IDLE_FACING_MAX: u32 = 7;
/// Facing bytes between two adjacent eighth-turns (256 / 8).
const IDLE_FACING_STEP: u8 = crate::util::direction::FACING_UNITS_PER_DIRECTION;
/// Fear above which a Fraidycat type panics out of the idle turn instead.
const IDLE_PANIC_FEAR: u16 = 50;
/// The one type whose idle roll is biased, by name. gamemd tests the object's
/// type against this string and, on a second sub-roll, forces the wandering arm.
const IDLE_BIASED_TYPE: &str = "COW";
/// The biased type takes the wander arm when its sub-roll lands under this.
const IDLE_BIAS_THRESHOLD: u32 = 5;

/// What one idle turn decided to do.
///
/// gamemd's eleven-way roll has four outcomes: nothing, the two fidget
/// sequences, and a random facing change (which four of the eleven arms take).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleAction {
    /// Roll 0 — the turn is spent without doing anything.
    Nothing,
    /// Rolls 3, 4, 5 — the first fidget.
    Fidget1,
    /// Rolls 1, 2, 7 — the second fidget, followed by the one-in-three
    /// voice comment ([`crate::sim::world::Simulation::infantry_idle_comment`]).
    Fidget2,
    /// Rolls 6, 8, 9, 10 — turn to a random facing.
    TurnInPlace,
}

/// Turn one idle roll into the action it selects.
fn idle_action_for_roll(roll: u32) -> IdleAction {
    match roll {
        1 | 2 | 7 => IdleAction::Fidget2,
        3..=5 => IdleAction::Fidget1,
        6 | 8..=IDLE_ROLL_MAX => IdleAction::TurnInPlace,
        _ => IdleAction::Nothing,
    }
}

/// Infantry5216D0 calls the timer predicate7099E0, then actual ILocomotion+10
/// before prone6DB, firing68D and Doing6C4. Caller mission/logic-vector
/// admissions stay with those callers: neither NavCom nor animation nor a
/// target is an idle receiver gate. Unsupported motion payloads are explicit
/// errors; no adapter or sequence is substituted for their missing query.
fn idle_action_ready(entity: &GameEntity, frame: u32) -> Result<bool, String> {
    use crate::sim::movement::infantry_action::{DO_GUARD, DO_READY, DO_TREAD};
    let Some(infantry) = entity.infantry.as_ref() else {
        return Ok(false);
    };
    if !infantry.idle_action_timer.due(frame) {
        return Ok(false);
    }
    let moving = crate::sim::movement::motion_query::is_moving(entity)
        .ok_or("Infantry idle action requires represented locomotor motion")?;
    let leaf = entity
        .mission_leaf
        .as_infantry()
        .ok_or("Infantry idle action requires native Doing")?;
    Ok(!moving
        && !infantry.is_prone
        && leaf.firing_sequence_latch() == 0
        && matches!(leaf.doing(), DO_READY | DO_GUARD | DO_TREAD))
}

/// Point an idle infantryman at one of the eight facings, with no turn animation.
///
/// gamemd converts the `0..=7` draw to a facing byte of `index * 32` and pushes
/// it through the body's snap setter (`+0x388` Set_Current, `0x0051CF34`/
/// `0x0051D014`/`0x0051D092`) — the same no-smoothing path spawn and deploy
/// use, which is why an idle man appears to have simply turned rather than
/// rotated.
fn set_idle_facing(entity: &mut GameEntity, facing_index: u8, frame: u32) {
    let facing_byte = facing_index.wrapping_mul(IDLE_FACING_STEP);
    entity.body_facing.snap(u16::from(facing_byte) << 8, frame);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleTurn {
    Refused,
    Spent,
    Fidget(i32),
    NullSourceScatter,
}

/// Single Infantry51CDB0 decision body. The world receiver applies its class
/// action immediately, before a mission caller can spend its cadence draw.
/// `ares` is the game's `RuleSet::ares_form`. A refused turn draws nothing
/// and leaves the stream unwritten.
fn select_idle_action(
    entity: &mut GameEntity,
    object: &ObjectType,
    controlled_by_human: bool,
    frequency: f64,
    rng: &mut crate::sim::rng::SimRng,
    frame: u32,
    ares: bool,
) -> Result<IdleTurn, String> {
    use crate::sim::movement::infantry_action::{DO_IDLE1, DO_IDLE2};
    if !idle_action_ready(entity, frame)? {
        return Ok(IdleTurn::Refused);
    }
    // 51CDD9..51CE26: the timer controls subsequent Scenario draws, so its
    // frames take the native arithmetic, unquantized and unclamped.
    // Native execution: `anytown_damage/foot_missions` idle controls.
    let (wait, _) = crate::util::native_random::minutes_timer_frames(
        crate::util::native_x87::NativeF64Bits::from_bits(frequency.to_bits()),
        rng.next_range_u32_inclusive(0, IDLE_WAIT_FRACTION_MAX),
    );
    let infantry = entity.infantry.as_mut().expect("admitted Infantry");
    infantry.idle_action_timer.defer(frame, wait as u32);
    //51CE35..3E precede both the panic gate and every action/facing draw.
    if object.fraidycat && !controlled_by_human && infantry.fear_level > IDLE_PANIC_FEAR {
        return Ok(IdleTurn::NullSourceScatter);
    }
    let mut roll = rng.next_range_u32_inclusive(0, IDLE_ROLL_MAX);
    // Ares 3.0 InfantryClass_Idle (10049740, hook 0x51CE9A) tests `IsCow`
    // in place of the ID, and under EMP takes no bias and leaves the roll
    // register (EDI) holding the frame it loaded at 0x0051CE10.
    let biased_type = if ares {
        if entity.emp_remaining() > 0 {
            roll = frame;
            false
        } else {
            object.techno_combat().roles().is_cow()
        }
    } else {
        object.id.eq_ignore_ascii_case(IDLE_BIASED_TYPE)
    };
    if biased_type && rng.next_range_u32_inclusive(0, IDLE_ROLL_MAX) < IDLE_BIAS_THRESHOLD {
        roll = 8;
    }
    Ok(match idle_action_for_roll(roll) {
        IdleAction::Fidget1 => IdleTurn::Fidget(DO_IDLE1),
        IdleAction::Fidget2 => IdleTurn::Fidget(DO_IDLE2),
        IdleAction::TurnInPlace => {
            let index = rng.next_range_u32_inclusive(0, IDLE_FACING_MAX) as u8;
            set_idle_facing(entity, index, frame);
            if roll == 8 && (biased_type || (object.fraidycat && !controlled_by_human)) {
                IdleTurn::NullSourceScatter
            } else {
                IdleTurn::Spent
            }
        }
        IdleAction::Nothing => IdleTurn::Spent,
    })
}

impl crate::sim::world::Simulation {
    /// Infantry UpdateIdleAction51CDB0, called synchronously by the mission
    /// handler. Returns its native admitted result even when Do_Action refuses.
    /// Original E1 AreaGuard4D6F2B invokes this before cadence4D703A/65C7E0;
    /// `anytown_damage/foot_missions` records the ordered native transaction.
    pub(crate) fn infantry_idle_action(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let Some(actor) = self.substrate.entities.get(id) else {
            return Ok(false);
        };
        // Guard/Hunt/AreaGuard dispatch the class virtual. Non-Infantry
        // receivers inherit the false stub; they never resolve an Infantry
        // type or touch its idle timer (Unit vtable+0x478 is 0x0041C040).
        if actor.category() != crate::map::entities::EntityCategory::Infantry {
            return Ok(false);
        }
        let object = self
            .object_type(actor.type_ref(), rules)
            .ok_or("Infantry idle action requires its native type")?;
        let controlled_by_human = owner_is_human(&self.session, &self.houses, actor.owner());
        let turn = select_idle_action(
            self.substrate
                .entities
                .get_mut(id)
                .expect("retained Infantry"),
            object,
            controlled_by_human,
            rules.general.idle_action_frequency,
            &mut self.scenario_rng,
            self.session.binary_frame(),
            rules.ares_form(),
        )?;
        match turn {
            IdleTurn::Refused => return Ok(false),
            IdleTurn::Fidget(action) => {
                //51CEEA/51CF4C pass action9/10, force0, random-stage0 for
                // every Infantry class, including ordinary ground E1.
                let answer = infantry_do_action(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &self.team_script_vm,
                    &self.houses,
                    self.map.zone_grid.as_ref(),
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    self.map.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    id,
                    action,
                    false,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                answer?;
                if action == crate::sim::movement::infantry_action::DO_IDLE2 {
                    infantry_idle_comment(
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &mut self.main_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.sound_events,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        &self.super_weapons,
                        id,
                        rules,
                        effects,
                    );
                }
            }
            IdleTurn::NullSourceScatter => {
                // vt+0x174 Scatter(NullCoord 0xA8F200, forced 1, no-kidding
                // 0): the panic arm 0x0051CE60..0x0051CE76 and the roll-8 arm
                // 0x0051D049.
                self.scatter(
                    id,
                    None,
                    crate::sim::movement::ScatterFlags::new(true, false),
                    rules,
                    registry,
                    effects,
                )?;
            }
            IdleTurn::Spent => {}
        }
        Ok(true)
    }
}

/// `0x0051CF52..0x0051CFCB`, after the second fidget's Do_Action: an
/// unselected (`+0x83`) man of a `HouseClass::IsHumanPlayer @ 0x0050B6F0`
/// house whose type has a `VoiceComment=` takes one Main
/// `RandomRanged(0, 2)` (`0x0051CF90`) and on 0 plays the first comment at
/// his Location (`VocClass::PlayAt @ 0x007509E0`).
pub(crate) fn infantry_idle_comment(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    main_rng: &mut crate::sim::rng::SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(actor) = entities.get(id) else {
        return;
    };
    if actor.seldom.selection.is_selected()
        || !house_is_human_player(session, houses, actor.owner())
    {
        return;
    }
    let Some(comment) = interner
        .object_type(actor.type_ref(), rules)
        .and_then(|object| object.voice_comment.first())
    else {
        return;
    };
    if main_rng.next_range_i32_inclusive(0, 2) != 0 {
        return;
    }
    let event = crate::sim::world::SimSoundEvent::voc_at_location(
        rules.sound_name(comment),
        actor,
        terrain,
    );
    sounds.emit(event);
    effects.flush_sound(
        || {
            client_world(
                session,
                interner,
                houses,
                alliances,
                fog,
                terrain,
                entities,
                &*sounds,
                super_weapons,
            )
        },
        rules,
    );
}

/// Test compatibility for old logic-vector fixtures. Production mission
/// callers use the synchronous object receiver above. This adapter keeps only
/// outer AI/logic-vector gates and delegates every idle decision to its owner;
/// returned fidgets require the real Do_Action receiver to enact them. It
/// drops a NULL-source Scatter turn, which production enacts.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_idle_actions(
    entities: &mut crate::sim::entity_store::EntityStore,
    order: &[u64],
    houses: &crate::sim::houses::Houses,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    frame: u32,
) -> Vec<(u64, i32)> {
    let mut fidgets = Vec::new();
    for &id in order {
        let Some(entity) = entities.get_mut(id) else {
            continue;
        };
        if (entity.lifecycle.in_limbo() && !entity.passenger_role().in_open_transport())
            || !entity.is_active()
            || entity.ai_frozen()
        {
            continue;
        }
        let type_name = interner.resolve(entity.type_ref());
        let Some(obj) = rules.object(type_name) else {
            continue;
        };
        let controlled_by_human = houses.get(&entity.owner()).is_some_and(|house| {
            house.is_controlled_by_human(crate::rules::rule_policy::RulePolicy::stock_campaign())
        });
        if let IdleTurn::Fidget(action) = select_idle_action(
            entity,
            obj,
            controlled_by_human,
            rules.general.idle_action_frequency,
            rng,
            frame,
            rules.ares_form(),
        )
        .expect("native idle fixture requires represented Infantry state")
        {
            fidgets.push((id, action));
        }
    }
    fidgets
}

pub fn is_prone_for_damage(entity: &GameEntity) -> bool {
    entity.infantry.is_some_and(|infantry| infantry.is_prone)
}

/// `InfantryClass::GetMovementSpeed @ 0x00521D80`'s prone arm: retail applies
/// the two integer sequences below at `0x00521DA4..0x00521DBB` (`Crawls=`) and
/// `0x00521DBC..0x00521DC3` (no `Crawls=`).
///
/// Phobos's `InfantryClass_CurrentSpeed_ProneSpeed` hook at `0x00521D94`
/// replaces both with `static_cast<int>(speed * ProneSpeed)`, so a `multiplier`
/// short-circuits them. The product is a plain IEEE double; Rust's `as i32`
/// truncates toward zero, as the C++ cast does. Every multiplier the readers
/// store is a widened binary32 or a 0.67/1.5 default, so the product of a
/// whole speed truncates alike under x87 and SSE2.
pub fn apply_prone_speed(speed: SimFixed, crawls: bool, multiplier: Option<f64>) -> SimFixed {
    if speed <= SIM_ZERO {
        return speed;
    }
    let whole_speed = speed.to_num::<i32>().max(0);
    if let Some(multiplier) = multiplier {
        return SimFixed::from_num((f64::from(whole_speed) * multiplier) as i32);
    }
    let adjusted = if crawls {
        (whole_speed.saturating_mul(2) + 2) / 3
    } else {
        whole_speed + whole_speed / 2
    };
    SimFixed::from_num(adjusted)
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "infantry_damage_fear_tests.rs"]
mod damage_fear_tests;

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::infantry::InfantryRuntime;
    use crate::sim::intern::test_intern;

    fn rules_for(section: &str) -> RuleSet {
        rules_with_art(section, &IniFile::empty())
    }

    /// [`rules_for`] with `art` as the fixed ART its passes read.
    fn rules_with_art(section: &str, art: &IniFile) -> RuleSet {
        RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&format!(
                "[InfantryTypes]\n0=E1\n\n[VehicleTypes]\n\n[AircraftTypes]\n\n[BuildingTypes]\n\n[E1]\nStrength=100\nArmor=flak\nSpeed=4\n{section}\n"
            )),
            art,
        )
        .expect("rules should parse")
    }

    fn infantry_obj(section: &str, crawls: bool) -> crate::rules::object_type::ObjectType {
        let rules = rules_for(section);
        let mut obj = rules.object("E1").expect("E1").clone();
        obj.crawls = crawls;
        obj
    }

    fn infantry(hp: i32) -> GameEntity {
        use crate::sim::mission::state::MissionTestFixture;
        use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

        let mut e = GameEntity::new_at_frame_zero_for_test(
            1,
            0,
            0,
            0,
            0,
            test_intern("Test"),
            Health::new(hp),
            test_intern("E1"),
            EntityCategory::Infantry,
            0,
            5,
            false,
        );
        e.infantry = Some(InfantryRuntime::new());
        // Supply the standing post-Unlimbo boundary this leaf fixture skips:
        // Techno 0x006F6E2A..0x006F6E4F enters idle and commences Guard.
        // The constructor itself correctly leaves the committed selector at NONE.
        e.lifecycle.set_in_limbo_for_test(false);
        e.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Guard),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        e
    }

    #[test]
    fn wide_damage_and_live_signed_strength_reach_native_fear_ladder() {
        let mut obj = infantry_obj("", false);
        let mut entity = infantry(100);
        obj.strength = 100;
        apply_fear_from_damage(&obj, &mut entity, 65536, true, 0.25, 0.5);
        assert_eq!(entity.infantry.as_ref().unwrap().fear_level, 100);
        obj.strength = -100;
        apply_fear_from_damage(&obj, &mut entity, 65536, false, 0.25, 0.5);
        assert_eq!(entity.infantry.as_ref().unwrap().fear_level, 150);
        obj.strength = 400;
        apply_fear_from_damage(&obj, &mut entity, 65536, false, 0.25, 0.5);
        assert_eq!(entity.infantry.as_ref().unwrap().fear_level, 200);
        // Both comparisons execute; reversed thresholds are not an else-if ladder.
        obj.strength = 100;
        apply_fear_from_damage(&obj, &mut entity, 65536, false, 2.0, 0.5);
        assert_eq!(entity.infantry.as_ref().unwrap().fear_level, 225);
    }

    #[test]
    fn hit_inside_the_latch_band_snaps_fear_back_up() {
        // The gap this pins: a hit taken while fear is already part-way decayed.
        // gamemd re-latches to 100 (300 Fraidycat) anywhere in 0..=99, which is
        // what keeps infantry pinned prone under sustained fire; the previous
        // code returned without touching fear for 1..=99, so they popped up.
        let rules = rules_for("");
        let obj = rules.object("E1").unwrap();
        for start in [1u16, 40, FEAR_LATCH_CEILING] {
            let mut e = infantry(90);
            e.infantry.as_mut().unwrap().fear_level = start;
            apply_fear_from_damage(obj, &mut e, 10, true, 0.25, 0.5);
            assert_eq!(
                e.infantry.unwrap().fear_level,
                FIRST_HIT_FEAR,
                "fear {start} should re-latch to {FIRST_HIT_FEAR}"
            );
        }

        let rules = rules_for("Fraidycat=yes\n");
        let obj = rules.object("E1").unwrap();
        let mut e = infantry(90);
        e.infantry.as_mut().unwrap().fear_level = 40;
        apply_fear_from_damage(obj, &mut e, 10, true, 0.25, 0.5);
        assert_eq!(e.infantry.unwrap().fear_level, MAX_FEAR);
    }

    fn fear_corpus() -> &'static serde_json::Value {
        let native = crate::test_fixture::json("tools/spatial_oracle/infantry_fear_action.json");
        assert_eq!(native["rows"].as_array().unwrap().len(), 46);
        native
    }

    /// The same supplied prior-state controls as the native movement-action
    /// VM, using production rules/ART readers for its synthetic key values.
    /// These are class-receiver controls, not a native constructor/map load.
    fn fear_fixture(row: &serde_json::Value) -> (crate::sim::world::Simulation, RuleSet) {
        use crate::sim::components::{DriveCoord, NavTargetRef};
        use crate::sim::house_state::HouseState;
        use crate::sim::movement::locomotor::LocomotorState;
        use crate::sim::rng::SimRng;
        use crate::sim::stage::StageClass;
        use crate::sim::timer::CdTimer;
        use crate::sim::world::Simulation;

        let input = &row["input"];
        let before = &row["before"];
        let yes_no = |key: &str, default: bool| {
            if input[key].as_bool().unwrap_or(default) {
                "yes"
            } else {
                "no"
            }
        };
        let records: String = crate::rules::infantry_sequence::NATIVE_SEQUENCE_NAMES
            .iter()
            .enumerate()
            .map(|(action, name)| {
                let absent = input["absent"].as_bool().unwrap_or(false)
                    && input["request"].as_u64() == Some(action as u64);
                format!("{name}=0,{},0\n", if absent { 0 } else { 6 })
            })
            .collect();
        let art = IniFile::from_str(&format!(
            "[E1]\nSequence=FearFixture\nCrawls={}\n[FearFixture]\n{records}",
            yes_no("crawls", true)
        ));
        let mut rules = rules_with_art(
            &format!(
                "Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
                 Fearless={}\nFraidycat={}\n",
                yes_no("fearless", false),
                yes_no("fraidycat", false)
            ),
            &art,
        );
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        // Native fixture supplies Type+EBD directly. The production reader
        // binds that Crawls byte from ART, not RULES, before Down51D77A.
        assert_eq!(
            rules.object("E1").unwrap().crawls,
            input["crawls"].as_bool().unwrap_or(true),
            "supplied native Crawls input: {}",
            input["name"]
        );
        let mut sim = Simulation::with_seed(31);
        sim.session.set_binary_frame_for_test(100);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                input["game_mode_nonzero"].as_bool().unwrap_or(true),
            ),
        );
        *sim.scenario_rng = SimRng::new(31);
        *sim.main_rng = SimRng::new(31);
        *sim.mapgen_rng = SimRng::new(31);
        let owner = sim.interner.intern("FearOwner");
        let mut house = HouseState::new(
            owner,
            0,
            None,
            input["human"].as_bool().unwrap_or(false),
            0,
            10,
        );
        house.set_player_control_for_test(input["player_control"].as_bool().unwrap_or(false));
        sim.houses.register(house);
        let mut actor = GameEntity::new_at_frame_zero_for_test(
            1,
            0,
            0,
            0,
            0,
            owner,
            Health::new(100),
            sim.interner.intern("E1"),
            EntityCategory::Infantry,
            0,
            5,
            false,
        );
        actor.lifecycle.set_in_limbo_for_test(false);
        actor.set_falling_down_for_test(input["object_is_falling_down"].as_bool().unwrap_or(false));
        actor
            .mission_leaf
            .set_infantry_doing_verified(before["doing"].as_i64().unwrap() as i32)
            .unwrap();
        actor.infantry = Some(InfantryRuntime::new());
        let infantry = actor.infantry.as_mut().unwrap();
        infantry.fear_level = before["fear"].as_u64().unwrap() as u16;
        infantry.is_prone = before["prone"] != 0;
        let mut loco = LocomotorState::from_object_type(rules.object("E1").unwrap(), 100);
        if input["moving"].as_bool().unwrap_or(false) {
            // Existing Walk MoveTo owns this retained moving byte; fear asks
            // IsMoving rather than inferring it from this destination.
            loco.set_walk_destination(Some(DriveCoord {
                x: 2880,
                y: 2624,
                z: 0,
            }));
        }
        actor.locomotor = Some(loco);
        if input["nav"].as_bool().unwrap_or(false) {
            actor
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(4, 4)));
        }
        actor.install_native_stage_fixture(StageClass::from_native_fixture(
            before["stage"].as_i64().unwrap() as i32,
            before["changed"].as_u64().unwrap() as u8,
            CdTimer::from_raw(
                before["timer_start"].as_i64().unwrap() as i32,
                before["timer_duration"].as_i64().unwrap() as i32,
            ),
            before["rate"].as_i64().unwrap() as i32,
            before["increment"].as_i64().unwrap() as i32,
        ));
        sim.substrate.entities.insert(actor);
        (sim, rules)
    }

    fn assert_native_fear_state(
        entities: &crate::sim::entity_store::EntityStore,
        scenario_rng: &crate::sim::rng::SimRng,
        main_rng: &crate::sim::rng::SimRng,
        mapgen_rng: &crate::sim::rng::SimRng,
        row: &serde_json::Value,
    ) {
        use serde_json::json;
        let expected = &row["after"];
        let name = row["input"]["name"].as_str().unwrap();
        let actor = entities.get(1).unwrap();
        let infantry = actor.infantry.as_ref().unwrap();
        assert_eq!(
            infantry.fear_level,
            expected["fear"].as_u64().unwrap() as u16,
            "{name}: fear"
        );
        assert_eq!(infantry.is_prone, expected["prone"] != 0, "{name}: prone");
        assert_eq!(
            actor.mission_leaf.as_infantry().unwrap().doing(),
            expected["doing"].as_i64().unwrap() as i32,
            "{name}: Doing"
        );
        assert_eq!(
            serde_json::to_value(actor.native_stage()).unwrap(),
            json!({
                "value": expected["stage"], "changed": expected["changed"],
                "timer": {"start_frame": expected["timer_start"], "duration": expected["timer_duration"]},
                "rate": expected["rate"], "increment": expected["increment"],
            }),
            "{name}: retained native stage including refused actions"
        );
        assert_eq!(
            crate::sim::movement::motion_query::is_moving(actor),
            Some(expected["moving"] != 0),
            "{name}: actual motion"
        );
        for (stream, rng) in [
            ("scenario", scenario_rng.native_state_hex()),
            ("main", main_rng.native_state_hex()),
            ("mapgen", mapgen_rng.native_state_hex()),
        ] {
            assert_eq!(
                rng,
                row["rng_after"][stream].as_str().unwrap(),
                "{name}: full {stream} state"
            );
        }
    }

    /// Fail-first witness: original5200B0 requests Up(7,0,0), but the shared
    /// unchanged-action51D90B refusal retains prone and every clock field.
    #[test]
    fn native_fear_up_refusal_retains_prone() {
        let native = fear_corpus();
        let row = native["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "up_same_refusal")
            .unwrap();
        let (mut sim, rules) = fear_fixture(row);
        assert!(
            !sim.infantry_fear_turn(
                1,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default()
            )
            .unwrap()
        );
        assert_native_fear_state(
            &sim.substrate.entities,
            &sim.scenario_rng,
            &sim.main_rng,
            &sim.mapgen_rng,
            row,
        );
    }

    /// Original5200B0 -> actual House50B730/Walk75AB30 ->51D6F0.42 full
    /// unlimited-ammo controls compare scalar, Doing, prone, entire stage and
    /// all three RNGs. The finite-ammo controls and the pre-Scatter boundary
    /// stay native prerequisite evidence; no result is invented for them.
    #[test]
    fn native_fear_receiver_matches_action_admission_clock_and_full_rng() {
        use crate::sim::rng::trace_draws;
        let native = fear_corpus();
        let mut compared = 0;
        for row in native["rows"].as_array().unwrap() {
            if row["input"]["ammo"] == 0 || row["returned"] == false {
                continue;
            }
            let (mut sim, rules) = fear_fixture(row);
            for (stream, rng) in [
                ("scenario", sim.scenario_rng.native_state_hex()),
                ("main", sim.main_rng.native_state_hex()),
                ("mapgen", sim.mapgen_rng.native_state_hex()),
            ] {
                assert_eq!(
                    rng,
                    row["rng_before"][stream].as_str().unwrap(),
                    "supplied full {stream} state"
                );
            }
            let (changed, draws) = trace_draws(|| {
                sim.infantry_fear_turn(
                    1,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap()
            });
            assert!(!changed);
            assert!(
                draws.is_empty(),
                "{}: receiver draws no RNG",
                row["input"]["name"]
            );
            assert_native_fear_state(
                &sim.substrate.entities,
                &sim.scenario_rng,
                &sim.main_rng,
                &sim.mapgen_rng,
                row,
            );
            compared += 1;
        }
        assert_eq!(compared, 42);
    }

    /// Ares 100256F0 (hook 0x5201CC): the native `down_threshold51` control
    /// goes prone on clear ground, but not standing on a Beach cell.
    #[test]
    fn ares_panicking_infantry_does_not_go_prone_on_a_beach() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::terrain_rules::LandType;
        let native = fear_corpus();
        let row = native["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "down_threshold51")
            .unwrap();
        for (land, prone) in [(LandType::Clear, true), (LandType::Beach, false)] {
            let (mut sim, rules) = fear_fixture(row);
            let mut terrain = crate::map::resolved_terrain::test_retail_clear_grid(4, 4);
            terrain.cell_mut_for_test(0, 0).unwrap().land_type = land.as_index();
            sim.install_resolved_terrain_for_new_map(terrain);
            sim.infantry_fear_turn(
                1,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
            let infantry = sim.entities().get(1).unwrap().infantry.as_ref().unwrap();
            assert_eq!(infantry.is_prone, prone, "{land:?}");
        }
    }

    #[test]
    fn native_fear_down_uses_actual_walk_motion_not_movement_order() {
        let native = fear_corpus();
        let row = native["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "human_stationary")
            .unwrap();
        let (mut sim, rules) = fear_fixture(row);
        assert!(
            !sim.infantry_fear_turn(
                1,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default()
            )
            .unwrap()
        );
        assert_native_fear_state(
            &sim.substrate.entities,
            &sim.scenario_rng,
            &sim.main_rng,
            &sim.mapgen_rng,
            row,
        );
    }

    /// WEEDGUY is the retail infantry without an ARTMD image section, so it
    /// keeps the InfantryTypeClass constructor's Crawls (`0x00523788`).
    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_weedguy_keeps_the_constructor_crawls() {
        let Some(rules) = retail_e1_rules() else {
            return;
        };
        assert!(rules.object("WEEDGUY").unwrap().crawls);
    }

    /// Stock E1's Crawls/Fearless/Fraidycat/Ammo/Walk inputs come through
    /// the production retail RULES/ART readers. For these receivers the Up/
    /// Down record count participates only in the zero predicate51D70F;
    /// physical GISequence's positive counts and the native supplied6 both
    /// admit it. Sequence advancement and loader/producer equivalence are
    /// not inferred from these class-receiver comparisons.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn native_retail_e1_fear_inputs_and_receiver_match_ordinary_controls() {
        let Some(rules) = retail_e1_rules() else {
            return;
        };
        let object = rules.object("E1").unwrap();
        assert!(object.crawls);
        assert!(!object.fearless);
        assert!(!object.fraidycat);
        assert_eq!(object.ammo, -1);
        assert_eq!(
            crate::sim::movement::locomotor::LocomotorState::from_object_type(object, 100)
                .active_kind(),
            crate::rules::locomotor_type::LocomotorKind::Walk
        );
        for action in [5, 7] {
            assert!(
                rules
                    .animation_sequence("E1")
                    .unwrap()
                    .infantry_action(action)
                    .unwrap()
                    .frames_per_facing
                    > 0
            );
        }
        let native = fear_corpus();
        let names = [
            "zero_prone",
            "down_threshold49",
            "down_threshold50",
            "down_threshold51",
            "up_threshold51",
            "up_threshold50",
            "up_positive2",
            "up_positive1",
            "up_same_refusal",
            "up_undeploy_refusal",
            "down_undeploy_refusal",
            "human_nav",
            "human_moving",
            "human_stationary",
            "ai_nav_moving",
            "player_control_campaign",
            "player_control_skirmish",
            "human_up_nav_moving",
        ];
        for name in names {
            let row = native["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["input"]["name"] == name)
                .unwrap();
            let (mut sim, _synthetic_rules) = fear_fixture(row);
            assert!(
                !sim.infantry_fear_turn(
                    1,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default()
                )
                .unwrap()
            );
            assert_native_fear_state(
                &sim.substrate.entities,
                &sim.scenario_rng,
                &sim.main_rng,
                &sim.mapgen_rng,
                row,
            );
        }
    }

    #[test]
    fn repeated_hit_adds_by_health_and_clamps() {
        let rules = rules_for("");
        let obj = rules.object("E1").unwrap();
        for (hp, expected) in [(80, 112), (50, 125), (25, 150)] {
            let mut e = infantry(hp);
            e.infantry.as_mut().unwrap().fear_level = 100;
            apply_fear_from_damage(obj, &mut e, 1, true, 0.25, 0.5);
            assert_eq!(e.infantry.unwrap().fear_level, expected);
        }
        let mut e = infantry(25);
        e.infantry.as_mut().unwrap().fear_level = 290;
        apply_fear_from_damage(obj, &mut e, 1, true, 0.25, 0.5);
        assert_eq!(e.infantry.unwrap().fear_level, MAX_FEAR);
    }

    #[test]
    fn fearless_type_and_abilities_block_application() {
        let rules = rules_for("Fearless=yes\n");
        let obj = rules.object("E1").unwrap();
        let mut e = infantry(90);
        apply_fear_from_damage(obj, &mut e, 1, true, 0.25, 0.5);
        apply_panic_force(obj, &mut e);
        assert_eq!(e.infantry.unwrap().fear_level, 0);

        let rules = rules_for("VeteranAbilities=FEARLESS\n");
        let obj = rules.object("E1").unwrap();
        let mut e = infantry(90);
        e.veterancy.set_rank_for_test(100);
        apply_fear_from_damage(obj, &mut e, 1, true, 0.25, 0.5);
        assert_eq!(e.infantry.unwrap().fear_level, 0);

        let rules = rules_for("EliteAbilities=FEARLESS\n");
        let obj = rules.object("E1").unwrap();
        let mut e = infantry(90);
        e.veterancy.set_rank_for_test(200);
        apply_panic_force(obj, &mut e);
        assert_eq!(e.infantry.unwrap().fear_level, 0);
    }

    fn idle_corpus() -> &'static serde_json::Value {
        crate::test_fixture::json("tools/spatial_oracle/anytown_damage/foot_missions.json")
    }

    fn native_rng_state(rng: &crate::sim::rng::SimRng) -> serde_json::Value {
        let state = rng.logical_view();
        serde_json::json!({
            "disabled": state.disabled,
            "index_a": state.index_a,
            "index_b": state.index_b,
            "state": state.words,
        })
    }

    fn retail_e1_rules() -> Option<RuleSet> {
        use crate::rules::native_processing::RulesLayerStack;
        let ini = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini")?;
        let art = crate::rules::retail_ini_fixture::retail_ini("artmd.ini")?;
        let layers = RulesLayerStack::new(ini);
        let mut rules =
            RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        Some(rules)
    }

    /// A frightened computer-owned civilian's idle turn scatters it from no
    /// source (`0x0051CE60..0x0051CE76`, vtable `+0x174` with NullCoord,
    /// forced 1, no-kidding 0): after the idle wait draw, the Scatter draws
    /// and the civilian heads for a nearby cell at once. A human's
    /// civilian takes neither arm.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_frightened_computer_civilian_scatters_on_its_idle_turn() {
        use crate::sim::components::NavTargetRef;
        use crate::sim::movement::infantry_action::DO_READY;
        let Some(rules) = retail_e1_rules() else {
            return;
        };
        assert!(rules.object("CIV1").unwrap().fraidycat);
        let run = |owner: &str| {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x51CE60);
            let civilian = sim
                .spawn_object("CIV1", owner, 10, 10, 0, &rules)
                .expect("CIV1 spawns");
            let frame = sim.session.binary_frame();
            let actor = sim.substrate.entities.get_mut(civilian).unwrap();
            actor
                .mission_leaf
                .set_infantry_doing_verified(DO_READY)
                .unwrap();
            let infantry = actor.infantry.as_mut().unwrap();
            infantry.set_fear_level_for_test(IDLE_PANIC_FEAR + 1);
            // The idle timer is due.
            infantry.idle_action_timer = crate::sim::mission::MissionTimer::armed(frame, 0);
            // The panic arm's own draw is the idle wait.
            let mut replay = sim.scenario_rng.clone();
            let ((), wait) = crate::sim::rng::trace_draws(|| {
                replay.next_range_u32_inclusive(0, IDLE_WAIT_FRACTION_MAX);
            });
            let (admitted, draws) = crate::sim::rng::trace_draws(|| {
                sim.infantry_idle_action(
                    civilian,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap()
            });
            let nav = sim
                .substrate
                .entities
                .get(civilian)
                .unwrap()
                .navigation
                .nav_com();
            // Traced draws carry their call site, so compare the stream words.
            let word =
                |draw: &serde_json::Value| (draw["before_indices"].clone(), draw["value"].clone());
            let scatter_draws =
                (draws.first().map(word) == wait.first().map(word)).then(|| draws.len() - 1);
            (admitted, scatter_draws, nav)
        };
        let (admitted, scatter_draws, nav) = run("Russians");
        assert!(admitted);
        assert!(
            scatter_draws.is_some_and(|draws| draws > 0),
            "the idle wait, then the Scatter's draws: {scatter_draws:?}"
        );
        let Some(NavTargetRef::Cell { rx, ry }) = nav else {
            panic!("no scatter destination: {nav:?}");
        };
        assert!((rx, ry) != (10, 10) && rx.abs_diff(10) <= 1 && ry.abs_diff(10) <= 1);
        assert_eq!(run("Americans").2, None);
    }

    /// `0x0051CF52..0x0051CFCB`: after the second fidget, a human player's man
    /// whose type reads `VoiceComment=` (`0x00524193`) takes one Main
    /// `RandomRanged(0, 2)` and on 0 plays the first comment; a computer's man
    /// draws nothing.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn second_fidget_draws_main_for_a_human_players_voice_comment() {
        use crate::rules::sound_ini::SoundRegistry;
        use crate::sim::movement::infantry_action::DO_READY;
        use crate::sim::rng::SimRng;
        let Some(mut rules) = retail_e1_rules() else {
            return;
        };
        let sounds = SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=Hi\n1=Bye\n"));
        rules
            .bind_type_sound_references(&IniFile::from_str("[E1]\nVoiceComment=Hi,Bye\n"), &sounds);
        assert_eq!(rules.object("E1").unwrap().voice_comment, ["Hi", "Bye"]);
        // A Scenario seed whose idle roll (after the wait draw) is fidget 2.
        let scenario_seed = (0..64)
            .find(|&seed| {
                let mut rng = SimRng::new(seed);
                rng.next_range_u32_inclusive(0, IDLE_WAIT_FRACTION_MAX);
                let roll = rng.next_range_u32_inclusive(0, IDLE_ROLL_MAX);
                idle_action_for_roll(roll) == IdleAction::Fidget2
            })
            .unwrap();
        // The Main cursor before the turn, Main after it, and the comments.
        let run = |owner: &str, arena_seed: u64| {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, arena_seed);
            let man = sim.spawn_object("E1", owner, 10, 10, 0, &rules).unwrap();
            let frame = sim.session.binary_frame();
            let actor = sim.substrate.entities.get_mut(man).unwrap();
            actor
                .mission_leaf
                .set_infantry_doing_verified(DO_READY)
                .unwrap();
            actor.infantry.as_mut().unwrap().idle_action_timer =
                crate::sim::mission::MissionTimer::armed(frame, 0);
            *sim.scenario_rng = SimRng::new(scenario_seed);
            sim.sound_events.clear_for_test();
            let before = sim.main_rng.clone();
            assert!(
                sim.infantry_idle_action(man, &rules, None, &mut Default::default())
                    .unwrap()
            );
            let comments: Vec<String> = sim
                .sound_events
                .iter()
                .filter_map(|event| match event {
                    crate::sim::world::SimSoundEvent::VocAt { sound_id, .. } => {
                        Some(sound_id.name_in(&rules).to_string())
                    }
                    _ => None,
                })
                .collect();
            (before, sim.main_rng.state(), comments)
        };
        // An arena whose Main draw comes out 0, so the comment plays.
        let (mut before, after, comments) = (0..64)
            .map(|arena_seed| run("Americans", arena_seed))
            .find(|(before, ..)| before.clone().next_range_i32_inclusive(0, 2) == 0)
            .unwrap();
        before.next_range_i32_inclusive(0, 2);
        assert_eq!(after, before.state(), "exactly one Main RandomRanged(0, 2)");
        assert_eq!(comments, ["Hi"]);
        let (before, after, comments) = run("Russians", 0);
        assert_eq!(after, before.state(), "no Main draw");
        assert!(comments.is_empty());
    }

    /// Full original51CDB0 + actual75AB30 + original51D6F0 on the physical
    /// E1/GISequence. Native reader66B3EA processes stock AudioVisual .15.
    /// Supplied ready/action/nav/target/timer controls isolate receiver
    /// admission; Guard/AreaGuard/Hunt caller admissions are separate tests.
    /// Compares the observed signed Stage and timer start/duration/rate.
    /// Native stack auxiliary words and unobserved FC/increment are excluded.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn native_e1_idle_receiver_matches_timer_action_facing_and_full_rng() {
        use crate::sim::combat::TargetKind;
        use crate::sim::components::{DriveCoord, NavTargetRef};
        use crate::sim::mission::MissionTimer;
        use crate::sim::movement::locomotor::LocomotorState;
        use crate::sim::rng::{SimRng, trace_draws};
        use crate::sim::world::Simulation;
        use serde_json::{Value, json};

        let Some(rules) = retail_e1_rules() else {
            return;
        };
        let native = idle_corpus();
        let signed = |value: &Value| value.as_i64().unwrap() as i32;
        let mut compared = 0;
        for row in native["retail_idle_rows"].as_array().unwrap() {
            if row["input"]["idle_control"]["entry"] != "idle" {
                continue;
            }
            let input = &row["input"];
            let before = &row["before"];
            let after = &row["after"];
            let name = input["name"].as_str().unwrap();
            let mut sim = Simulation::new();
            sim.session.set_binary_frame_for_test(1);
            // The historical native idle VM retains GameOptions+A8EB60=0
            // through bootstrap, companion and the physical Rules read.
            // Original5FB2E0 maps action-delay3 to5 at this supplied index;
            // an Options constructor/settings load is outside this receipt.
            // Reproduction: foot_missions.md's idle Options input proof.
            sim.session.game_options_mut_for_test().game_speed = 0;
            *sim.scenario_rng = SimRng::new(input["scenario_seed"].as_u64().unwrap());
            assert_eq!(
                native_rng_state(&sim.scenario_rng),
                row["rng_before"]["scenario"],
                "{name} supplied RNG"
            );
            let frequency_bits: String = rules
                .general
                .idle_action_frequency
                .to_le_bytes()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(
                frequency_bits, input["idle_control"]["idle_action_frequency_bits"],
                "{name} production reader"
            );
            let owner = sim.interner.intern("Americans");
            let mut actor = GameEntity::new_at_frame_zero_for_test(
                1,
                (signed(&before["position"][0]) / 256) as u16,
                (signed(&before["position"][1]) / 256) as u16,
                4,
                0,
                owner,
                Health::new(100),
                sim.interner.intern("E1"),
                EntityCategory::Infantry,
                0,
                0,
                false,
            );
            actor.lifecycle.set_in_limbo_for_test(false);
            actor
                .position
                .set_sub_x_for_test(SimFixed::from_num(signed(&before["position"][0]) % 256));
            actor
                .position
                .set_sub_y_for_test(SimFixed::from_num(signed(&before["position"][1]) % 256));
            actor
                .position
                .set_exact_z_leptons_for_test(Some(signed(&before["position"][2])));
            actor.set_on_bridge(before["on_bridge"] != 0);
            let object = rules.object("E1").unwrap();
            let mut loco = LocomotorState::from_object_type(object, 1);
            if before["walk_moving"]["value"].as_u64().unwrap() != 0 {
                // Existing native Move_To producer owns this retained byte;
                // readiness queries it independently of NavCom and animation.
                loco.set_walk_destination(Some(DriveCoord {
                    x: 22400,
                    y: 12544,
                    z: 416,
                }));
            }
            actor.locomotor = Some(loco);
            actor.infantry = Some(InfantryRuntime::new());
            let infantry = actor.infantry.as_mut().unwrap();
            infantry.is_prone = before["prone_6db"] != 0;
            infantry.idle_action_timer = MissionTimer::armed(
                signed(&before["idle_timer"][0]) as u32,
                signed(&before["idle_timer"][2]) as u32,
            );
            let doing = signed(&before["doing"]);
            actor
                .mission_leaf
                .set_infantry_doing_verified(doing)
                .unwrap();
            actor
                .mission_leaf
                .set_foot_firing_sequence(signed(&before["firing"]) as u8);
            let words = &before["sequence_timer_words"];
            actor.install_native_stage_fixture(crate::sim::stage::StageClass::from_native_fixture(
                signed(&before["frame_f8"]),
                0,
                crate::sim::timer::CdTimer::from_raw(signed(&words[0]), signed(&words[2])),
                signed(&words[3]),
                1,
            ));
            actor
                .body_facing
                .snap(signed(&before["primary_facing_words"][0]) as u16, 1);
            if before["target"] != "0x0" {
                actor
                    .attack_target
                    .set_for_test(Some(TargetKind::Entity(2)));
            }
            if before["nav"] != "0x0" {
                actor
                    .navigation
                    .set_nav_com_for_test(Some(NavTargetRef::cell(12, 10)));
            }
            let target_before = actor.attack_target.target();
            let nav_before = actor.navigation.nav_com();
            sim.substrate.entities.insert(actor);
            let (admitted, draws) = trace_draws(|| {
                sim.infantry_idle_action(
                    1,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap()
            });
            assert_eq!(admitted, row["returned_al"] != 0, "{name} return AL");
            let actor = sim.substrate.entities.get(1).unwrap();
            let leaf = actor.mission_leaf.as_infantry().unwrap();
            assert_eq!(leaf.doing(), signed(&after["doing"]), "{name} Doing");
            assert_eq!(
                leaf.firing_sequence_latch(),
                signed(&after["firing"]) as u8,
                "{name} firing"
            );
            assert_eq!(
                actor.infantry.unwrap().is_prone,
                after["prone_6db"] != 0,
                "{name} prone"
            );
            let timer = actor.infantry.unwrap().idle_action_timer;
            assert_eq!(
                json!([timer.start_frame() as i32, timer.duration() as i32]),
                json!([after["idle_timer"][0], after["idle_timer"][2]]),
                "{name} idle timer"
            );
            assert_eq!(
                actor.native_stage().value(),
                signed(&after["frame_f8"]),
                "{name} frame reset/preservation"
            );
            let words = &after["sequence_timer_words"];
            assert_eq!(
                (
                    actor.native_stage().timer().start_frame(),
                    actor.native_stage().timer().duration(),
                    actor.native_stage().rate(),
                ),
                (signed(&words[0]), signed(&words[2]), signed(&words[3])),
                "{name} native action timer and rate"
            );
            assert_eq!(
                actor.body_facing_current(1),
                signed(&after["primary_facing_words"][0]) as u16,
                "{name} facing"
            );
            assert_eq!(
                actor.attack_target.target(),
                target_before,
                "{name} target untouched"
            );
            assert_eq!(
                actor.navigation.nav_com(),
                nav_before,
                "{name} NavCom untouched"
            );
            let native_words: Vec<_> = row["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|event| event["kind"] == "rng_raw")
                .map(|event| event["value"].clone())
                .collect();
            let rust_words: Vec<_> = draws.iter().map(|event| event["value"].clone()).collect();
            assert_eq!(
                rust_words, native_words,
                "{name} raw draw order including rejection"
            );
            assert_eq!(
                native_rng_state(&sim.scenario_rng),
                row["rng_after"]["scenario"],
                "{name} full Scenario state"
            );
            compared += 1;
        }
        assert_eq!(compared, 28, "all appended direct receiver controls");
    }

    /// The original82 E1 AreaGuard row consumed the constructor frequency,
    /// before ReadAudioVisual. Keep that native boundary distinct from true
    /// retail .15; both timer receipts exercise the same arithmetic owner.
    #[test]
    fn native_default_and_retail_idle_wait_use_their_recorded_doubles() {
        let native = idle_corpus();
        let bits = |hex: &str| {
            let bytes: Vec<_> = hex
                .as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
                .collect();
            crate::util::native_x87::NativeF64Bits::from_bits(u64::from_le_bytes(
                bytes.try_into().unwrap(),
            ))
        };
        let wait = |frequency, draw| {
            crate::util::native_random::minutes_timer_frames(frequency, draw).0 as u32
        };
        let original = native["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "E1_area_guard_post")
            .unwrap();
        let retail = native["retail_idle_rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "E1_retail_idle_direct_seed31")
            .unwrap();
        let draw = |row: &serde_json::Value| {
            row["events"]
                .as_array()
                .unwrap()
                .iter()
                .find(|event| event["kind"] == "rng" && event["caller"] == "0x51ce04")
                .unwrap()["result_eax"]
                .as_u64()
                .unwrap() as u32
        };
        let constructor_frequency = native["rules_reader_receipts"]
            ["handler_rules_before_physical"]["idle_action_frequency_bits"]
            .as_str()
            .unwrap();
        assert_eq!(
            wait(bits(constructor_frequency), draw(original)),
            original["after"]["idle_timer"][2].as_u64().unwrap() as u32,
        );
        assert_eq!(
            wait(
                bits(
                    retail["input"]["idle_control"]["idle_action_frequency_bits"]
                        .as_str()
                        .unwrap()
                ),
                draw(retail)
            ),
            retail["after"]["idle_timer"][2].as_u64().unwrap() as u32,
        );
        assert_ne!(
            original["after"]["idle_timer"][2],
            retail["after"]["idle_timer"][2]
        );
    }

    #[test]
    fn prone_speed_rounding_is_exact() {
        assert_eq!(
            apply_prone_speed(SimFixed::from_num(10), true, None),
            SimFixed::from_num(7)
        );
        assert_eq!(
            apply_prone_speed(SimFixed::from_num(11), true, None),
            SimFixed::from_num(8)
        );
        assert_eq!(
            apply_prone_speed(SimFixed::from_num(10), false, None),
            SimFixed::from_num(15)
        );
        assert_eq!(
            apply_prone_speed(SimFixed::from_num(11), false, None),
            SimFixed::from_num(16)
        );
    }

    /// Phobos replaces both retail integer arms with `(int)(speed * ProneSpeed)`,
    /// a double product truncated toward zero. The default 1.5 matches the
    /// retail `speed + speed / 2`, but 0.67 is not `speed - speed / 3`: ten
    /// leptons crawl at 6 here and at 7 there.
    #[test]
    fn phobos_prone_multiplier_truncates_the_double_product() {
        for (speed, multiplier, expected) in [
            (10, 0.67, 6),
            (11, 0.67, 7),
            (10, 1.5, 15),
            (11, 1.5, 16),
            (3, 0.67, 2),
            (3, 2.0, 6),
            (5, 0.5, 2),
            // The retail crawl arm keeps one lepton at 1.
            (1, 0.67, 0),
        ] {
            assert_eq!(
                apply_prone_speed(SimFixed::from_num(speed), true, Some(multiplier)),
                SimFixed::from_num(expected),
                "{speed} x {multiplier}"
            );
        }
        assert_eq!(
            apply_prone_speed(SimFixed::from_num(0), true, Some(0.67)),
            SimFixed::from_num(0)
        );
    }
}
