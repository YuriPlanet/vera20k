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
//!   allied with the target's and no bot holds its `Forces`;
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
//! After the object pass every Unit and Infantryman is asked [`Resting::ai_rests`]
//! ([`mark_resting_after_pass`]), and whether a trigger
//! has given the object a sound for `ObjectClass::AI`'s sound block
//! (`0x005F3E78`); when it rests without one, the store marks it steady.
//! Every mutable hand-out clears the mark, and so does a new sound
//! (`ObjectClass::Set_Custom_Sound` wakes the object), so while it is set
//! the object's state is what it was then and [`Resting::ai_rests`] still holds: it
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
use crate::sim::entity_store::{EntitySlot, EntityStore, RestDecision, RestState as Rest};
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionId;
use crate::sim::occupancy::HiddenOccupationGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::idle_sleep::{IdleSleep, extension_ai_acts};
use crate::sim::world::quiet_units::quiet_candidate;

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
        if !self.substrate.entities.is_steady(id) || self.unit_voice_visit_interest.contains(&id) {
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
            let view = self.actor_view(rules, &dummy, ctx.overlay_registry, false);
            steady_visit(&view, slot, entity, true, counted_recover, target_check).is_none()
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
            .recover_estimated_health(id, None, self.session.binary_frame())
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

/// Return the dependencies of a counted visit. A due action that
/// needs the full mission turn returns None. Workers plan the timers
/// separately and leave any pending voice work to the commit.
pub(super) fn steady_visit(
    view: &super::parallel_ai::ActorView<'_>,
    slot: EntitySlot,
    entity: &GameEntity,
    check_timers: bool,
    counted_recover: bool,
    target_check: bool,
) -> Option<super::techno_ai::TargetWatch> {
    use super::techno_ai::{
        TargetWatch, house_heals, illegal_target_drop_frame, illegal_target_drops, retained_target,
        target_reach_acts, target_reach_asks,
    };
    let world = &view.world;
    let id = entity.stable_id();
    let frame = world.session.binary_frame();
    let core = world.entities.core_at(slot);
    if world.bombs.has_bomb(id)
        || (check_timers && world.entities.mission_handler_due_at(slot, frame))
        || (!counted_recover
            && world
                .entities
                .estimated_health_at(slot)
                .recovers(core.health().current(), frame))
        || (check_timers && passive_block_due(view, slot, entity))
    {
        return None;
    }
    let mut watch = TargetWatch::default();
    if let Some(target) = core.attack_target().target() {
        if illegal_target_drop_frame(frame)
            && (!target_check
                || illegal_target_drops(
                    world.occupancy,
                    world.entities,
                    world.spawn_managers,
                    world.bombs,
                    world.voxel_anims,
                    world.interner,
                    world.terrain_objects,
                    world.session,
                    view.fog,
                    world.alliances,
                    world.active_wave_links,
                    world.houses,
                    world.terrain,
                    world.overlays,
                    world.power_states,
                    id,
                    view.rules,
                ))
        {
            return None;
        }
        watch = retained_target(
            world.playfield_bounds,
            world.entities,
            world.interner,
            world.type_tech_levels,
            world.session,
            world.alliances,
            world.houses,
            view.ext_modules,
            world.terrain,
            target,
            entity,
            view.rules,
        )?;
        if target_reach_asks(world.teams, id, entity) {
            watch.owner_only = false;
            if target_reach_acts(
                world.playfield_bounds,
                world.playfield_size_height,
                world.entities,
                world.voxel_anims,
                world.interner,
                world.terrain_objects,
                world.session,
                world.teams,
                world.zone_grid,
                world.terrain,
                target,
                entity,
                view.rules,
            ) {
                return None;
            }
        }
    }
    if (view.healing.due()
        && world
            .interner
            .object_type(entity.type_ref(), view.rules)
            .is_none_or(|object| {
                (view.healing.personal
                    && crate::sim::combat::veterancy::needs_self_heal(
                        entity,
                        core.health(),
                        object,
                    ))
                    || (view.healing.house
                        && house_heals(
                            world.interner,
                            world.session,
                            world.houses,
                            world.alliances,
                            entity,
                            core.health(),
                            object,
                            frame,
                            view.rules,
                        ))
            }))
        || (world.entities.mission_at(slot).queued() != MissionId::NONE
            && crate::sim::mission::authority::queued_mission_commences(
                world.occupancy,
                world.entities,
                view.miners,
                world.interner,
                world.houses,
                world.terrain,
                frame,
                id,
                view.rules,
            ))
    {
        return None;
    }
    Some(watch)
}

/// A sleeping or steady actor only acts when its scan timer is due.
pub(super) fn passive_block_due(
    view: &super::parallel_ai::ActorView<'_>,
    slot: EntitySlot,
    entity: &GameEntity,
) -> bool {
    view.world
        .entities
        .passive_scan_at(slot)
        .timer()
        .due(view.world.session.binary_frame())
        && super::techno_ai::passive_block_acts(view, slot, entity)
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
    expected_hot.mission_mut().count_ai_visit();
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
pub(super) const LOCAL_TICK_CHARGE: u8 = 1 << 4;

/// The turn planner and the end-of-pass cache ask the same question.
/// Only the planner can also run the local visual updates.
struct Resting<'a> {
    hidden_occupation: &'a HiddenOccupationGrid,
    spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    slave_managers: &'a crate::sim::slave_manager::SlaveManagerStore,
    bombs: &'a crate::sim::bomb::BombList,
    interner: &'a StringInterner,
    terrain_objects: &'a TerrainObjectStore,
    object_custom_sounds: &'a std::collections::BTreeMap<u64, SoundReference>,
    terrain: Option<&'a ResolvedTerrainGrid>,
    rules: &'a RuleSet,
    frame: u32,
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
    let Some(&state) = entities.rocking_at(slot) else {
        return false;
    };
    let mut copy = state;
    let body_facing = entities.body_facing_at(slot).current(frame);
    let inputs = crate::sim::rocking::RockingUpdateInputs {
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
    !crate::sim::rocking::advance_state(&mut copy, inputs)
}

/// Called for a unit or infantryman without a cached decision. A zero
/// mask allows a steady mark. Other masks carry local animation work
/// for this visit only. Returning None leaves the full visit to the caller.
pub(super) fn planned_local_ticks(
    view: &super::ActorView<'_>,
    slot: EntitySlot,
    entity: &GameEntity,
    object: &ObjectType,
    type_handle: crate::rules::ruleset::TypeHandle,
) -> Option<u8> {
    let entities = view.world.entities;
    let session = view.world.session;
    if !view.idle_sleep_on
        || session.uses_local_player_shroud()
        || !session.rule_policy().allows_idle_object_sleep()
    {
        return None;
    }
    let frame = session.binary_frame();
    let rest = Resting {
        hidden_occupation: view.hidden_occupation,
        spawn_managers: view.world.spawn_managers,
        slave_managers: view.slave_managers,
        bombs: view.world.bombs,
        interner: view.world.interner,
        terrain_objects: view.world.terrain_objects,
        object_custom_sounds: view.object_custom_sounds,
        terrain: view.world.terrain,
        rules: view.rules,
        frame,
    };
    let Rest::Ready(local_ticks) = rest.ai_rests(entities, slot, entity, object) else {
        return None;
    };
    if local_ticks == 0 {
        return Some(0);
    }
    if view.check_sleep
        || (local_ticks & LOCAL_TICK_FIRING_COUNTER != 0
            && !entity.category().is_unit())
    {
        return None;
    }
    if local_ticks & LOCAL_TICK_ROCKING != 0
        && !rocking_local_tick_safe(
            entity,
            entities,
            slot,
            object,
            type_handle,
            frame,
            view.rules,
        )
    {
        return None;
    }
    Some(local_ticks)
}

impl Resting<'_> {
    /// A unit may run its counters alone while the gates below hold.
    /// Keep a negative result only for facts whose writers wake this unit.
    #[inline]
    fn ai_rests(
        &self,
        entities: &EntityStore,
        slot: EntitySlot,
        entity: &GameEntity,
        object: &ObjectType,
    ) -> Rest<u8> {
        let core = entities.core_at(slot);
        let status = core.status();
        let hp = core.health();
        let health = hp.current();
        let id = entity.stable_id();
        if object.deploys_into.is_some()
            || object.ambient_sound.is_some()
            || extension_ai_acts(entity, hp, object, self.rules)
            || health <= 0
            || health > object.strength
            || (health < object.strength
                && ((self.rules.ares()
                    && crate::sim::combat::veterancy::holds_self_heal(entity, object))
                    || entity
                        .seldom
                        .crate_multipliers
                        .level(crate::sim::crates::UpgradeKind::Healing)
                        != 0))
            || !status.is_object_alive()
            || status.in_limbo()
            || status.is_dying()
            || entities.active_tube_at(slot).is_some()
            || status.is_offline()
            || !entity.drain.is_idle()
            || entity.needs_warp_ai(status)
            || entities.berserk_is_active_at(slot)
            || entity.veterancy.rank_changed()
            || entities.rare_links_at(slot).behind_anim.is_some()
            || entity.is_falling_down()
            || self.slave_managers.get(id).is_some()
            || entity.capture_manager().is_some()
            || self.spawn_managers.get(id).is_some()
            || entities.cloak(id).is_some()
            || super::techno_ai_cloak::cloak_producer_ticks(
                entity,
                entities.cloak(id),
                object,
                self.rules.ares(),
            )
            || crate::sim::particles::spawn::damage_sparks_admit(hp, object, self.rules)
        {
            return Rest::Blocked;
        }
        let frame = self.frame as i32;
        if (!self.object_custom_sounds.is_empty() && self.object_custom_sounds.contains_key(&id))
            || self.bombs.has_bomb(id)
            || entities.unit_death_counter_at(slot).running()
            || super::techno_ai::off_mission_clear_drops(
                entities.mission_at(slot),
                core.attack_target(),
                entities.passive_scan_at(slot),
            )
            || entities
                .invulnerability_at(slot)
                .is_some_and(|curtain| curtain.updates(frame))
            || !entity.door_rests()
            || entity.passenger_role().cargo().is_some_and(|cargo| {
                cargo.passengers().iter().any(|rider| {
                    entities.get(*rider).is_some_and(|e| {
                        e.seldom
                            .crate_multipliers
                            .level(crate::sim::crates::UpgradeKind::Healing)
                            != 0
                    })
                })
            })
            || (core.attack_target().target().is_some()
                && super::techno_ai::combat_damage_heals(
                    entities,
                    self.interner,
                    entity,
                    object,
                    self.rules,
                ))
            || super::techno_ai::behind_indicator_coord(
                self.hidden_occupation,
                entities,
                self.terrain_objects,
                self.terrain,
                id,
                entity,
                object,
            )
            .and_then(super::techno_ai::behind_indicator_cell)
            .is_some_and(|(x, y)| self.hidden_occupation.count(x, y) != 0)
        {
            return Rest::Pending;
        }
        let mut ticks = 0;
        if !entity.charge_turret_rests(frame, object, entities.rearm_timer_at(slot)) {
            ticks |= LOCAL_TICK_CHARGE;
        }
        if entities.unit_firing_counter_at(slot).counting() {
            ticks |= LOCAL_TICK_FIRING_COUNTER;
        }
        if entities.flashing_at(slot).counting() {
            ticks |= LOCAL_TICK_FLASHING;
        }
        if entities.voxel_recoil_moves_at(slot) {
            ticks |= LOCAL_TICK_VOXEL_RECOIL;
        }
        if entities.rocking_updates_at(slot) {
            ticks |= LOCAL_TICK_ROCKING;
        }
        Rest::Ready(ticks)
    }

    fn marks(
        &self,
        entities: &EntityStore,
        slot: EntitySlot,
        check_quiet: bool,
        check_steady: bool,
        miners: &crate::sim::miner::MinerStore,
        speed: crate::sim::movement::SpeedRules<'_>,
    ) -> Option<RestDecision> {
        let core = entities.core_at(slot);
        let status = core.status();
        let dead = core.health().current() <= 0
            || !status.is_object_alive()
            || status.in_limbo()
            || status.is_dying();
        let targeted = core.attack_target().target().is_some();
        let mut mark = RestDecision::default();
        if check_quiet && (dead || targeted) {
            mark.quiet = Rest::Blocked;
        }
        if dead || (!check_steady && targeted) {
            if check_steady {
                mark.steady = Rest::Blocked;
            }
            return Some(mark);
        }
        let entity = entities.get_slot(slot)?;
        let object = self.interner.object_type(entity.type_ref(), self.rules)?;
        if check_quiet && !targeted {
            mark.quiet = quiet_candidate(
                entities,
                self.spawn_managers,
                self.slave_managers,
                miners,
                slot,
                entity,
                object,
                self.bombs.has_bomb(entity.stable_id()),
                self.frame,
                self.rules,
                speed,
            );
        }
        if check_steady {
            mark.steady = match self.ai_rests(entities, slot, entity, object) {
                Rest::Blocked => Rest::Blocked,
                Rest::Ready(0) => Rest::Ready(()),
                Rest::Pending | Rest::Ready(_) => Rest::Pending,
            };
        }
        Some(mark)
    }
}

/// Publish the marks from the state the next turn will read. Only a
/// mutable visit can invalidate a persistent mark. Each such visit wakes
/// the actor. Sleep still belongs to the turn that saw the owner's power.
#[allow(clippy::too_many_arguments)]
pub(super) fn mark_resting_after_pass(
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
    let allow_steady =
        !session.uses_local_player_shroud() && session.rule_policy().allows_idle_object_sleep();
    let speed = crate::sim::movement::SpeedRules::new(rules, interner, houses);
    let view = Resting {
        hidden_occupation,
        spawn_managers,
        slave_managers,
        bombs,
        interner,
        terrain_objects,
        object_custom_sounds,
        terrain,
        rules,
        frame: session.binary_frame(),
    };
    entities.refresh_resting_marks(allow_steady, |entities, slot, quiet, steady| {
        view.marks(entities, slot, quiet, steady, miners, speed)
    });
}
