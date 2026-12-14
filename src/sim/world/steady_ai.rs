//! Steady objects: between its timers, a Unit's or Infantryman's AI visit
//! steps only its counter and stage clock and moves its estimated health
//! toward its health, so its turn counts the visit instead of running it
//! (VERA-only, sim-scale; results unchanged).
//!
//! `TechnoClass::AI_Update @ 0x006F9E50`, which `UnitClass::AI` and
//! `InfantryClass::AI` reach every frame, and the leaf steps before it act on
//! what the object holds: a curtain, a drain, a manager, a clock of its own,
//! a queued mission, a target, damage. An object holding none of the first
//! four, moving or standing, finds every step off but
//! - the `+0xC4` counter (`0x006FA646`), which every visit steps;
//! - the common stage clock (Techno6FABC4), on the frames it advances;
//! - the estimated health's recover (Techno6F9F6E), on the frames it moves;
//! - `MissionClass::AI @ 0x005B3060`'s handler, when its dispatch timer runs
//!   out;
//! - the passive block (`0x006FA65A`), when its targeting timer runs out and
//!   the block would act;
//! - the voice probe (Techno6F9EBB), while the client waits on its voice;
//! - with a target, the illegal drop (`0x006FA472`) when its sixteenth-frame
//!   GetFireError answers ILLEGAL or CANT, the reach block (`0x006FAB48`)
//!   outside a team, and the allied drop (`0x006FA30C`) when its house is
//!   allied with the target's;
//! - hurt, the house heal arms (`0x006FA79A`) on their frames;
//! - with a mission queued, the Ready/Commence (`0x00736465`, `0x0051BC51`)
//!   when the object is ready to commence it: a mover on another mission
//!   waits ([`queued_mission_commences`]).
//!
//! [`queued_mission_commences`]: crate::sim::mission::authority::queued_mission_commences
//!
//! A Gattling's sound step (`Techno6F9E70`) moves the loop on its `+0x4A4`
//! handle to the Location, a client effect the count makes too
//! ([`steady_gattling_sound`]).
//!
//! What reads the object alone stays off by its mark: a target's
//! off-mission clear (`0x006FA5E8`) and a healer's drops (`0x006FA9D8`), a
//! hurt self-healer's pulse (`0x006FA743`), a hurt type's damage sparks, and
//! a charge turret's index (`0x006FA4FB`) once its rearm countdown no longer
//! runs.
//!
//! After the object pass every Unit and Infantryman is asked [`ai_rests`]
//! ([`Simulation::mark_resting_after_pass`]), and whether a trigger
//! has given the object a sound for `ObjectClass::AI`'s sound block
//! (`0x005F3E78`); when it rests without one, the store marks it steady.
//! Every mutable hand-out clears the mark, and so does a new sound
//! (`ObjectClass::Set_Custom_Sound` wakes the object), so while it is set
//! the object's state is what it was then and [`ai_rests`] still holds: it
//! reads the object's own state and type, the frame only where a later frame
//! cannot turn a step on again (a spent curtain stays spent), and the
//! hidden-object count of its Cell, which only a building's arrival or
//! departure changes. Each wakes actors centred in the cells it touches.
//! The next turn's head
//! ([`Simulation::steady_ai_visit`]) asks the rest of the list, which read
//! timers, the frame, the client's voice set, its team, its house's heal
//! count, its target's owner, on a sixteenth frame whether it may fire on
//! its target and, with a mission queued, whether it is ready to commence
//! it; when none acts, it steps the counter, the stage clock and the
//! estimated health in place of the visit. The rest of the turn (the
//! locomotor, the fire visit) runs as before.
//!
//! Only Units and Infantry are marked, under idle sleeping's switch and
//! gates: no extension's unsorted per-visit steps, no campaign (its shroud
//! prelude), a rule policy that allows sleeping.
//! [`Simulation::check_idle_sleep`] runs every visit a steady object would
//! count and panics if it changed anything else: the object, the Scenario or
//! Main stream or the object lists, and once a frame the state hash.
//!
//! The object pass's first phase (`world::parallel_ai`) plans a steady
//! object's visit side by side. When its mission handler is due and is
//! handled purely (`mission_handlers::steady_due_handler`: Move cadence,
//! steady Guard/Sticky cadence, or a no-op Attack cadence), the plan carries
//! the handler: its commit draws the cadence from the object's own turn stream
//! and arms the dispatch timer. When its passive block is due and the pass's
//! batched scan for it picked nothing
//! ([`super::techno_ai::passive_scan_finds_nothing`]), the plan carries the
//! block too: its commit asks the block's gate again, takes the answer, and
//! stamps, draws the jitter after any cadence and arms the targeting timer.
//! Those are the full visit's only writes beyond the counter, the stage
//! clock and the estimate's recover.

use super::Simulation;
use super::techno_ai::{ObjectAiCtx, ObjectAiOutcome};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundReference;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionId;
use crate::sim::occupancy::HiddenOccupationGrid;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::LogicVector;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::idle_sleep::{IdleSleep, extension_ai_acts};
use crate::sim::world::planning::PlanningState;
use crate::sim::world::quiet_units::quiet_candidate;
#[cfg(debug_assertions)]
use crate::sim::world::quiet_units::quiet_impossible;

/// One object's resting marks to publish: its slot, id, whether it goes quiet
/// and then whether its ground Process rests too
/// ([`Simulation::quiet_candidate`]), whether it goes steady, whether a Unit is
/// disqualified from becoming quiet until its next mutation
/// ([`quiet_impossible`]), whether a Unit or Infantryman is disqualified
/// from becoming steady until its next mutation ([`steady_impossible`]), and
/// the populated dense `SteadySummary` when `steady == true`.
type RestMark = (
    crate::sim::entity_store::EntitySlot,
    u64,
    Option<bool>,
    bool,
    bool,
    bool,
    Option<crate::sim::entity_store::SteadySummary>,
);

impl Simulation {
    /// Whether `id` is steady now: its AI visit may be counted while nothing
    /// [`Self::steady_ai_visit`] asks acts.
    #[cfg(any(test, feature = "test-support"))]
    pub fn steady_for_test(&self, id: u64) -> bool {
        self.substrate.entities.is_steady(id)
    }

    /// `id`'s AI visit at the head of its turn: counted when it is steady and
    /// no timer or outside wait of the visit acts this frame, else run.
    pub(super) fn steady_ai_visit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> ObjectAiOutcome {
        if !self.substrate.entities.is_steady(id) {
            return self.object_ai_visit_one_with_effects(id, rules, ctx);
        }
        let dummy = super::sim_state_access::effective_shared_cell_dummy(
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
        );
        let counted_recover = counted_recover();
        let target_check = planned_target_check();
        let (acts, stamped) = dummy.detached_stamps(|| {
            let Some((slot, entity)) = self.substrate.entities.get_in_hot_slot(id) else {
                return true;
            };
            steady_visit_acts(
                true,
                true,
                counted_recover,
                target_check,
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.spawn_managers,
                &self.substrate.miners,
                &self.bombs,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.type_tech_levels,
                &self.terrain_objects,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &self.unit_voice_visit_interest,
                &self.active_wave_links,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                &self.power_states,
                &self.planning,
                slot,
                entity,
                id,
                rules,
            )
        });
        if acts || stamped {
            return self.object_ai_visit_one_with_effects(id, rules, ctx);
        }
        self.idle_sleep.steady += 1;
        if self.idle_sleep.check {
            let (expected, expected_hot, hash) = steady_check(
                &self.substrate.entities,
                &mut self.idle_sleep,
                self.session.binary_frame(),
                id,
            );
            let check = self.sleep_check("steady AI", id, expected, expected_hot, hash);
            let outcome = self.object_ai_visit_one_with_effects(id, rules, ctx);
            let hash_after = check.hashes().then(|| self.state_hash_owners());
            super::idle_sleep::finish_sleep_check(
                &self.substrate,
                &self.interner,
                &self.session,
                &self.scenario_rng,
                &self.main_rng,
                id,
                check,
                hash_after,
            );
            return outcome;
        }
        // The estimate's recover (Techno6F9F6E), the `+0xC4` step
        // (`0x006FA646`) and the stage clock, the visit's writes
        // (`world::techno_ai::common_body`).
        if self
            .substrate
            .entities
            .recover_estimated_health(id, self.session.binary_frame())
        {
            self.idle_sleep.steady_recovers += 1;
        }
        if counted_target_check(&self.substrate.entities, self.session.binary_frame(), id) {
            self.idle_sleep.steady_target_checks += 1;
        }
        self.substrate.entities.count_mission_ai_visit(id);
        super::techno_ai::stage_step(
            &mut self.substrate.entities,
            self.session.binary_frame(),
            id,
        );
        steady_gattling_sound(self.client_world(), id, rules, &mut ctx.effects);
        ObjectAiOutcome::visited()
    }
}

/// A steady Gattling's sound step (`Techno6F9E70..6F9EA8`), which its
/// counted visit still makes: the client moves the loop on its `+0x4A4`
/// handle to the object's Location. The step writes no simulation state, and
/// nothing a steady visit counts moves the object, so the count makes it at
/// the Location the full visit would.
pub(super) fn steady_gattling_sound(
    world: super::ClientWorld<'_>,
    id: u64,
    rules: &RuleSet,
    effects: &mut super::FrameEffects<'_>,
) {
    if !effects.has_sound_boundary() {
        return;
    }
    if let Some(entity) = world.entities().get(id)
        && world
            .interner()
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.is_gattling)
    {
        gattling_sound_step(world, entity, id, rules, effects);
    }
}

/// [`steady_gattling_sound`] for the Phase 1 commit of a Gattling its plan
/// found (`PreMovePlan::SteadyFoot`'s `gattling`), read at its slot.
pub(super) fn steady_gattling_sound_at(
    world: super::ClientWorld<'_>,
    slot: crate::sim::entity_store::EntitySlot,
    id: u64,
    rules: &RuleSet,
    effects: &mut super::FrameEffects<'_>,
) {
    if !effects.has_sound_boundary() {
        return;
    }
    if let Some((_, entity)) = world.entities().get_at_slot(slot, id) {
        gattling_sound_step(world, entity, id, rules, effects);
    }
}

/// The client's loop move on the Gattling's `+0x4A4` handle.
fn gattling_sound_step(
    world: super::ClientWorld<'_>,
    entity: &GameEntity,
    id: u64,
    rules: &RuleSet,
    effects: &mut super::FrameEffects<'_>,
) {
    effects.update_looping_sound(
        || world,
        rules,
        crate::sim::combat::gattling::gattling_sound_owner(id),
        Simulation::movement_sound_world(entity),
    );
}

/// Whether steady `id`'s visit acts on more than its counter, stage clock
/// and estimated health this frame: its queued mission commences, its
/// mission handler (asked only with `handler`) or passive block (asked only
/// with `passive`) is due, the client waits on its voice, a target step that
/// reads more than the object asks drops the target or moves the object, or
/// a house heal arm heals it. Without `counted_recover` (tests), the
/// estimate's recover acts too, as before the counted visit made it; without
/// `target_check` (tests), every sixteenth frame sends an object with a
/// target to its full visit, as before the visit asked the illegal drop's
/// GetFireError.
pub(super) fn steady_visit_acts(
    handler: bool,
    passive: bool,
    counted_recover: bool,
    target_check: bool,
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    miners: &crate::sim::miner::MinerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    unit_voice_visit_interest: &std::collections::BTreeSet<u64>,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&crate::sim::pathfinding::zone_map::ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    planning: &PlanningState,
    slot: crate::sim::entity_store::EntitySlot,
    entity: &GameEntity,
    id: u64,
    rules: &RuleSet,
) -> bool {
    use super::techno_ai::{
        allied_target_drops_entity, house_heal_frame, house_heals, illegal_target_drop_frame,
        illegal_target_drops, target_reach_acts,
    };
    let frame = session.binary_frame();
    let core = entities.core_at(slot);
    bombs.has_bomb(id)
        || (handler && entities.mission_handler_due_at(slot, frame))
        || (!counted_recover
            && entities
                .estimated_health_at(slot)
                .recovers(core.health().current(), frame))
        || (passive
            && passive_block_due(
                occupancy,
                entities,
                spawn_managers,
                bombs,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                fog,
                alliances,
                active_wave_links,
                teams,
                houses,
                terrain,
                overlays,
                power_states,
                planning,
                slot,
                id,
                rules,
            ))
        || (!unit_voice_visit_interest.is_empty() && unit_voice_visit_interest.contains(&id))
        || (entities.attack_target_at(slot).target().is_some()
            && ((!target_check && illegal_target_drop_frame(frame))
                || illegal_target_drops(
                    occupancy,
                    entities,
                    spawn_managers,
                    bombs,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    fog,
                    alliances,
                    active_wave_links,
                    houses,
                    terrain,
                    overlays,
                    power_states,
                    id,
                    rules,
                )
                || allied_target_drops_entity(
                    playfield_bounds,
                    entities,
                    interner,
                    type_tech_levels,
                    session,
                    alliances,
                    houses,
                    terrain,
                    id,
                    entity,
                    rules,
                )
                || target_reach_acts(
                    playfield_bounds,
                    playfield_size_height,
                    entities,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    teams,
                    zone_grid,
                    terrain,
                    id,
                    entity,
                    rules,
                )))
        || (house_heal_frame(frame, rules)
            && interner
                .object_type(entity.type_ref(), rules)
                .is_none_or(|object| {
                    house_heals(
                        interner,
                        session,
                        houses,
                        alliances,
                        entity,
                        core.health(),
                        object,
                        frame,
                        rules,
                    )
                }))
        // With a mission queued, the Ready/Commence (`0x00736465`,
        // `0x0051BC51`) when the object is ready to commence it.
        || (entities.mission_at(slot).queued() != MissionId::NONE
            && crate::sim::mission::authority::queued_mission_commences(
                occupancy, entities,
            miners, interner, houses, terrain, frame, id, rules,
            ))
}

/// Whether steady `id`'s passive block (`0x006FA65A`) acts this frame: its
/// targeting timer has run out and the block would act
/// ([`super::techno_ai::passive_block_acts`]).
pub(super) fn passive_block_due(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    planning: &PlanningState,
    slot: crate::sim::entity_store::EntitySlot,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities
        .passive_scan_at(slot)
        .timer()
        .due(session.binary_frame())
        && super::techno_ai::passive_block_acts(
            occupancy,
            entities,
            spawn_managers,
            bombs,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            fog,
            alliances,
            active_wave_links,
            teams,
            houses,
            terrain,
            overlays,
            power_states,
            planning,
            id,
            rules,
        )
}

#[cfg(test)]
thread_local! {
    static SERIAL_RECOVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: on this thread, send every steady object whose estimated health
/// recovers to its full visit, as before the counted visit made the
/// recover.
#[cfg(test)]
pub(crate) fn serial_recover_for_test(serial: bool) {
    SERIAL_RECOVER.set(serial);
}

/// Whether the counted visit makes the estimate's recover (tests may say
/// no). The planner runs on worker threads, so the pass reads this on the
/// thread that starts it (`world::parallel_ai::compute_pre_move_batch`).
#[cfg(test)]
pub(super) fn counted_recover() -> bool {
    !SERIAL_RECOVER.get()
}

#[cfg(not(test))]
pub(super) const fn counted_recover() -> bool {
    true
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static SERIAL_TARGET_CHECK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: on this thread, send every steady object with a target to its full
/// visit on each sixteenth frame, as before the planner asked the illegal
/// drop's GetFireError.
#[cfg(any(test, feature = "test-support"))]
pub fn serial_target_check_for_test(serial: bool) {
    SERIAL_TARGET_CHECK.set(serial);
}

/// Whether the steady visit asks the illegal drop's GetFireError (tests may
/// say no). The planner runs on worker threads, so the pass reads this on
/// the thread that starts it (`world::parallel_ai::compute_pre_move_batch`).
#[cfg(any(test, feature = "test-support"))]
pub(super) fn planned_target_check() -> bool {
    !SERIAL_TARGET_CHECK.get()
}

#[cfg(not(any(test, feature = "test-support")))]
pub(super) const fn planned_target_check() -> bool {
    true
}

/// Whether steady `id`'s counted visit at `binary_frame` stands in for an
/// illegal drop that keeps the target (`idle_sleep`'s count): a sixteenth
/// frame with a target, whether the question reached GetFireError or
/// returned first (an unresolved target, Capture or Sabotage).
pub(super) fn counted_target_check(entities: &EntityStore, binary_frame: u32, id: u64) -> bool {
    super::techno_ai::illegal_target_drop_frame(binary_frame)
        && entities.attack_target_of(id).is_some()
}

/// Check mode: what steady `id`'s visit must leave, and whether its check
/// compares the state hash too: once a frame, on a visit that leaves the
/// stage clock and the estimated health as they are.
fn steady_check(
    entities: &EntityStore,
    idle_sleep: &mut IdleSleep,
    binary_frame: u32,
    id: u64,
) -> (GameEntity, crate::sim::entity_store::HotRow, bool) {
    let quiet = entities.is_quiet(id);
    let (slot, entity) = entities
        .get_in_hot_slot(id)
        .expect("a steady object is stored");
    let expected = entity.clone();
    let mut expected_hot = entities.hot_at(slot);
    let actual_health = expected_hot.health().current();
    let recovers = entities
        .estimated_health_at(slot)
        .recovers(actual_health, binary_frame);
    if recovers {
        expected_hot.recover_estimated_health(actual_health, binary_frame);
    }
    expected_hot
        .mission_mut()
        .add_owed_ai_visits(entities.owed_visits(id).wrapping_add(1));
    let now = binary_frame as i32;
    let stage = !quiet && expected_hot.stage().advances(now);
    if stage {
        expected_hot.advance_stage(now);
    }
    let hash = !stage && !recovers && idle_sleep.steady_hashed != binary_frame.wrapping_add(1);
    if hash {
        idle_sleep.steady_hashed = binary_frame.wrapping_add(1);
    }
    (expected, expected_hot, hash)
}

/// Local visual-only tick bitmask for non-steady Units and Infantrymen whose
/// only departures from `ai_rests` are self-contained local timers/animations.
pub(super) const LOCAL_TICK_FIRING_COUNTER: u8 = 1 << 0;
pub(super) const LOCAL_TICK_VOXEL_RECOIL: u8 = 1 << 1;
pub(super) const LOCAL_TICK_FLASHING: u8 = 1 << 2;
pub(super) const LOCAL_TICK_ROCKING: u8 = 1 << 3;

/// Classification of an un-marked Unit or Infantryman during Phase 1 planning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SteadyOrLocalTicks {
    /// Satisfies full `steady_candidate` and may be marked `STEADY`.
    Steady,
    /// Satisfies every steady gate except 1..=4 safe local visual ticks
    /// (`local_ticks != 0`); must NOT be marked `STEADY`, but can still plan
    /// and commit through the Phase 1 parallel path.
    LocalTicks(u8),
    /// Must defer to the serial full visit.
    Deferred,
}

/// Pass-invariant flags hoisted out of the per-slot `mark_resting_after_pass` loop.
#[derive(Clone, Copy)]
struct PassRestingFlags {
    allow_steady: bool,
    has_bombs: bool,
    has_custom_sounds: bool,
    frame: u32,
    ares: bool,
}

/// Whether `entity` can safely tick its rocking state in-place without
/// triggering sinking, crashing, or wide-angle self-destruct damage.
fn rocking_local_tick_safe(
    entity: &GameEntity,
    entities: &EntityStore,
    slot: crate::sim::entity_store::EntitySlot,
    object: &ObjectType,
    type_handle: crate::rules::ruleset::TypeHandle,
    frame: u32,
    rules: &RuleSet,
) -> bool {
    if !rules.object_has_loaded_voxel(type_handle)
        || entity.sinking().is_active()
        || entity.crash.is_crashing()
    {
        return false;
    }
    let Some(&state) = entity.rocking() else {
        return false;
    };
    let mut copy = state;
    let body_facing = entities.body_facing_at(slot).current(frame);
    let inputs = crate::sim::rocking::rocking_system::RockingUpdateInputs {
        direct_rocker_linked: false,
        is_foot: matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        ),
        crush_slowdown: entity.foot_speed.crush_slowdown(),
        sinking: false,
        crashing: false,
        balloon_hover: object.balloon_hover,
        body_facing,
        fallback: crate::util::native_x87::NativeF32Bits::from_bits(
            rules.general.fallback_coefficient.to_num::<f32>().to_bits(),
        ),
    };
    !crate::sim::rocking::rocking_system::advance_state(&mut copy, inputs)
}

/// Evaluate whether an un-marked Unit or Infantryman can either become `STEADY`
/// or run through the Phase 1 parallel fast path with only local visual ticks.
#[allow(clippy::too_many_arguments)]
pub(super) fn steady_candidate_or_local_ticks(
    hidden_occupation: &HiddenOccupationGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    slot: crate::sim::entity_store::EntitySlot,
    entity: &GameEntity,
    object: &ObjectType,
    type_handle: crate::rules::ruleset::TypeHandle,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    idle_sleep: &IdleSleep,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> SteadyOrLocalTicks {
    let category = entities.category_at(slot);
    if !idle_sleep.is_on()
        || !matches!(category, EntityCategory::Unit | EntityCategory::Infantry)
        || entities.is_steady_at(slot)
        || (!object_custom_sounds.is_empty() && object_custom_sounds.contains_key(&id))
        || extension_ai_acts(entity, entities.health_at(slot), object, rules)
        || session.uses_local_player_shroud()
        || !session.rule_policy().allows_idle_object_sleep()
    {
        return SteadyOrLocalTicks::Deferred;
    }
    let frame = session.binary_frame();
    let bombed = !bombs.records().is_empty() && bombs.has_bomb(id);
    if !ai_rests_core(
        entity,
        entities,
        slave_managers,
        spawn_managers,
        slot,
        object,
        frame,
        rules,
        bombed,
    ) {
        return SteadyOrLocalTicks::Deferred;
    }
    if !(entities.attack_target_at(slot).target().is_none()
        || !super::techno_ai::combat_damage_heals(entities, interner, entity, object, rules))
    {
        return SteadyOrLocalTicks::Deferred;
    }
    if !super::techno_ai::behind_indicator_coord(
        hidden_occupation,
        entities,
        terrain_objects,
        terrain,
        id,
        entity,
        object,
    )
    .and_then(super::techno_ai::behind_indicator_cell)
    .is_none_or(|(rx, ry)| hidden_occupation.count(rx, ry) == 0)
    {
        return SteadyOrLocalTicks::Deferred;
    }
    let mut local_ticks = 0u8;
    if entities.unit_firing_counter_at(slot).counting() {
        if category != EntityCategory::Unit {
            return SteadyOrLocalTicks::Deferred;
        }
        local_ticks |= LOCAL_TICK_FIRING_COUNTER;
    }
    if entity.voxel_recoil_moves() {
        local_ticks |= LOCAL_TICK_VOXEL_RECOIL;
    }
    if entities.flashing_at(slot).counting() {
        local_ticks |= LOCAL_TICK_FLASHING;
    }
    if crate::sim::rocking::updates(entity) {
        if !rocking_local_tick_safe(entity, entities, slot, object, type_handle, frame, rules) {
            return SteadyOrLocalTicks::Deferred;
        }
        local_ticks |= LOCAL_TICK_ROCKING;
    }
    if local_ticks == 0 {
        SteadyOrLocalTicks::Steady
    } else if idle_sleep.check {
        SteadyOrLocalTicks::Deferred
    } else {
        SteadyOrLocalTicks::LocalTicks(local_ticks)
    }
}

/// Whether `id` goes steady: the steady gates and [`ai_rests`] hold for
/// the state the pass left it in, and no trigger has given it a sound.
/// Read-only, so [`Self::mark_resting_after_pass`] may ask every object
/// side by side before it publishes the marks.
#[cfg(debug_assertions)]
pub(super) fn steady_candidate(
    hidden_occupation: &HiddenOccupationGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    slot: crate::sim::entity_store::EntitySlot,
    entity: &GameEntity,
    object: &ObjectType,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    idle_sleep: &IdleSleep,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    if !idle_sleep.is_on()
        || !matches!(
            entities.category_at(slot),
            EntityCategory::Unit | EntityCategory::Infantry
        )
        || entities.is_steady_at(slot)
        || (!object_custom_sounds.is_empty() && object_custom_sounds.contains_key(&id))
        || extension_ai_acts(entity, entities.health_at(slot), object, rules)
        || session.uses_local_player_shroud()
        || !session.rule_policy().allows_idle_object_sleep()
    {
        return false;
    }
    let frame = session.binary_frame();
    ai_rests(
        entity,
        entities,
        slave_managers,
        spawn_managers,
        slot,
        object,
        frame,
        rules,
        bombs.has_bomb(id),
    )
        // The healer drops: only a healer's target goes.
        && (entities.attack_target_at(slot).target().is_none()
            || !super::techno_ai::combat_damage_heals(entities, interner, entity, object, rules))
        // The Behind indicator: no Cell of its that could hide it, whatever stands there.
        && super::techno_ai::behind_indicator_coord(
            hidden_occupation,
            entities,
            terrain_objects,
            terrain,
            id,
            entity,
            object,
        )
        .and_then(super::techno_ai::behind_indicator_cell)
        .is_none_or(|(rx, ry)| hidden_occupation.count(rx, ry) == 0)
}

/// Whether `entity` (`object`) holds a type-level or entity-local condition
/// that prevents it from going steady and CANNOT clear without a mutable write
/// (`wake_slot`) to this entity's record, so `mark_resting_after_pass` and
/// Phase 1 `parallel_ai` can skip re-evaluating `steady_candidate` until then.
/// Never reads time-dependent clocks, hot columns, or external maps (`bombs`,
/// `object_custom_sounds`, `hidden_occupation`, other entities); the slave
/// manager record it reads wakes the entity whenever it appears or leaves.
#[cfg(debug_assertions)]
fn steady_impossible(
    entity: &GameEntity,
    core: crate::sim::entity_store::HotCore,
    object: &ObjectType,
    rules: &RuleSet,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
) -> bool {
    let status = core.status();
    let health_val = core.health();
    if object.deploys_into.is_some()
        || object.ambient_sound.is_some()
        || extension_ai_acts(entity, health_val, object, rules)
    {
        return true;
    }
    let health = health_val.current();
    if health <= 0
        || health > object.strength
        || (health < object.strength
            && (crate::sim::combat::veterancy::holds_self_heal(entity, object)
                || entity
                    .seldom
                    .crate_multipliers
                    .level(crate::sim::crates::UpgradeKind::Healing)
                    != 0))
    {
        return true;
    }
    !status.is_object_alive()
        || status.in_limbo()
        || status.is_dying()
        || entity.active_tube().is_some()
        || status.is_offline()
        || !entity.drain.is_idle()
        || entity.needs_warp_ai(status)
        || entity.berserk().is_active()
        || entity.veterancy.rank_changed()
        || entity.behind_anim().is_some()
        || entity.is_falling_down()
        || slave_managers.get(entity.stable_id()).is_some()
        || entity.capture_manager().is_some()
        || spawn_managers.get(entity.stable_id()).is_some()
        || entity.cloak().is_some()
        || super::techno_ai_cloak::cloak_producer_ticks(entity, object, rules.ares())
        || crate::sim::particles::spawn::damage_sparks_admit(health_val, object, rules)
}

/// Single-pass evaluation of `(steady, steady_impossible)` sharing pre-read
/// common state (`ext_acts`, `has_slave`, `has_managers_or_cloak`, `bombed`)
/// so `mark_resting_after_pass` does not walk cold `GameEntity` fields twice.
#[allow(clippy::too_many_arguments)]
fn eval_steady_single_pass(
    hidden_occupation: &HiddenOccupationGrid,
    entities: &EntityStore,
    slot: crate::sim::entity_store::EntitySlot,
    entity: &GameEntity,
    core: crate::sim::entity_store::HotCore,
    object: &ObjectType,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    flags: PassRestingFlags,
    ext_acts: bool,
    has_slave: bool,
    has_managers_or_cloak: bool,
    bombed: bool,
) -> (bool, bool) {
    let status = core.status();
    let health_val = core.health();
    let health = health_val.current();
    // Persistent disqualifiers that cannot clear without a mutable write.
    let impossible = object.deploys_into.is_some()
        || object.ambient_sound.is_some()
        || ext_acts
        || health <= 0
        || health > object.strength
        || (health < object.strength
            && (crate::sim::combat::veterancy::holds_self_heal(entity, object)
                || entity
                    .seldom
                    .crate_multipliers
                    .level(crate::sim::crates::UpgradeKind::Healing)
                    != 0))
        || !status.is_object_alive()
        || status.in_limbo()
        || status.is_dying()
        || entity.active_tube().is_some()
        || status.is_offline()
        || !entity.drain.is_idle()
        || entity.needs_warp_ai(status)
        || entity.berserk().is_active()
        || entity.veterancy.rank_changed()
        || entity.behind_anim().is_some()
        || entity.is_falling_down()
        || has_slave
        || has_managers_or_cloak
        || crate::sim::particles::spawn::damage_sparks_admit(health_val, object, rules);
    if impossible {
        return (false, true);
    }
    // Dynamic/external checks (only reached when `impossible == false`).
    let steady = !(flags.has_custom_sounds && object_custom_sounds.contains_key(&id))
        && !bombed
        && !entities.unit_death_counter_at(slot).running()
        && !entities.unit_firing_counter_at(slot).counting()
        && !entities.flashing_at(slot).counting()
        && !super::techno_ai::off_mission_clear_drops(
            entities.mission_at(slot),
            core.attack_target(),
            entities.passive_scan_at(slot),
        )
        && entity
            .invulnerability()
            .is_none_or(|curtain| !curtain.updates(flags.frame as i32))
        && !crate::sim::rocking::updates(entity)
        && !entity.voxel_recoil_moves()
        && entity.charge_turret_rests(flags.frame as i32, object, entities.rearm_timer_at(slot))
        && entity.door_rests()
        && entity.passenger_role().cargo().is_none_or(|cargo| {
            cargo.passengers().iter().all(|rider_id| {
                entities.get(*rider_id).is_none_or(|rider| {
                    rider
                        .seldom
                        .crate_multipliers
                        .level(crate::sim::crates::UpgradeKind::Healing)
                        == 0
                })
            })
        })
        && (core.attack_target().target().is_none()
            || !super::techno_ai::combat_damage_heals(entities, interner, entity, object, rules))
        && super::techno_ai::behind_indicator_coord(
            hidden_occupation,
            entities,
            terrain_objects,
            terrain,
            id,
            entity,
            object,
        )
        .and_then(super::techno_ai::behind_indicator_cell)
        .is_none_or(|(rx, ry)| hidden_occupation.count(rx, ry) == 0);
    (steady, false)
}

/// The resting marks of the entity in dense slot `index` of `entities`,
/// or `None` when it has none to publish. Read-only, zero hash lookups.
#[allow(clippy::too_many_arguments)]
fn resting_candidate_at(
    hidden_occupation: &HiddenOccupationGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    miners: &crate::sim::miner::MinerStore,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    idle_sleep: &IdleSleep,
    terrain: Option<&ResolvedTerrainGrid>,
    index: usize,
    rules: &RuleSet,
    speed: crate::sim::movement::SpeedRules<'_>,
    flags: PassRestingFlags,
) -> Option<RestMark> {
    if let Some((ahead_slot, _)) = entities.live_slot_at(index + 4) {
        let ahead_cat = entities.category_at(ahead_slot);
        if matches!(ahead_cat, EntityCategory::Unit | EntityCategory::Infantry) {
            let ahead_steady_done = !flags.allow_steady
                || entities.is_steady_at(ahead_slot)
                || entities.is_steady_impossible_at(ahead_slot);
            let ahead_quiet_done = ahead_cat != EntityCategory::Unit
                || entities.is_quiet_at(ahead_slot)
                || entities.is_quiet_impossible_at(ahead_slot);
            if !ahead_steady_done || !ahead_quiet_done {
                entities.warm_at_slot(ahead_slot);
            }
        }
    }
    let (slot, id) = entities.live_slot_at(index)?;
    let category = entities.category_at(slot);
    if !matches!(category, EntityCategory::Unit | EntityCategory::Infantry) {
        return None;
    }
    let steady_done =
        !flags.allow_steady || entities.is_steady_at(slot) || entities.is_steady_impossible_at(slot);
    let quiet_done = category != EntityCategory::Unit
        || entities.is_quiet_at(slot)
        || entities.is_quiet_impossible_at(slot);
    if steady_done && quiet_done {
        return None;
    }
    // Hot-column fast rejection before loading the cold `GameEntity` record:
    // dead/limbo/dying entities are unconditionally impossible for both marks,
    // and any Unit with an active target is unconditionally `quiet_impossible`.
    let core = entities.core_at(slot);
    let status = core.status();
    let health = core.health().current();
    if health <= 0 || !status.is_object_alive() || status.in_limbo() || status.is_dying() {
        return Some((slot, id, None, false, !quiet_done, !steady_done, None));
    }
    let hot_quiet_imp = !quiet_done && core.attack_target().target().is_some();
    if steady_done && hot_quiet_imp {
        return Some((slot, id, None, false, true, false, None));
    }
    let entity = entities.get_slot(slot)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let ext_acts = extension_ai_acts(entity, core.health(), object, rules);
    let has_slave = slave_managers.get(id).is_some();
    let has_managers_or_cloak = entity.capture_manager().is_some()
        || spawn_managers.get(id).is_some()
        || entity.cloak().is_some()
        || super::techno_ai_cloak::cloak_producer_ticks(entity, object, flags.ares);
    let bombed = flags.has_bombs && bombs.has_bomb(id);
    let (quiet, quiet_imp) = if quiet_done {
        (None, false)
    } else if hot_quiet_imp
        || object.is_gattling
        || object.turret_spins
        || object.idle_rate != 0
        || object.deploy_to_land
        || entity.navigation.nav_com().is_some()
        || health != object.strength
        || entity.active_tube().is_some()
        || has_slave
        || entity.capture_manager().is_some()
        || spawn_managers.get(id).is_some()
        || entity.cloak().is_some()
        || entity.pending_entry().is_some()
        || entity.parasite().eater().is_some()
        || miners.get(id).is_some_and(|miner| miner.harvesting())
        || ext_acts
    {
        #[cfg(debug_assertions)]
        debug_assert!(quiet_impossible(
            entity,
            core,
            object,
            rules,
            slave_managers,
            spawn_managers,
            miners,
        ));
        #[cfg(debug_assertions)]
        debug_assert!(
            quiet_candidate(
                entities,
                spawn_managers,
                slave_managers,
                miners,
                slot,
                entity,
                object,
                bombs,
                idle_sleep,
                flags.frame,
                id,
                rules,
                speed,
            )
            .is_none()
        );
        (None, true)
    } else {
        #[cfg(debug_assertions)]
        debug_assert!(!quiet_impossible(
            entity,
            core,
            object,
            rules,
            slave_managers,
            spawn_managers,
            miners,
        ));
        let q = quiet_candidate(
            entities,
            spawn_managers,
            slave_managers,
            miners,
            slot,
            entity,
            object,
            bombs,
            idle_sleep,
            flags.frame,
            id,
            rules,
            speed,
        );
        (q, false)
    };
    let (steady, steady_imp) = if steady_done {
        (false, false)
    } else {
        let result = eval_steady_single_pass(
            hidden_occupation,
            entities,
            slot,
            entity,
            core,
            object,
            interner,
            terrain_objects,
            object_custom_sounds,
            terrain,
            id,
            rules,
            flags,
            ext_acts,
            has_slave,
            has_managers_or_cloak,
            bombed,
        );
        #[cfg(debug_assertions)]
        {
            let expected_imp = steady_impossible(
                entity,
                core,
                object,
                rules,
                slave_managers,
                spawn_managers,
            );
            debug_assert_eq!(result.1, expected_imp);
            let expected_steady = !expected_imp
                && steady_candidate(
                    hidden_occupation,
                    entities,
                    spawn_managers,
                    slave_managers,
                    slot,
                    entity,
                    object,
                    bombs,
                    interner,
                    terrain_objects,
                    session,
                    object_custom_sounds,
                    idle_sleep,
                    terrain,
                    id,
                    rules,
                );
            debug_assert_eq!(result.0, expected_steady);
        }
        result
    };
    let _ = session;
    let steady_summary = steady.then(|| {
        crate::sim::entity_store::SteadySummary::of(entity, entities.hot_at(slot), object, terrain)
    });
    (quiet.is_some() || steady || quiet_imp || steady_imp).then_some((
        slot,
        id,
        quiet,
        steady,
        quiet_imp,
        steady_imp,
        steady_summary,
    ))
}

/// Ask every live object, after the object pass, whether it goes quiet
/// or steady, and publish the marks in slot order (VERA-only,
/// sim-scale; results unchanged). The questions only read, so they are
/// asked side by side on every core over dense `EntityStore` slots (no
/// `slot_of` hash lookups).
///
/// They were asked at the end of each object's own turn. [`rests`] and
/// [`ai_rests`] hold for an object's state at whatever moment they are
/// asked, and every mutable hand-out after that clears the mark, so
/// asking once the pass is over marks an object by the state its next
/// turn starts from: one a later object wrote after its turn is asked
/// about what that write left. A mark only lets the object's own next
/// turn skip steps that would find their state off.
///
/// The sleep mark is not asked here (`idle_sleep::sleep_after_turn`):
/// its owner note has to be the power the object's own turn ran under.
///
/// [`rests`]: super::quiet_units::rests
#[allow(clippy::too_many_arguments)]
pub(super) fn mark_resting_after_pass(
    _logic: &LogicVector,
    hidden_occupation: &HiddenOccupationGrid,
    entities: &mut EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    miners: &crate::sim::miner::MinerStore,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    houses: &Houses,
    idle_sleep: &IdleSleep,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
) {
    if !idle_sleep.is_on() {
        return;
    }
    let flags = PassRestingFlags {
        allow_steady: !session.uses_local_player_shroud()
            && session.rule_policy().allows_idle_object_sleep(),
        has_bombs: !bombs.records().is_empty(),
        has_custom_sounds: !object_custom_sounds.is_empty(),
        frame: session.binary_frame(),
        ares: rules.ares(),
    };
    let marks = {
        let speed = crate::sim::movement::SpeedRules::new(rules, interner, houses);
        crate::sim::parallel::filter_map_indices(entities.slot_count(), |index| {
            resting_candidate_at(
                hidden_occupation,
                &*entities,
                spawn_managers,
                slave_managers,
                miners,
                bombs,
                interner,
                terrain_objects,
                session,
                object_custom_sounds,
                idle_sleep,
                terrain,
                index,
                rules,
                speed,
                flags,
            )
        })
    };
    for (slot, id, quiet, steady, quiet_imp, steady_imp, steady_summary) in marks {
        entities.publish_resting_marks_at_slot(
            slot,
            id,
            quiet,
            steady,
            quiet_imp,
            steady_imp,
            steady_summary,
        );
    }
}

/// Core steady predicates shared by [`ai_rests`] and
/// [`steady_candidate_or_local_ticks`]: everything in [`ai_rests`] except the
/// four self-contained local visual ticks (`unit_firing_counter`,
/// `voxel_recoil`, `flashing`, and `rocking`).
#[allow(clippy::too_many_arguments)]
fn ai_rests_core(
    entity: &GameEntity,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    slot: crate::sim::entity_store::EntitySlot,
    object: &ObjectType,
    frame: u32,
    rules: &RuleSet,
    bombed: bool,
) -> bool {
    let core = entities.core_at(slot);
    let health = core.health().current();
    health > 0
        && health <= object.strength
        && (health == object.strength
            || (!crate::sim::combat::veterancy::holds_self_heal(entity, object)
                && entity
                    .seldom
                    .crate_multipliers
                    .level(crate::sim::crates::UpgradeKind::Healing)
                    == 0))
        && !super::techno_ai::off_mission_clear_drops(
            entities.mission_at(slot),
            core.attack_target(),
            entities.passive_scan_at(slot),
        )
        && {
            let status = core.status();
            status.is_object_alive()
                && !status.in_limbo()
                && !status.is_dying()
                && !status.is_offline()
                && entity.active_tube().is_none()
                && entity.drain.is_idle()
                && !entity.needs_warp_ai(status)
        }
        && !entities.unit_death_counter_at(slot).running()
        && object.deploys_into.is_none()
        && object.ambient_sound.is_none()
        && entity
            .invulnerability()
            .is_none_or(|curtain| !curtain.updates(frame as i32))
        && !entity.berserk().is_active()
        && !entity.veterancy.rank_changed()
        && entity.charge_turret_rests(frame as i32, object, entities.rearm_timer_at(slot))
        && entity.door_rests()
        && entity.behind_anim().is_none()
        && !entity.is_falling_down()
        && !bombed
        && slave_managers.get(entity.stable_id()).is_none()
        && entity.capture_manager().is_none()
        && spawn_managers.get(entity.stable_id()).is_none()
        && entity.cloak().is_none()
        && !super::techno_ai_cloak::cloak_producer_ticks(entity, object, rules.ares())
        && !crate::sim::particles::spawn::damage_sparks_admit(core.health(), object, rules)
        && entity.passenger_role().cargo().is_none_or(|cargo| {
            cargo.passengers().iter().all(|id| {
                entities.get(*id).is_none_or(|rider| {
                    rider
                        .seldom
                        .crate_multipliers
                        .level(crate::sim::crates::UpgradeKind::Healing)
                        == 0
                })
            })
        })
}

/// Whether every step of the AI visit of `entity` (a Unit or Infantryman of
/// type `object`) but those [`Simulation::steady_ai_visit`] asks about finds
/// it off at `frame` and at every later frame while its state stays as it
/// is. The healer drops and the Behind indicator's Cell are asked apart
/// ([`Simulation::steady_candidate`]). A Gattling's sound step is not off,
/// but it writes no simulation state, and the count makes it
/// ([`steady_gattling_sound`]).
#[cfg(debug_assertions)]
fn ai_rests(
    entity: &GameEntity,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    slot: crate::sim::entity_store::EntitySlot,
    object: &ObjectType,
    frame: u32,
    rules: &RuleSet,
    bombed: bool,
) -> bool {
    ai_rests_core(
        entity,
        entities,
        slave_managers,
        spawn_managers,
        slot,
        object,
        frame,
        rules,
        bombed,
    ) && !entities.unit_firing_counter_at(slot).counting()
        && !crate::sim::rocking::updates(entity)
        && !entity.voxel_recoil_moves()
        && !entities.flashing_at(slot).counting()
}
