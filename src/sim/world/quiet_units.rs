//! Quiet units: a resting Unit's turn skips the steps that would only find
//! their state off (VERA-only, sim-scale; results unchanged).
//!
//! Most of an idle tank's turn reads its record only to learn that something
//! is off: no curtain tint, no drain, no rocking, no bomb or manager, no door
//! moving. Those fields sit all over the record, so each read loads another
//! cache line. After the object pass every unit is asked all of those
//! questions at once, side by side ([`quiet_candidate`],
//! [`super::steady_ai::mark_resting_after_pass`]); when all answer off, the store
//! marks the unit quiet. Every mutable hand-out clears the mark
//! (`EntityStore::wake_slot`), so while it is set the unit's state is what it
//! was when it was set, and only the frame moves on. Each answer in [`quiet_candidate`]
//! therefore still holds: it reads the unit's own state and type, and the
//! frame only where a later frame cannot turn it on again (a spent curtain
//! stays spent). A unit whose mark is still set is not asked
//! again.
//!
//! The skipping steps ask the live mark, so a step that writes the unit
//! earlier in the same turn makes the later ones run as before. Each names
//! this module where it asks.
//!
//! Only Units are marked, and only where no extension's unsorted per-visit
//! steps can run ([`Simulation::extension_steps_unsorted`]). Idle sleeping's
//! switch turns it on and off
//! ([`Simulation::sleep_idle_objects`]). A debug build checks [`quiet_candidate`] at the
//! start of every quiet turn.

use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
#[cfg(debug_assertions)]
use crate::sim::houses::Houses;
#[cfg(debug_assertions)]
use crate::sim::intern::StringInterner;
use crate::sim::movement::SpeedRules;
use crate::sim::world::idle_sleep::extension_ai_acts;

impl Simulation {
    /// Whether `id` is quiet now: its steps listed in [`rests`] may be
    /// skipped.
    #[inline]
    pub(crate) fn quiet(&self, id: u64) -> bool {
        self.substrate.entities.is_quiet(id)
    }
}

/// A quiet unit skips its body, movement and firing work. Only remember
/// disqualifiers that cannot disappear before the next write to the unit.
/// Clocks, effects and passengers must be checked again next frame.
pub(super) fn quiet_candidate(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    capture_managers: &crate::sim::capture_manager::CaptureManagerStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    miners: &crate::sim::miner::MinerStore,
    slot: crate::sim::entity_store::EntitySlot,
    entity: &GameEntity,
    object: &ObjectType,
    bombed: bool,
    frame: u32,
    rules: &RuleSet,
    speed: SpeedRules<'_>,
) -> super::steady_ai::Rest<bool> {
    use super::steady_ai::Rest;
    let status = entities.status_at(slot);
    let health = entities.health_at(slot);
    if object.is_gattling
        || object.turret_spins
        || object.idle_rate != 0
        || object.deploy_to_land
        || entities.attack_target_at(slot).target().is_some()
        || entity.navigation.nav_com().is_some()
        || health.current() != object.strength
        || !status.is_object_alive()
        || status.in_limbo()
        || status.is_dying()
        || entity.active_tube().is_some()
        || slave_managers.get(entity.stable_id()).is_some()
        || capture_managers.get(entity.stable_id()).is_some()
        || spawn_managers.get(entity.stable_id()).is_some()
        || entity.cloak().is_some()
        || entity.pending_entry().is_some()
        || entity.parasite().eater().is_some()
        || miners
            .get(entity.stable_id())
            .is_some_and(|miner| miner.harvesting())
        || extension_ai_acts(entity, health, object, rules)
    {
        return Rest::Blocked;
    }
    if !rests(entity, entities, slot, object, speed, frame, rules, bombed) {
        return Rest::Pending;
    }
    Rest::Ready(crate::sim::movement::motion_query::ground_process_rests(
        entity,
        entities.body_facing_at(slot),
        frame,
    ))
}

/// Debug builds: a quiet unit still rests as [`rests`] asks.
#[cfg(debug_assertions)]
pub(super) fn check_quiet(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    capture_managers: &crate::sim::capture_manager::CaptureManagerStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    miners: &crate::sim::miner::MinerStore,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    houses: &Houses,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    if !entities.is_quiet(id) {
        return;
    }
    let frame = binary_frame;
    let (slot, entity) = entities
        .get_in_hot_slot(id)
        .expect("a quiet unit is stored");
    let object = interner
        .object_type(entity.type_ref(), rules)
        .expect("a quiet unit has its type");
    let speed = SpeedRules::new(rules, interner, houses);
    assert!(
        matches!(
            quiet_candidate(
                entities,
                spawn_managers,
                capture_managers,
                slave_managers,
                miners,
                slot,
                entity,
                object,
                bombs.has_bomb(id),
                frame,
                rules,
                speed
            ),
            super::steady_ai::Rest::Ready(_)
        ),
        "quiet unit {id} ({}) no longer rests on frame {frame}",
        interner.resolve(entity.type_ref())
    );
}

/// Conditions a clock or another object can change between visits.
pub(super) fn rests(
    entity: &GameEntity,
    entities: &EntityStore,
    slot: crate::sim::entity_store::EntitySlot,
    object: &ObjectType,
    speed: SpeedRules<'_>,
    frame: u32,
    rules: &RuleSet,
    bombed: bool,
) -> bool {
    entity.category() == EntityCategory::Unit
        // The body counter again: the unit does not walk, so the move sound
        // sees no change, and it holds no move sound to count down.
        && !crate::sim::movement::motion_query::is_moving_now(
            entity,
            entities.body_facing_at(slot),
            speed,
            frame,
        )
        && !entities.move_sound_at(slot).is_active()
        && !entity.needs_warp_ai(entities.status_at(slot))
        && !entities.unit_death_counter_at(slot).running()
        // Both drain steps.
        && entity.drain.is_idle()
        // The tint step: no curtain, or a spent one at stage 0.
        && entity
            .invulnerability()
            .is_none_or(|curtain| !curtain.updates(frame as i32))
        // The promotion sample, rocking, recoil and the door clock.
        && !entity.veterancy.rank_changed()
        && !crate::sim::rocking::updates(entity)
        && !entity.voxel_recoil_moves()
        && entity.door_rests()
        // The Behind indicator off a hiding cell.
        && entity.behind_anim().is_none()
        // ObjectClass::AI's fall block, the locomotor's admission and
        // FootClass::AI's fall edge.
        && !entity.is_falling_down()
        && !entity.falling_edge_pending()
        // The locomotor's owed destination setter and the NavCom stop.
        && !entity.navigation.destination_setter_owed()
        // The bomb, the managers and the cloak steps.
        && !bombed
        && !super::techno_ai_cloak::cloak_producer_ticks(entity, object, rules.ares())
        // The common stage clock.
        && entities.stage_at(slot).rests()
        // FootClass::AI's idle-entry latch clear.
        && entity.mission_leaf.foot_idle_entry_latch() == 0
        // The fire visit's Facing slot has nothing to do.
        && super::unit_post::facing_rests(
            entity,
            entities.body_facing_at(slot),
            entities.turret_rotation_latch_at(slot),
            object.turret_rot,
            frame,
            rules.ra2(),
        )
        // VERA's Extra Upgrade Crates: the self-heal step heals passengers
        // that took a Healing crate.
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
