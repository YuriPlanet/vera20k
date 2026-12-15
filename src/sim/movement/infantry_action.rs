//! `InfantryClass` actions, the DoType at Infantry `+0x6C4` (VERA's Doing,
//! `MissionLeafState::as_infantry`): `Do_Action @ 0x0051D6F0`, the stage tick
//! of `TechnoClass::AI_Update` (`0x006FABC4`), `DoType_Sequencer @
//! 0x00520AE0`, the locomotion action tail of `0x00520F40`, the idle actions of
//! `Assign_Target @ 0x0051B1F0` and of the firing AI's fire-frame refusal, and
//! a shot-down Jumpjet infantryman's fall: `InfantryClass::AI`'s Health reset
//! (`0x0051BC57`), the crash latch's AirDeathStart (`0x0054B02C`) and the
//! impact notice's AirDeathFinish (`0x00522AF7`).
//!
//! Every Infantry draws from its Doing and the single private Techno Stage.
//! Accepted Do_Action restarts that clock; refused requests retain it. Stage
//! advances in the object's Techno visit, followed by Process, readiness,
//! Fear, firing, sequencing and movement actions in its own Logic turn.
//! Presentation never advances this state or decides class completion.
//!
//! Ground-clock and firing evidence: anytown_damage/foot_missions.json,
//! stage_clock_receipt, ground_firing_receipt and ground_emission_receipt.
//! The latter's supplied deck pose retains empty upper occupancy; it proves
//! that controlled miss, not proper bridge-deck Unlimbo or damage admission.
//! Water remap/ordering and native constructor/readers are executed by
//! `tools/spatial_oracle/infantry_water_action.{py,json,meta.json}`: the original
//! 151 controls plus fire/idle/death/raw-action controls and physical GHOST/TANY
//! records. Audio requests are observed at the original disabled gate; wet
//! placement and audible playback remain outside those receiver comparisons.
//!
//! Native execution: `tools/spatial_oracle/jumpjet_infantry_actions.py` runs
//! the four action bodies on a Rocketeer flown by the real Jumpjet locomotor
//! ([`tests`]); `tools/spatial_oracle/jumpjet_infantry_crash.py` runs its kill
//! and fall (`world::jumpjet_infantry_tests`).

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::infantry_sequence::{action_kind, action_record};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::deploy::infantry_deploy_completion;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_path::foot_can_reach_navigation_cell;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::movement::ground_pose::set_object_z;
use crate::sim::movement::walk_path::infantry_stop_driver;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::slave_is_full;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::damage_consequences::DamageCommitReceipt;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::infantry_can_enter;
use crate::sim::world::leave_dead_body;
use crate::sim::world::object_ai_post_movement_promote_one;

pub const DO_READY: i32 = 0;
pub const DO_GUARD: i32 = 1;
pub(crate) const DO_PRONE: i32 = 2;
pub const DO_WALK: i32 = 3;
pub const DO_DOWN: i32 = 5;
pub(crate) const DO_CRAWL: i32 = 6;
pub(crate) const DO_UP: i32 = 7;
pub const DO_IDLE1: i32 = 9;
pub const DO_IDLE2: i32 = 0x0A;
pub(crate) const DO_TREAD: i32 = 0x10;
pub(crate) const DO_SWIM: i32 = 0x11;
/// `WetAttack`, action id 22: the sequence a swimming infantryman plays when
/// he fires.
pub(crate) const DO_WET_ATTACK: i32 = 0x16;
/// YR's secondary weapon sequences, action ids 40 and 41. They are land
/// sequences; a swimmer plays them only while
/// `SecondaryFireSequenceLandOnly` resolves false.
pub const DO_SECONDARY_FIRE: i32 = 0x28;
pub const DO_SECONDARY_PRONE: i32 = 0x29;
/// `InfantryClass::Do_Action @ 0x0051D6F0`: `DO_WALK` remaps to `DO_PANIC`
/// once fear reaches this threshold.
pub(crate) const PANIC_FEAR_THRESHOLD: u16 = 200;
pub const DO_HOVER: i32 = 0x17;
pub const DO_FLY: i32 = 0x18;
pub const DO_FIRE_FLY: i32 = 0x1A;
pub(crate) const DO_DEPLOY: i32 = 0x1B;
pub(crate) const DO_DEPLOYED: i32 = 0x1C;
pub(crate) const DO_DEPLOYED_IDLE: i32 = 0x1E;
pub(crate) const DO_UNDEPLOY: i32 = 0x1F;
pub(crate) const DO_CHEER: i32 = 0x20;
pub(crate) const DO_PARADROP: i32 = 0x21;
pub(crate) const DO_AIR_DEATH_START: i32 = 0x22;
pub(crate) const DO_AIR_DEATH_FALLING: i32 = 0x23;
pub const DO_AIR_DEATH_FINISH: i32 = 0x24;
pub(crate) const DO_PANIC: i32 = 0x25;
pub(crate) const DO_CARRY: i32 = 0x27;
/// Firestorm 2.0's Struggle (its DoType 20), VERA's action record 42.
pub(crate) const DO_STRUGGLE: i32 = crate::rules::infantry_sequence::DO_STRUGGLE;

/// `InfantryClass::Do_Action`'s water remap (`0x0051D7DE..0x0051D83D`), the
/// block Phobos hooks at `0x51D7E0`: only the records listed here change, and
/// native does not recheck the mapped record's count before admission.
///
/// Phobos' `InfantryClass_DoAction_Water` adds `SecondaryFire` /
/// `SecondaryProne` to the `WetAttack` target while
/// `SecondaryFireSequenceLandOnly` resolves true (its default), so a swimming
/// man fires his secondary weapon with the water sequence; `false` keeps
/// Yuri's Revenge's own behaviour of playing the land sequence above water.
/// The same hook's `OnlyUseLandSequences` early-out is a separate residual.
pub(crate) fn remap_water_action(
    requested: i32,
    npatch_fixes: bool,
    secondary_fire_sequence_land_only: bool,
) -> i32 {
    match requested {
        0 | 2 => DO_TREAD,
        // NPatch (NPExt item 69, #2983): the native table leaves Down out of
        // the water remap, so a hero on water lies down. NPatch remaps it to
        // Tread like Walk/Stop.
        DO_DOWN if npatch_fixes => DO_TREAD,
        3 | 6 => DO_SWIM,
        9 => 18,
        10 => 19,
        11 => 20,
        12 => 21,
        4 | 8 => DO_WET_ATTACK,
        DO_SECONDARY_FIRE | DO_SECONDARY_PRONE if secondary_fire_sequence_land_only => {
            DO_WET_ATTACK
        }
        other => other,
    }
}

/// `InfantryClass::IsInDeathSequence @ 0x00522CB0`: Die1..5, WetDie1/2 and the
/// three AirDeath actions. Assign_Target refuses such an infantryman as a
/// target (`0x006FCF2D`), and its AI keeps Health 0 in them (`0x0051BC5E`).
pub fn in_death_sequence(doing: i32) -> bool {
    matches!(doing, 0x0B..=0x0F | 0x14 | 0x15 | 0x22..=0x24)
}

/// Infantry's Doing/Stage owns its pose and completion for every locomotor.
pub(crate) fn doing_owns_sequence(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Infantry
}

/// The native Infantry locomotor-class test, independent of which families
/// have migrated their presentation to Doing/Stage.
pub(crate) fn uses_jumpjet_locomotor(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Infantry
        && entity
            .locomotor
            .as_ref()
            .is_some_and(|locomotor| locomotor.jumpjet_runtime().is_some())
}

/// `Do_Action` 0x0051D6F0 admission after its request remaps: an unchanged
/// action refuses (`0x0051D90B`), and an established action that is not
/// interruptible refuses unless forced (`0x0051D919..0x0051D92E`, the record's
/// byte 0 at `0x007EAF7C`). `-1` always admits.
pub(crate) fn do_action_admits(current: i32, requested: i32, force: bool) -> bool {
    if requested == current {
        return false;
    }
    force || current == -1 || action_record(current).is_some_and(|record| record.interruptible)
}

/// Whether `DoType_Sequencer @ 0x00520AE0` ends `action` in its default arm
/// (`0x00520CE6`) rather than one of its own (the byte table at
/// `0x00520F1C`): Die1..5 leave a body, WetDie and AirDeathFinish UnInit,
/// Deploy, Undeploy, AirDeathStart and Shovel request their next action, and
/// Paradrop does nothing. No action (-1) takes the default arm every frame
/// (`0x00520AEF`).
pub(crate) fn takes_default_arm(action: i32) -> bool {
    !matches!(
        action,
        0x0B..=0x0F | 0x14 | 0x15 | 0x1B | 0x1F | 0x21 | 0x22 | 0x24 | 0x26
    )
}

/// Whether [`Simulation::infantry_sequencer`] ends completed `action` in
/// the default arm: [`takes_default_arm`], but for Firestorm 2.0's
/// Struggle, which ends in its own arm (`0x004D8A92`).
pub(crate) fn sequencer_takes_default_arm(action: i32) -> bool {
    action != DO_STRUGGLE && takes_default_arm(action)
}

pub(crate) fn is_prone(entity: &GameEntity) -> bool {
    entity
        .infantry
        .as_ref()
        .is_some_and(|infantry| infantry.is_prone())
}

fn deploy_action(doing: i32) -> bool {
    (DO_DEPLOY..=DO_DEPLOYED_IDLE).contains(&doing)
}

/// Infantry virtual388 at522C00. Its argument bypasses CanCheer522BC0,
/// not DoAction's interruption gate: both paths call51D6F0(32,0,0).
/// House50C8C0 passes0; SlaveManager6B0BD1 passes1. GetMission5B3040
/// reads the current selector, falling back to the queued selector.
/// Steam gamemd; tools/spatial_oracle/infantry_action_callback
/// --cheer records admission, retained Doing/Stage and RNG boundaries.
pub(crate) fn infantry_cheer(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    bypass_admission: bool,
    rules: &RuleSet,
) {
    let Some((actor, hot)) = substrate.entities.get_with_hot(id) else {
        return;
    };
    let Some(infantry) = actor.mission_leaf.as_infantry() else {
        return; // Other Techno classes' virtual388 is the no-op receiver.
    };
    if !bypass_admission
        && (!matches!(hot.mission().effective().raw(), 5 | 11)
            || !matches!(infantry.doing(), DO_READY | DO_IDLE1 | DO_IDLE2 | DO_CHEER))
    {
        return;
    }
    if let Err(cause) = infantry_do_action(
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
        DO_CHEER,
        false,
        rules,
    ) {
        log::debug!("infantry {id} Cheer: {cause}");
    }
}

/// gamemd.exe InfantryClass::PlayIdleAnim521C60 (Foot virtual520).
/// Argument1 requests Idle2; every other value requests Idle1, with
/// force0/random-stage0. Do_Action owns admission and the retained clock.
/// Unit/Aircraft inherit the empty Foot41C120 receiver. No idle-action
/// timer rearm or VoiceComment selection belongs to this receiver.
pub fn foot_play_idle_animation(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    variant: i32,
    rules: &RuleSet,
) {
    if !substrate
        .entities
        .get(id)
        .is_some_and(|actor| actor.category() == EntityCategory::Infantry)
    {
        return;
    }
    let action = if variant == 1 { DO_IDLE2 } else { DO_IDLE1 };
    let answer = infantry_do_action(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        &mut *rng,
        fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
        teams,
        houses,
        map.zone_grid.as_ref(),
        &map.path_grid,
        &map.resolved_terrain,
        &map.shared_cell_dummy,
        map.overlay_grid.as_ref(),
        ares_firestorm,
        triggers,
        id,
        action,
        false,
        rules,
    );
    if let Err(cause) = answer {
        log::debug!("infantry {id} PlayIdleAnim: {cause}");
    }
}

impl Simulation {
    /// `InfantryClass::Do_Action` 0x0051D6F0 for `requested` with the
    /// caller's `force` and a random-frame argument 0, as the class's own
    /// receivers request it. Answers whether the action was accepted. Out
    /// of line: the applier's
    /// [`CallFollowUp::PendingDeploy`](crate::sim::world::CallFollowUp::PendingDeploy)
    /// arm calls it, whose frame the 2 MB Tag chain test bounds in
    /// unoptimized builds.
    #[inline(never)]
    pub fn infantry_do_action(
        &mut self,
        id: u64,
        requested: i32,
        force: bool,
        rules: &RuleSet,
    ) -> Result<bool, String> {
        infantry_do_action(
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
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            requested,
            force,
            rules,
        )
    }
}

/// `InfantryClass::Do_Action` 0x0051D6F0 for `requested` with the
/// caller's `force` and a random-frame argument 0, as the class's own
/// receivers request it. Answers whether the action was accepted.
pub fn infantry_do_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    requested: i32,
    force: bool,
    rules: &RuleSet,
) -> Result<bool, String> {
    infantry_do_action_from(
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
        requested,
        force,
        false,
        rules,
    )
}

/// `InfantryClass::Do_Action` 0x0051D6F0 with the random-frame argument
/// 1: an accepted action starts at a random stage. Firestorm 2.0's web
/// (`InfantryClass::Take_Damage` `0x004D2465..0x004D2493`) asks Struggle
/// this way.
pub(crate) fn infantry_do_action_random_start(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    requested: i32,
    force: bool,
    rules: &RuleSet,
) -> Result<bool, String> {
    infantry_do_action_from(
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
        requested,
        force,
        true,
        rules,
    )
}

fn infantry_do_action_from(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    requested: i32,
    force: bool,
    random_start: bool,
    rules: &RuleSet,
) -> Result<bool, String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired Do_Action receiver")?;
    let facts = DoActionType::of(&*interner, actor.type_ref(), rules)
        .ok_or("Do_Action requires the Infantry type")?;
    apply_infantry_do_action(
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
        requested,
        force,
        random_start,
        &facts,
        rules,
    )
}

/// Whether `action`'s record in `sequences` has frames: `Do_Action`
/// refuses a request whose count is zero before any state (`0x0051D70F`,
/// Type `+0xE3C`). A type without native records answers from its draw
/// layout. Raw WetDie20/21 and Guard1 have native records though the
/// presentation vocabulary has no SequenceKind for them.
fn sequence_has_frames(
    sequences: Option<&crate::rules::animation_sequence::SequenceSet>,
    action: i32,
) -> bool {
    match sequences.and_then(|set| set.infantry_action(action)) {
        Some(record) => record.frames_per_facing != 0,
        None => action_kind(action)
            .and_then(|kind| sequences.and_then(|set| set.get(&kind)))
            .is_some_and(|sequence| sequence.frame_count != 0),
    }
}

/// Whether the Hover record starts past frame 0, signed (`0x0051D8E0`),
/// which an airborne Ready needs to become Hover.
fn hover_starts_past_zero(
    sequences: Option<&crate::rules::animation_sequence::SequenceSet>,
) -> bool {
    match sequences.and_then(|set| set.infantry_action(DO_HOVER)) {
        Some(record) => record.start_frame > 0,
        None => sequences
            .and_then(|set| set.get(&crate::sim::animation::SequenceKind::Hover))
            .is_some_and(|sequence| sequence.start_frame > 0),
    }
}

/// Whether `Do_Action` ([`apply_infantry_do_action`]), asked for
/// `requested` by force with no random start while the infantryman's fear
/// is `fear`, refuses before it writes or plays anything: the request has
/// no record or no frames (`0x0051D70F`), a falling paradropper keeps
/// Paradrop (`0x0051D722`), Down needs `Crawls=` in YR (`0x0051D77A`,
/// skipped in RA2), or, after the airborne and fear remaps
/// (`0x0051D8BF..0x0051D906`), the action asked for is the one playing
/// (`0x0051D9C7`). `high_flying` answers the
/// airborne test (vtable `+0x54`), asked of every Ready that gets this far.
///
/// `None` when the answer turns on more than the infantryman and his type:
/// an AmphibiousDestroyer's water state is written before any refusal
/// (`0x0051D8B8`), and a slave's Walk becomes Carry when his owner is full
/// (`0x0051D739`).
#[cfg(test)]
pub(crate) fn forced_do_action_refused(
    actor: &GameEntity,
    on_bridge: bool,
    sequences: Option<&crate::rules::animation_sequence::SequenceSet>,
    movement_zone: MovementZone,
    crawls: bool,
    ra2: bool,
    fear: u16,
    high_flying: impl FnOnce() -> bool,
    requested: i32,
) -> Option<bool> {
    if requested == -1
        || action_record(requested).is_none()
        || !sequence_has_frames(sequences, requested)
    {
        return Some(true);
    }
    let current = actor.mission_leaf.as_infantry()?.doing();
    if (current == DO_PARADROP && actor.is_falling_down())
        || (requested == DO_DOWN && !crawls && !ra2)
    {
        return Some(true);
    }
    if (requested == DO_WALK && actor.seldom.slave.owner().is_some())
        || movement_zone == MovementZone::AmphibiousDestroyer
    {
        return None;
    }
    let mut requested = requested;
    // The airborne test before the bridge and the Hover record, as the
    // serial Do_Action asks it of a Ready (gamemd's call at `0x0051D8C3`
    // precedes both): a lookup it stamps sends the man to the serial walk.
    if requested == DO_READY && high_flying() && !on_bridge && hover_starts_past_zero(sequences) {
        requested = DO_HOVER;
    }
    if requested == DO_WALK && fear >= PANIC_FEAR_THRESHOLD {
        requested = DO_PANIC;
    }
    Some(!do_action_admits(current, requested, true))
}

/// Read-only planner for `InfantryClass::Do_Action @ 0x0051D6F0` with
/// `random_start = false` starting from `current` doing and `fear` level.
///
/// Returns:
/// - `Some(None)` if `Do_Action` refuses with zero side effects;
/// - `Some(Some((resolved_doing, rate)))` if `Do_Action` admits purely (only
///   writing `Doing` and restarting the stage clock at 0 with `rate`, with no
///   water-state write, deploy/undeploy sound, `health == 0` Stop_Driver, or
///   prone-byte change);
/// - `None` if the request must defer to the serial `apply_infantry_do_action`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_pure_infantry_do_action(
    actor: &GameEntity,
    health: crate::sim::combat::Health,
    on_bridge: bool,
    current: i32,
    sequences: Option<&crate::rules::animation_sequence::SequenceSet>,
    movement_zone: MovementZone,
    crawls: bool,
    ra2: bool,
    fear: u16,
    game_options: &crate::sim::game_options::GameOptions,
    high_flying: impl FnOnce() -> bool,
    requested: i32,
    force: bool,
) -> Option<Option<(i32, i32)>> {
    if requested == -1 {
        return Some(None);
    }
    action_record(requested)?;
    if !sequence_has_frames(sequences, requested) {
        return Some(None);
    }
    if (current == DO_PARADROP && actor.is_falling_down())
        || (requested == DO_DOWN && !crawls && !ra2)
    {
        return Some(None);
    }
    if (requested == DO_WALK && actor.seldom.slave.owner().is_some())
        || movement_zone == MovementZone::AmphibiousDestroyer
    {
        return None;
    }
    let mut resolved = requested;
    if resolved == DO_READY && high_flying() && !on_bridge && hover_starts_past_zero(sequences) {
        resolved = DO_HOVER;
    }
    if resolved == DO_WALK && fear >= PANIC_FEAR_THRESHOLD {
        resolved = DO_PANIC;
    }
    if !do_action_admits(current, resolved, force) {
        return Some(None);
    }
    if health.current() == 0 || matches!(resolved, DO_DOWN | DO_UP | DO_DEPLOY | DO_UNDEPLOY) {
        return None;
    }
    let mut rate = i32::from(action_record(resolved)?.frame_delay);
    if matches!(resolved, 9 | 10 | 18 | 19 | 23 | 32) {
        rate = game_options.speed_normalize(rate);
    }
    Some(Some((resolved, rate)))
}

/// `InfantryClass::Do_Action` 0x0051D6F0.
///
/// In order:
/// - The requested action's record must have frames (`0x0051D70F`, Type
///   `+0xE3C`).
/// - A falling paradropper keeps its Paradrop (`0x0051D722..0x0051D733`).
/// - A full slave's Walk becomes Carry (`0x0051D739..0x0051D773`),
///   before water, air and fear remaps.
/// - Down needs `Crawls=` (`0x0051D77A..0x0051D78D`) in YR mode; RA2's
///   `Do_Action` (game.exe `0x00504740`) has no such test.
/// - Water remap: an AmphibiousDestroyer type on a Water or Beach cell off
///   a bridge (`0x0051D793..0x0051D8B8`) remaps the raw action. It reads
///   the physical cell even on a bridge, requests a transition sound
///   against the old `+0x6E8`, then stores the new water state before
///   unchanged/noninterruptible admission. The constructor's sentinel2
///   requests no sound on the first transition.
/// - Airborne remap: Ready becomes Hover (`0x0051D8BF..0x0051D8EE`) while
///   high flying (vtable `+0x54`), off a bridge, when the type's Hover
///   record starts past frame 0.
/// - Walk becomes Panic at fear 200 (`0x0051D8F5..0x0051D906`).
/// - Then admission ([`do_action_admits`]), the Doing write
///   (`0x0051D9D2`), at Health exactly 0 the re-entry into Stop_Driver
///   (`0x0051DA96`), and
///   the prone byte: Down lies down, Up and Deploy stand up
///   (`0x0051DAA7..0x0051DAC8`).
///
/// Every accepted action restarts the shared native stage and timer.
/// With `random_start` (the third argument) the stage starts at a
/// Scenario draw in `0..count` of the action's record (`0x0051DA4A..
/// 0x0051DA84`, at least one frame); otherwise at 0. Only Firestorm's
/// web passes it; gamemd's own callers that VERA ports pass 0.
/// Residual: Firestorm 2.0's Do_Action draws this from the generator at
/// `0x0074BE20` (`0x004D6643..0x004D6673`), not Scenario; this one port
/// keeps gamemd's Scenario draw.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_infantry_do_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    requested: i32,
    force: bool,
    random_start: bool,
    facts: &DoActionType,
    rules: &RuleSet,
) -> Result<bool, String> {
    //51D701: -1 returns before the type record or water-state reads.
    if requested == -1 {
        return Ok(false);
    }
    if action_record(requested).is_none() {
        return Err(format!(
            "Do_Action request {requested} has no native action record"
        ));
    }
    let sequences = rules.animation_sequence_by_handle(facts.handle);
    // The type's native records (Type `+0xE3C`), signed as the reader
    // stores them; a type without them answers from its draw layout.
    let record = |action: i32| sequences.and_then(|set| set.infantry_action(action));
    //0x51D70F: a zero requested-sequence count refuses before any state.
    if !sequence_has_frames(sequences, requested) {
        return Ok(false);
    }
    let (actor, status) = substrate
        .entities
        .get_with_status(id)
        .ok_or("retired Do_Action receiver")?;
    let current = actor
        .mission_leaf
        .as_infantry()
        .ok_or("Do_Action requires Infantry Doing")?
        .doing();
    let on_bridge = status.on_bridge();
    if current == DO_PARADROP && actor.is_falling_down() {
        return Ok(false);
    }
    // YR added the `Crawls=` gate at 0x0051D77A, which refuses Down for
    // dogs and Flak Troopers. RA2's InfantryClass::Do_Action (game.exe
    // 0x00504740) has no such gate: they still lie down and get the
    // no-Crawls 1.5x prone speed (YR 0x00521DBC, game.exe 0x005089BC).
    if requested == DO_DOWN && !facts.crawls && !rules.ra2() {
        return Ok(false);
    }
    // Steam gamemd51D739..51D773: SlaveOwner, nonzero Storage and
    //Tiberium_Load exactly1 remap Walk before the later water/fear arms.
    //The original requested sequence was checked above; do not recheck
    //Carry's count after remapping.
    let mut requested = if requested == DO_WALK
        && actor.seldom.slave.owner().is_some()
        && slave_is_full(substrate, &*interner, id, rules)
    {
        DO_CARRY
    } else {
        requested
    };
    if facts.movement_zone == MovementZone::AmphibiousDestroyer {
        //51D7B0: virtual+1B8 is Abstract41BEA0, signed physical XYZ/256
        // packed to two WORDs. Map5657A0 retains one canonical Cell,
        // including Dummy land/type and stamping on an off-map lookup.
        let physical = super::ground_pose::position_world_coord(&actor.position);
        let packed = ((physical.x / 256) as i16, (physical.y / 256) as i16);
        let land = if let Some(terrain) = resolved_terrain.as_ref() {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            cells.land_type(cells.lookup(packed))
        } else {
            let dummy = effective_shared_cell_dummy(resolved_terrain.as_ref(), shared_cell_dummy);
            dummy.stamp_coord(i32::from(packed.0), i32::from(packed.1));
            dummy.land_type()
        };
        let on_land = !matches!(land, 2 | 6) || on_bridge;
        if !on_land {
            let land_only =
                rules.secondary_fire_sequence_land_only_for(rules.object_by_handle(facts.handle));
            requested = remap_water_action(requested, rules.npatch_fixes(), land_only);
        }
        let old_water_state = actor.mission_leaf.as_infantry().unwrap().water_state();
        let object = rules.object_by_handle(facts.handle);
        let sound_id = match (old_water_state, on_land) {
            (0, true) => object.leave_water_sound.as_ref(),
            (1, false) => object.enter_water_sound.as_ref(),
            _ => None,
        };
        if let Some(sound_id) = sound_id {
            //51D842..51D8B3: PlayAt7509E0 uses Location and context0.
            // Queue the original request before the6E8 store/admission;
            // the app's audio gate and playback own audible output.
            sounds.emit(crate::sim::world::SimSoundEvent::voc_at_location(
                rules.sound_name(sound_id),
                actor,
                substrate.entities.on_bridge(id),
                resolved_terrain.as_ref(),
            ));
        }
        //51D8B8 precedes both unchanged and interruptibility refusals.
        // Every other MovementZone retains its constructor/load state.
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .mission_leaf
            .set_infantry_water_state(on_land);
    }
    let (actor, status) = substrate
        .entities
        .get_with_status(id)
        .ok_or("retired Do_Action receiver")?;
    let hover_frames = hover_starts_past_zero(sequences);
    if requested == DO_READY
        && crate::sim::movement::air_movement::is_high_flying(
            actor,
            status,
            resolved_terrain.as_ref(),
            Some((rules, &*interner)),
        )
        && !on_bridge
        && hover_frames
    {
        requested = DO_HOVER;
    }
    let fear = actor
        .infantry
        .as_ref()
        .map_or(0, |infantry| infantry.fear_level());
    if requested == DO_WALK && fear >= PANIC_FEAR_THRESHOLD {
        requested = DO_PANIC;
    }
    if !do_action_admits(current, requested, force) {
        return Ok(false);
    }
    //51D9CF..51DA44: rate is the original action-table byte, with
    // SpeedNormalize only for these six actions. Capture it at restart;
    // a later speed change does not retime the retained countdown.
    let mut rate = i32::from(
        action_record(requested)
            .ok_or("Do_Action has no native action record")?
            .frame_delay,
    );
    if matches!(requested, 9 | 10 | 18 | 19 | 23 | 32) {
        rate = session.game_options().speed_normalize(rate);
    }
    //51D939/51D981: the admitted Deploy/Undeploy sound observes the
    // previous Doing and Stage. Refused actions do not emit this cue.
    // Sim-scale deviation: 51D94F..51D9CA submits PlayAt before the
    // Doing store. The cue carries its sound and location, so it waits
    // in the frame's sound facts for the next synchronous delivery or the
    // frame tail, behind the same facts and ahead of the same later ones:
    // the same sound plays at the same place in the same order.
    // RESIDUAL: playback decides at delivery whether the local player hears
    // it (that cell's shroud); a reveal or gap generator that changes the
    // cell later in the same frame decides it the other way.
    Simulation::emit_deploy_action_sound(
        &mut *interner,
        &*substrate,
        resolved_terrain.as_ref(),
        &mut *sounds,
        id,
        requested,
        rules,
    )?;
    //51DA4A..51DA84: the random first stage reads the stored action's
    // signed count (Type+0xE3C record +4), at least 1, and draws once
    // from Scenario+0x218 (no draw for a single frame).
    let first_stage = if random_start {
        let count = match record(requested) {
            Some(record) => record.frames_per_facing,
            None => action_kind(requested)
                .and_then(|kind| sequences.and_then(|set| set.get(&kind)))
                .map_or(0, |sequence| i32::from(sequence.frame_count)),
        };
        rng.next_range_i32_inclusive(0, count.max(1) - 1)
    } else {
        0
    };
    let (actor, mut hot) = substrate
        .entities
        .hot_slot_mut(id)
        .ok_or("retired Do_Action receiver")?;
    actor
        .mission_leaf
        .set_infantry_doing_verified(requested)
        .map_err(|error| format!("Do_Action wrote an invalid Doing: {error:?}"))?;
    //51D9D2..51DA44: every accepted class action writes Doing and
    // restarts its stage. The sequencer and draw share this exact state.
    hot.stage_mut()
        .restart(first_stage, session.binary_frame() as i32, rate);
    // `0x0051DA96..0x0051DAA1`: an accepted action at Health exactly 0
    // re-enters Stop_Driver, whose own Do_Action finds the action it
    // just wrote. The Can_Enter_Cell it runs reads no overlay here.
    let health_zero = hot.health().current() == 0;
    if health_zero
        && let Err(cause) = infantry_stop_driver(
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
            rules,
        )
    {
        log::debug!("infantry {id} Do_Action Stop_Driver: {cause}");
    }
    let Some(actor) = substrate.entities.get_mut(id) else {
        return Ok(true);
    };
    if let Some(infantry) = actor.infantry.as_mut() {
        match requested {
            DO_DOWN => infantry.lie_down(),
            DO_UP | DO_DEPLOY => infantry.stand_up(),
            _ => {}
        }
    }
    Ok(true)
}

impl Simulation {
    /// What `InfantryClass::AI` does with an infantryman's action after its
    /// `Process`: the first Doing=-1 dispatch also reaches this owner for an
    /// ordinary walker, so construction/Unlimbo keeps the native -1 and the
    /// first stationary AI selects Ready through the actual default arm.
    /// Firing (`0x0051BF59`) precedes the sequencer (`0x0051BF6A`) and
    /// locomotion actions (`0x0051BF7B`). Returns the committed fire receipt,
    /// including the frame notifications of synchronous nested death weapons.
    pub(crate) fn infantry_action_turn(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<DamageCommitReceipt, String> {
        let Some((slot, actor)) = self.substrate.entities.get_in_hot_slot(id) else {
            return Ok(DamageCommitReceipt::default());
        };
        // Original51BCA4/51BCAC and51BF5E/51BF66 test Object+90, not
        // Health or the presentation death flag. Retained death sequences
        // still reach Fear -> Fire -> Sequencer until actual UnInit.
        if actor.category() != EntityCategory::Infantry
            || !self.substrate.entities.status_at(slot).is_object_alive()
        {
            return Ok(DamageCommitReceipt::default());
        }
        //51BDE7..51BE3E precedes the second Ready/Commence and Fear. A
        // rate-zero clock cancels+68D, then unforced Deployed/Ready. Prone
        // is deliberately absent from this caller's action ladder.
        if actor.mission_leaf.foot_firing_sequence_latch() != 0
            && self.substrate.entities.stage_at(slot).rate() == 0
        {
            let requested = if actor.infantry_deploy_doing() {
                DO_DEPLOYED
            } else {
                DO_READY
            };
            self.substrate
                .entities
                .get_mut(id)
                .expect("retained action receiver")
                .mission_leaf
                .set_foot_firing_sequence(0);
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
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.trigger_runtime,
                id,
                requested,
                false,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            answer?;
        }
        // InfantryClass::AI @0x0051BAB0, retail gamemd.exe instructions:
        //51BE3E..51BE52 latches Team+82 from the retained playfield byte+3D5.
        // A fresh bounds query would discard ordinary movement's hysteresis.
        // A team that holds the latch already is only read (`util::forked`).
        if self.substrate.entities.in_playfield(id)
            && self.team_script_vm.member_team_leaving_map(id) == Some(false)
        {
            self.team_script_vm.mark_member_team_leaving_map(id);
        }
        // Not ported: 51BE59..51BEBE removes a teamless infantryman on Guard
        // whose Location fails MapClass::CoordinatesLegal 568350 (vt+0x3A0,
        // then UnInit, returning before the thief capture). UNREACHABLE: the
        // test is the map Size diamond that every cell lies in, as for the
        // Unit's Guard map exit (movement/per_cell.rs), and an infantryman
        // running AI always stands or flies over a map cell.
        // InfantryClass::AI51BEC0 calls TryThiefVehicleCapture5202F0 before
        // the second Ready/Commence. Success returns before Fear/Fire/Doing.
        let capture = self.infantry_try_thief_capture(id, rules, registry, effects)?;
        if capture.consumed {
            let mut receipt = DamageCommitReceipt::default();
            receipt.bridge_state_changed = capture.bridge_state_changed;
            return Ok(receipt);
        }
        object_ai_post_movement_promote_one(
            &mut self.substrate,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        );
        //51BF0B is after Process and the second Ready/Commence, including a
        // retained death sequence. Shared DoAction decides stance refusal.
        let bridge_changed = self.infantry_fear_turn(id, rules, registry, effects)?;
        //51BF59 owns all Infantry firing; its new Bullet/Anim objects join
        // the current dynamic Logic suffix before the next actor visit.
        let mut receipt = self.commit_fire_visit(
            crate::sim::combat::world_fire::FireVisit::InfantryTarget(id),
            rules,
            registry,
            effects,
        );
        receipt.bridge_state_changed |= bridge_changed || capture.bridge_state_changed;
        if !self.substrate.entities.is_object_alive(id) {
            return Ok(receipt);
        }
        if self.infantry_sequencer(id, rules, effects) {
            return Ok(receipt);
        }
        self.infantry_movement_actions(id, rules, registry, effects);
        Ok(receipt)
    }

    /// `InfantryClass::DoType_Sequencer @ 0x00520AE0` for an infantryman
    /// whose Doing owns its sequence. With no action (-1) it takes the
    /// default arm every frame (`0x00520AEF`); otherwise once the stage
    /// reaches the action's frame count (`0x00520B09`), it dispatches through
    /// the byte table at `0x00520F1C`:
    /// - the default arm ([`infantry_default_action`]), after the
    ///   completed action's facing hint (`0x00520CEB..0x00520D16`), refused
    ///   while the action it asks for is the one playing, so a held Hover's
    ///   stage keeps growing and its draw wraps;
    /// - AirDeathStart forces AirDeathFalling (`0x00520BB9`);
    /// - WetDie and AirDeathFinish UnInit the infantryman (`0x00520CB8`);
    ///   AirDeathFinish leaves no body (`DeadBodies=` is Die1..5's, `0x00520BC6`).
    ///
    /// Die1..5, Deploy, Undeploy, Paradrop and Shovel use their own class
    /// completion receivers. Answers true when it UnInit the infantryman.
    pub(crate) fn infantry_sequencer(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some((slot, actor)) = self.substrate.entities.get_in_hot_slot(id) else {
            return false;
        };
        let Some(doing) = actor.mission_leaf.as_infantry().map(|leaf| leaf.doing()) else {
            return false;
        };
        let actor_type = actor.type_ref();
        let complete = if doing != -1 {
            let stage = self.substrate.entities.stage_at(slot).value();
            let sequences = self.interner.animation_sequence_in_category(
                actor.type_ref(),
                crate::rules::object_type::ObjectCategory::Infantry,
                rules,
            );
            let count = match sequences.and_then(|set| set.infantry_action(doing)) {
                Some(record) => record.frames_per_facing,
                None => action_kind(doing)
                    .and_then(|kind| sequences.and_then(|set| set.get(&kind)))
                    .map_or(0, |def| i32::from(def.frame_count)),
            };
            stage >= count
        } else {
            true
        };
        // Firestorm 2.0 `InfantryClass::Doing_AI` 0x004D8A20: at the end of
        // its sequence (or with no action), a webbed man holds whatever he
        // does except a death (`0x004D8B3D..0x004D8B5E`), and his Struggle
        // keeps looping while the web runs (`0x004D8A6B..0x004D8A8C`). Only a
        // Webby warhead starts the timer.
        let webbed = actor.is_webbed(self.session.binary_frame() as i32);
        let complete = complete && !(webbed && !in_death_sequence(doing));
        let uninitialized = if complete {
            match doing {
                DO_STRUGGLE => {
                    // `0x004D8A92`: the web is over; the man ends it lying in
                    // the Prone sequence. The prone byte is not written.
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
                        &*self.team_script_vm,
                        &self.houses,
                        self.map.zone_grid.as_ref(),
                        &self.map.path_grid,
                        &self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        self.map.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        &self.trigger_runtime,
                        id,
                        DO_PRONE,
                        true,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    if let Err(cause) = answer {
                        log::debug!("infantry {id} Struggle completion: {cause}");
                    }
                    false
                }
                DO_AIR_DEATH_START => {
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
                        &*self.team_script_vm,
                        &self.houses,
                        self.map.zone_grid.as_ref(),
                        &self.map.path_grid,
                        &self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        self.map.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        &self.trigger_runtime,
                        id,
                        DO_AIR_DEATH_FALLING,
                        true,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    if let Err(cause) = answer {
                        log::debug!("infantry {id} AirDeathFalling: {cause}");
                    }
                    false
                }
                0x14 | 0x15 | DO_AIR_DEATH_FINISH => {
                    // UnInit owns Limbo and eventual Foot sound release.
                    self.uninit_with_context(
                        id,
                        crate::sim::world::UninitContext::new(rules).with_effects(effects),
                    );
                    true
                }
                action if takes_default_arm(action) => {
                    // `0x00520CE6..0x00520D16`: a completed action (not -1) turns
                    // the body to its record's facing hint first.
                    if let Some(facing) = self
                        .interner
                        .animation_sequence_in_category(
                            actor_type,
                            crate::rules::object_type::ObjectCategory::Infantry,
                            rules,
                        )
                        .and_then(|set| set.infantry_action(action))
                        .and_then(|record| {
                            crate::rules::infantry_sequence::completion_facing(record.facing_hint)
                        })
                        && let Some(body_facing) = self.substrate.entities.body_facing_mut(id)
                    {
                        crate::sim::animation::snap_completion_facing(
                            body_facing,
                            facing,
                            self.session.binary_frame(),
                        );
                    }
                    infantry_default_action(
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
                        &*self.team_script_vm,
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
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    false
                }
                DO_DEPLOY | 31 => {
                    let completion = infantry_deploy_completion(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &mut self.substrate,
                        &mut self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &self.object_placement_scope,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &*self.team_script_vm,
                        &self.houses,
                        &self.map,
                        &self.ares_firestorm,
                        &self.trigger_runtime,
                        id,
                        doing,
                        rules,
                    );
                    // Wasm module `Deployed` (1 deployed, 0 undeployed).
                    if let Ok(deployed) = completion {
                        let event = ModuleEvent::deployed(id, None, deployed);
                        self.raise_module_event(rules, effects, event);
                    }
                    self.apply_call_follow_ups(rules, effects);
                    if let Err(cause) = completion {
                        log::debug!("infantry {id} deployment completion: {cause}");
                    }
                    false
                }
                11..=15 => {
                    leave_dead_body(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.houses,
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        id,
                        rules,
                    );
                    self.uninit_with_context(
                        id,
                        crate::sim::world::UninitContext::new(rules).with_effects(effects),
                    );
                    true
                }
                38 => {
                    // `0x00520B61..0x00520B84`: Get_Mission (vt+0x184,
                    // `0x005B3040`, current or else queued) == Harvest asks
                    // a forced Shovel; anything else takes the forced Ready
                    // at `0x00520E42`.
                    let requested = if self.substrate.entities.mission(id).is_some_and(|mission| {
                        mission.effective().known()
                            == Some(crate::sim::mission::MissionType::Harvest)
                    }) {
                        38
                    } else {
                        DO_READY
                    };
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
                        &*self.team_script_vm,
                        &self.houses,
                        self.map.zone_grid.as_ref(),
                        &self.map.path_grid,
                        &self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        self.map.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        &self.trigger_runtime,
                        id,
                        requested,
                        true,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    if let Err(cause) = answer {
                        log::debug!("infantry {id} Shovel completion: {cause}");
                    }
                    false
                }
                _ => false,
            }
        } else {
            false
        };
        //520E52: the landing tail runs even below the sequence's count.
        if self.substrate.entities.get(id).is_some_and(|actor| {
            actor
                .mission_leaf
                .as_infantry()
                .is_some_and(|leaf| leaf.doing() == DO_PARADROP)
                && !actor.is_falling_down()
        }) {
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
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.trigger_runtime,
                id,
                DO_READY,
                true,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            if let Err(cause) = answer {
                log::debug!("infantry {id} Paradrop completion: {cause}");
            }
        }
        infantry_sequence_sounds(
            &self.substrate.entities,
            &self.interner,
            &mut self.sound_events,
            self.map.resolved_terrain.as_ref(),
            id,
            rules,
        );
        // Health zero is a retained death sequence, not UnInit. Keep its
        // native count boundary distinct from ordinary AI eligibility.
        uninitialized || !self.substrate.entities.is_object_alive(id)
    }
}

/// The sequencer's sound tail (`0x00520E75..0x00520EF2`), after any
/// completion action: each sound of the current Doing's record plays
/// through PlayAt (`0x007509E0`, Location `+0x9C`, context 0) when this
/// frame's stage step passed (`+0xFC`) and the stage modulo the record's
/// count (at least 1) is its frame. It runs after UnInit too while the
/// infantryman's state remains.
fn infantry_sequence_sounds(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    sound_events: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some((slot, actor)) = entities.get_in_hot_slot(id) else {
        return;
    };
    let Some(doing) = actor.mission_leaf.as_infantry().map(|leaf| leaf.doing()) else {
        return;
    };
    let stage = entities.stage_at(slot);
    if doing == -1 || !stage.changed() {
        return;
    }
    let Some(object) = interner.object_type_in_category(
        actor.type_ref(),
        crate::rules::object_type::ObjectCategory::Infantry,
        rules,
    ) else {
        return;
    };
    let mut sounds = object.sequence_sounds(doing).peekable();
    if sounds.peek().is_none() {
        return;
    }
    let count = interner
        .animation_sequence_in_category(
            actor.type_ref(),
            crate::rules::object_type::ObjectCategory::Infantry,
            rules,
        )
        .and_then(|set| set.infantry_action(doing))
        .map_or(0, |record| record.frames_per_facing);
    let frame = stage.value() % count.max(1);
    let on_bridge = entities.status_at(slot).on_bridge();
    for sound in sounds.filter(|sound| sound.frame == frame) {
        sound_events.emit(crate::sim::world::SimSoundEvent::voc_at_location(
            rules.sound_name(&sound.sound_id),
            actor,
            on_bridge,
            terrain,
        ));
    }
}

/// The Infantry `INoticeSink` answer to the Jumpjet crash impact
/// (`0x00522A60` -> `0x00522AF7..0x00522BA1`, notice `0x117C`), for a
/// `Crashable=` type: settle onto the bridge deck or ground, then force
/// AirDeathFinish (`0x00522B9B`). The infantryman stays until the sequencer
/// UnInits it after playing AirDeathFinish.
pub(crate) fn infantry_crash_impact(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(actor) = substrate.entities.get(id) else {
        return;
    };
    let crashable = interner
        .object_type_in_category(
            actor.type_ref(),
            crate::rules::object_type::ObjectCategory::Infantry,
            rules,
        )
        .is_some_and(|object| object.crashable);
    if !crashable {
        return;
    }
    // GetCoords (`0x00522B24`), its truncated cell (`0x00522B29..0x00522B4F`)
    // and that cell's flags through Map[cell] (`0x00522B62`).
    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(actor);
    let (high_bridge, deck_z) = map
        .resolved_terrain
        .as_ref()
        .map_or((false, None), |terrain| {
            let cell = terrain.native_cell_identity((
                crate::util::lepton::lepton_to_cell_packed(x),
                crate::util::lepton::lepton_to_cell_packed(y),
            ));
            (
                terrain.native_cell_flags(cell) & 0x100 != 0,
                super::ground_pose::corrected_deck_z(terrain, cell),
            )
        });
    if let Some(z) = deck_z {
        // SetHeight at 0x00522B7D uses a relative lift. A fixed deck is
        // absolute and an ordinary crash may still have OnBridge clear.
        set_object_z(
            playfield_bounds,
            object_placement_scope_depth,
            &mut *substrate,
            &*interner,
            session,
            fog,
            &mut *lifecycle_test_events,
            &mut *houses,
            &mut map.zone_grid,
            &mut map.path_grid,
            &map.structure_navigation_cells,
            &mut map.resolved_terrain,
            &mut map.overlay_grid,
            &mut *power_states,
            triggers,
            id,
            z,
            rules,
            Some(rules.overlay_registry()),
        );
    } else {
        let height = if high_bridge {
            crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS
        } else {
            0
        };
        set_object_height(
            playfield_bounds,
            object_placement_scope_depth,
            &mut *substrate,
            &*interner,
            building_upgrade_art_names,
            session,
            fog,
            &mut *lifecycle_test_events,
            &mut *houses,
            &mut map.zone_grid,
            &mut map.path_grid,
            &mut map.structure_navigation_cells,
            &mut map.resolved_terrain,
            map.bridge_state.as_ref(),
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            &mut *power_states,
            triggers,
            id,
            height,
            rules,
            effects,
        );
    }
    let answer = infantry_do_action(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        &mut *rng,
        fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
        teams,
        &*houses,
        map.zone_grid.as_ref(),
        &map.path_grid,
        &map.resolved_terrain,
        &map.shared_cell_dummy,
        map.overlay_grid.as_ref(),
        ares_firestorm,
        triggers,
        id,
        DO_AIR_DEATH_FINISH,
        true,
        rules,
    );
    if let Err(cause) = answer {
        log::debug!("infantry {id} AirDeathFinish: {cause}");
    }
}

/// `InfantryClass::Movement_Actions`' recovery (`0x00520FAF..0x00521144`),
/// after the stopped Move prefix. An infantryman whose NavCom (`+0x5A4`)
/// lies in a zone he cannot reach drops it with Assign_Destination(NULL,
/// 1) (vt+0x480). The NavCom's cell comes from its vt+0x4C coordinate for
/// him. The test is `MapClass::Can_Reach_Zone @ 0x0056D100` from his
/// navigation cell ([`Self::foot_can_reach_navigation_cell`]).
///
/// He keeps the NavCom when:
/// - his failed-path byte (`+0x6DC`) is set and his Can_Enter_Cell
///   (`0x0051BF90`) answers 7 for the cell of his navigation coordinate
///   (vt+0x1C4 `0x005F6A10`), with no direction, level or source cell;
/// - his locomotor is moving (ILocomotion `+0x10`);
/// - he is tethered (`+0x418`);
/// - he is outside the playfield (`+0x3D5`);
/// - his type has `Infiltrate=` (`+0xEBE`);
/// - his Get_Mission is Enter.
///
/// The arm reads in that order and draws no RNG. The setter is its last
/// act: left for the caller ([`crate::sim::world::CallFollowUp::NullDestination`]),
/// which makes it when its call returns.
fn infantry_drop_unreachable_nav_com(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let Some(actor) = entities.get(id) else {
        return Ok(());
    };
    let Some(nav_com) = actor.navigation.nav_com() else {
        return Ok(());
    };
    let destination = super::navcom::nav_target_coordinate(
        nav_com,
        Some(id),
        entities,
        voxel_anims,
        terrain_objects,
        resolved_terrain,
        Some((rules, interner)),
    )?;
    if blocked_entry_keeps_nav_com(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain,
        overlays,
        ares_firestorm,
        id,
        rules,
    )? {
        return Ok(());
    }
    let (actor, status) = entities
        .get_with_status(id)
        .ok_or("the recovery's infantryman disappeared")?;
    if super::motion_query::is_moving(actor) != Some(false)
        || actor.seldom.tether.partner().is_some()
        || !status.in_playfield()
        || foot_can_reach_navigation_cell(
            playfield_bounds,
            playfield_size_height,
            entities,
            interner,
            session,
            teams,
            zone_grid,
            resolved_terrain,
            id,
            destination,
            rules,
        )?
    {
        return Ok(());
    }
    let (actor, hot) = entities
        .get_with_hot(id)
        .ok_or("the recovery's infantryman disappeared")?;
    if interner
        .object_type_in_category(
            actor.type_ref(),
            crate::rules::object_type::ObjectCategory::Infantry,
            rules,
        )
        .is_some_and(|object| object.infiltrate)
        || hot.mission().effective().known() == Some(crate::sim::mission::MissionType::Enter)
    {
        return Ok(());
    }
    call_follow_ups.null_destination(id);
    Ok(())
}

/// The recovery's first keep ([`infantry_drop_unreachable_nav_com`]): `id`'s
/// failed-path byte (`+0x6DC`) is set and his Can_Enter_Cell (`0x0051BF90`)
/// answers 7 for the cell of his navigation coordinate (vt+0x1C4
/// `0x005F6A10`), with no direction, level or source cell. False with the
/// byte clear, without asking. It writes nothing but the Dummy, which its
/// cell lookups stamp off the map (the cell south-east of his, at the map's
/// edge). Phase 3's planner (`combat::parallel_fire`) asks it first too, as
/// the recovery does, so such a stamp leaves the man to the serial walk.
pub(crate) fn blocked_entry_keeps_nav_com(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    rules: &RuleSet,
) -> Result<bool, String> {
    if !entities
        .get(id)
        .and_then(|actor| actor.infantry.as_ref())
        .is_some_and(|infantry| infantry.cell_entry_blocked())
    {
        return Ok(false);
    }
    let terrain = resolved_terrain.ok_or("the recovery requires map cells")?;
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let here =
        super::foot_path::coord_cell(foot_navigation_coordinate(entities, resolved_terrain, id)?);
    let answer = infantry_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain,
        overlays,
        ares_firestorm,
        id,
        cells.lookup(here),
        super::infantry_entry::InfantryEntryArgs {
            direction: -1,
            height: -1,
            previous_cell: None,
        },
        rules,
    )?;
    Ok(answer == super::infantry_entry::InfantryEntryClass::Impassable7)
}

impl Simulation {
    /// The locomotion action tail of `0x00520F40` (`0x00521144..0x0052130F`),
    /// which `InfantryClass::AI` runs after the sequencer (`0x0051BF7B`), for
    /// an infantryman whose Doing owns its sequence.
    ///
    /// While the locomotor's `Is_Really_Moving_Now` (vtable `+0xA8`, called at
    /// `0x00521161`, [`super::motion_query::is_really_moving_now`]) holds:
    /// Walk's class byte +0x36, else the base body (`0x004B4C50`) asking
    /// `Is_Moving_Now`, so a Jumpjet outside States 0 and 2 (`0x0054D0D0`):
    /// - A `JumpJet=` type flown by the Jumpjet locomotor (its class id against
    ///   `0x007E9AC0`) flies (Fly, 0x18) above a speed fraction of 0.8 and
    ///   hovers (Hover, 0x17) at or below it. The firing latch (`+0x68D`) holds
    ///   the fire action instead.
    /// - Otherwise it crawls when prone, else walks.
    ///
    /// Otherwise Walk, Fly and Hover return to Ready (Hover again while high
    /// flying), Crawl to Prone and Swim to Tread.
    ///
    /// The raw shared `+0x68D` is raised by firing, then cleared by discharge,
    /// refusal, class target change or the rate-zero clock arm. Its readers
    /// observe the same byte; no pending-shot cache mirrors its lifetime.
    ///
    /// The stopped Move prefix520F40..520FAF reuses the class destination
    /// and idle owners. Its NavNULL arm consumes the archived factory rally
    /// after Walk has released the barracks contact. The unreachable-NavCom
    /// recovery follows it ([`Self::infantry_drop_unreachable_nav_com`]).
    ///
    /// Nothing here tests Health: a corpse reaches the tail, and Do_Action
    /// refuses its unforced requests for the death action
    /// (`0x0051D90B..0x0051D934`).
    ///
    /// Original comparison: the 20 consumer rows of
    /// `tools/spatial_oracle/infantry_movement_action.json`.
    pub(crate) fn infantry_movement_actions(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let stopped_move = self
            .substrate
            .entities
            .get_with_hot(id)
            .is_some_and(|(actor, hot)| {
                actor.category() == EntityCategory::Infantry
                    && hot.mission().effective().known()
                        == Some(crate::sim::mission::MissionType::Move)
                    && super::motion_query::is_moving(actor) == Some(false)
            });
        if stopped_move {
            let destination = self
                .substrate
                .entities
                .get(id)
                .and_then(|actor| actor.navigation.nav_com());
            if let Some(destination) = destination {
                if let Err(cause) =
                    self.assign_infantry_destination(id, destination, rules, registry, effects)
                {
                    log::debug!("Infantry {id} stopped Move destination: {cause}");
                }
                if let Some(actor) = self.substrate.entities.get_mut(id) {
                    actor
                        .foot_speed
                        .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
                }
            } else {
                self.infantry_enter_idle_mode(id, rules, registry, effects);
            }
        }
        if let Err(cause) = infantry_drop_unreachable_nav_com(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            rules,
        ) {
            log::debug!("Infantry {id} unreachable NavCom recovery: {cause}");
        }
        self.apply_call_follow_ups(rules, effects);
        let Some(actor) = self.substrate.entities.get(id) else {
            return;
        };
        if !doing_owns_sequence(actor) {
            return;
        }
        let Some(doing) = actor.mission_leaf.as_infantry().map(|leaf| leaf.doing()) else {
            return;
        };
        let moving_now = super::motion_query::is_really_moving_now(
            actor,
            self.substrate.entities.body_facing(id).unwrap_or_default(),
            super::SpeedRules::new(rules, &self.interner, &self.houses),
            self.session.binary_frame(),
        );
        let requested = if moving_now {
            let jumpjet_type = self
                .interner
                .object_type_in_category(
                    actor.type_ref(),
                    crate::rules::object_type::ObjectCategory::Infantry,
                    rules,
                )
                .is_some_and(|object| object.jumpjet);
            if jumpjet_type && uses_jumpjet_locomotor(actor) {
                let firing = actor.mission_leaf.foot_firing_sequence_latch() != 0;
                if firing {
                    return;
                }
                if actor.foot_speed.above_eight_tenths() {
                    DO_FLY
                } else {
                    DO_HOVER
                }
            } else if is_prone(actor) {
                DO_CRAWL
            } else {
                DO_WALK
            }
        } else {
            match doing {
                DO_WALK | DO_FLY | DO_HOVER => DO_READY,
                DO_CRAWL => DO_PRONE,
                DO_SWIM => DO_TREAD,
                _ => return,
            }
        };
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
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            requested,
            false,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Err(cause) = answer {
            log::debug!("infantry {id} locomotion action: {cause}");
        }
    }
}

/// `InfantryClass::Assign_Target @ 0x0051B1F0` handed a target other than
/// the one it holds (`0x0051B1FB`), on a live receiver (`0x0051B203`):
/// the firing latch drops (`0x0051B20E`, VERA's leaf copy) and the
/// infantryman returns to an idle action, unforced: Deployed after a
/// deploy action, else Prone when prone, else Ready (`0x0051B214..
/// 0x0051B24F`). The class setter calls this before its DeployFire gate
/// and before the Techno base target write. All Infantry families take
/// the same action admission; a refused action retains Doing and stage.
/// Phobos `InfantryClass_AssignTarget_FireOnce` (`Ext/Techno/Hooks.Misc.cpp:884`,
/// hook `0x51B20E`, `SkipGameCode=0x51B255`): when a null-target assignment
/// finds `SkipTargetChangeResetSequence` set, it clears the firing latch and
/// the flag, skips `Do_Action`, and continues at the target-chain clear.
/// Returns whether Do_Action ran: what it left is for the caller, which
/// applies it when the call returns.
#[allow(clippy::too_many_arguments)]
pub(crate) fn infantry_target_change_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    target_is_none: bool,
) -> bool {
    let Some((actor, core)) = substrate.entities.get_with_core(id) else {
        return false;
    };
    if actor.category() != EntityCategory::Infantry || core.health().current() <= 0 {
        return false;
    }
    let Some(doing) = actor.mission_leaf.as_infantry().map(|leaf| leaf.doing()) else {
        return false;
    };
    if target_is_none
        && actor
            .mission_leaf
            .infantry_skip_target_change_reset_sequence()
    {
        let receiver = substrate
            .entities
            .get_mut(id)
            .expect("target-change receiver was borrowed above");
        receiver.mission_leaf.set_foot_firing_sequence(0);
        receiver
            .mission_leaf
            .set_infantry_skip_target_change_reset_sequence(false);
        return false;
    }
    let requested = if deploy_action(doing) {
        DO_DEPLOYED
    } else if is_prone(actor) {
        DO_PRONE
    } else {
        DO_READY
    };
    substrate
        .entities
        .get_mut(id)
        .expect("target-change receiver was borrowed above")
        .mission_leaf
        .set_foot_firing_sequence(0);
    // This target receiver admits only positive Health above, so the
    // health-zero Stop_Driver callback cannot run here.
    let answer = infantry_do_action(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        &mut *rng,
        fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
        teams,
        houses,
        map.zone_grid.as_ref(),
        &map.path_grid,
        &map.resolved_terrain,
        &map.shared_cell_dummy,
        map.overlay_grid.as_ref(),
        ares_firestorm,
        triggers,
        id,
        requested,
        false,
        rules,
    );
    if let Err(cause) = answer {
        log::debug!("infantry {id} target change action: {cause}");
    }
    true
}

/// The firing AI's refusal at the fire frame (`0x005209FD..0x00520A51`):
/// GetFireError is not OK, so the latch drops and the infantryman returns
/// to an idle action, unforced: Prone when prone, else Deployed after a
/// deploy action, else Ready. Run for an infantryman whose Doing owns its
/// sequence, through the same Do_Action admission as its other callers.
pub(crate) fn infantry_fire_refused_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) {
    let Some(actor) = substrate.entities.get(id) else {
        return;
    };
    if !doing_owns_sequence(actor) {
        return;
    }
    let Some(doing) = actor.mission_leaf.as_infantry().map(|leaf| leaf.doing()) else {
        return;
    };
    let requested = if is_prone(actor) {
        DO_PRONE
    } else if deploy_action(doing) {
        DO_DEPLOYED
    } else {
        DO_READY
    };
    substrate
        .entities
        .get_mut(id)
        .expect("retained refused-fire receiver")
        .mission_leaf
        .set_foot_firing_sequence(0);
    if let Err(cause) = infantry_do_action(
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
        requested,
        false,
        rules,
    ) {
        log::debug!("infantry {id} refused fire action: {cause}");
    }
}

/// The sequencer's default arm (`0x00520D1B..0x00520E4A`), for an action
/// with no arm of its own, as a forced Do_Action:
/// - moving (locomotor `Is_Moving`, vtable `+0x10` at `0x00520D38`: the
///   active locomotor's query) faster than a tenth: Crawl when prone,
///   else Walk;
/// - a deploy action: Deployed;
/// - prone: Prone;
/// - otherwise Ready.
///
/// The sequencer applies the completion facing hint first. An Airstrike
/// owner instead repeats stationary secondary fire at520D7E..520E00.
fn infantry_default_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    action: i32,
    rules: &RuleSet,
) {
    let Some(actor) = substrate.entities.get(id) else {
        return;
    };
    let arm = default_arm_request(
        actor,
        substrate.entities.attack_target_of(id).is_some(),
        action,
    );
    let (DefaultArm::Designation(requested) | DefaultArm::Request(requested)) = arm;
    let result = infantry_do_action(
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
        requested,
        true,
        rules,
    );
    match arm {
        DefaultArm::Designation(_) => {
            if let Err(cause) = result {
                log::debug!("infantry {id} designation repeat: {cause}");
            }
            if let Some(actor) = substrate.entities.get_mut(id) {
                actor.mission_leaf.set_foot_firing_sequence(0);
            }
        }
        DefaultArm::Request(_) => {
            if let Err(cause) = result {
                log::debug!("infantry {id} action {action} completion: {cause}");
            }
        }
    }
}

/// What the sequencer's default arm asks `Do_Action` for once `action`
/// completes ([`infantry_default_action`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DefaultArm {
    /// `0x00520D7E..0x00520E00`: a stationary designator repeats his
    /// designation (40, or 41 lying down) while TarCom and the Airstrike
    /// link remain, then clears his firing latch.
    Designation(i32),
    /// Walk or Crawl while he moves above a tenth of his speed, Deployed
    /// after a deploy action, Prone lying down, Ready otherwise.
    Request(i32),
}

/// The default arm's request for an infantryman whose `action` completed.
/// `0x00520D38` dispatches `ILocomotion+10` for every family, including
/// ordinary Teleport requests; Rocket keeps its false fallback until its
/// destination producer supplies the common query. The designation repeat
/// uses Is_Moving alone, without the walk arm's speed threshold.
pub(crate) fn default_arm_request(actor: &GameEntity, has_target: bool, action: i32) -> DefaultArm {
    let is_moving = super::motion_query::is_moving(actor) == Some(true);
    if matches!(action, 40 | 41) && actor.airstrike_link().is_some() && has_target && !is_moving {
        return DefaultArm::Designation(if is_prone(actor) { 41 } else { 40 });
    }
    let moving = is_moving && actor.foot_speed.above_tenth();
    DefaultArm::Request(if moving {
        if is_prone(actor) { DO_CRAWL } else { DO_WALK }
    } else if deploy_action(action) {
        DO_DEPLOYED
    } else if is_prone(actor) {
        DO_PRONE
    } else {
        DO_READY
    })
}

impl crate::sim::world::ObjectSubstrate {
    /// `InfantryClass::AI`'s Health reset (`0x0051BC57..0x0051BC96`), before
    /// `FootClass::AI`: an infantryman at Health 0 or below whose action is
    /// not a death sequence ([`in_death_sequence`]) is set to Health 1. A
    /// corpse on its death sequence and a crashing Jumpjet infantryman keep
    /// Health 0; a death whose `Do_Action` was refused (a sequence with no
    /// frames, `0x0051D70F`) left the previous action, and is raised here.
    pub(crate) fn infantry_health_reset(&mut self, id: u64) {
        let needs_reset = self
            .entities
            .get_with_core(id)
            .is_some_and(|(actor, core)| {
                core.health().current() <= 0
                    && actor
                        .mission_leaf
                        .as_infantry()
                        .is_some_and(|leaf| !in_death_sequence(leaf.doing()))
            });
        if needs_reset && let Some(health) = self.entities.health_mut(id) {
            health.set(1);
        }
    }
}

/// The type facts `Do_Action` reads besides its sequence records.
pub(super) struct DoActionType {
    /// The type, whose sequence records and water sounds `Do_Action` reads.
    pub(super) handle: crate::rules::ruleset::TypeHandle,
    /// Type `+0x5B4`.
    pub(super) movement_zone: MovementZone,
    /// `Crawls=`, Type `+0xEBD`.
    pub(super) crawls: bool,
}

impl DoActionType {
    /// The facts of the type `type_ref` names, which the receiver's object
    /// type lookup answers.
    pub(super) fn of(
        interner: &crate::sim::intern::StringInterner,
        type_ref: crate::sim::intern::InternedId,
        rules: &RuleSet,
    ) -> Option<Self> {
        let handle = interner.type_handle_in_category(
            type_ref,
            crate::rules::object_type::ObjectCategory::Infantry,
            rules,
        )?;
        let object = rules.object_by_handle(handle);
        Some(Self {
            handle,
            movement_zone: object.movement_zone,
            crawls: object.crawls,
        })
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "infantry_action_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "infantry_water_action_tests.rs"]
mod water_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "infantry_unreachable_navcom_tests.rs"]
mod unreachable_navcom_tests;
