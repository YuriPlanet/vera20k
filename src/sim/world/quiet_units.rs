//! Quiet units: a resting Unit's turn skips the steps that would only find
//! their state off (VERA-only, sim-scale; results unchanged).
//!
//! Most of an idle tank's turn reads its record only to learn that something
//! is off: no curtain tint, no drain, no rocking, no bomb or manager, no door
//! moving. Those fields sit all over the record, so each read loads another
//! cache line. After the object pass every unit is asked all of those
//! questions at once, side by side ([`rests`],
//! [`Simulation::mark_resting_after_pass`]); when all answer off, the store
//! marks the unit quiet. Every mutable hand-out clears the mark
//! (`EntityStore::wake_slot`), so while it is set the unit's state is what it
//! was when it was set, and only the frame moves on. Each answer in [`rests`]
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
//! ([`Simulation::sleep_idle_objects`]). A debug build checks [`rests`] at the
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
use crate::sim::world::idle_sleep::{IdleSleep, extension_ai_acts};

impl Simulation {
    /// Whether `id` is quiet now: its steps listed in [`rests`] may be
    /// skipped.
    #[inline]
    pub(crate) fn quiet(&self, id: u64) -> bool {
        self.substrate.entities.is_quiet(id)
    }
}

/// Whether `id` goes quiet: the quiet gates and [`rests`] hold for the
/// state the pass left it in. `Some(true)` when its ground Process rests
/// too (`motion_query::ground_process_rests`), `None` when it stays
/// loud. Read-only, so [`Simulation::mark_resting_after_pass`] may ask
/// every object side by side before it publishes the marks.
pub(super) fn quiet_candidate(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    miners: &crate::sim::miner::MinerStore,
    slot: crate::sim::entity_store::EntitySlot,
    entity: &GameEntity,
    object: &ObjectType,
    bombs: &crate::sim::bomb::BombList,
    idle_sleep: &IdleSleep,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    speed: SpeedRules<'_>,
) -> Option<bool> {
    if !idle_sleep.is_on()
        || entities.category_at(slot) != EntityCategory::Unit
        || entities.is_quiet_at(slot)
        || entities.is_quiet_impossible_at(slot)
    {
        return None;
    }
    let frame = binary_frame;
    rests(
        entity,
        entities,
        slave_managers,
        spawn_managers,
        miners,
        slot,
        object,
        speed,
        frame,
        rules,
        bombs.has_bomb(id),
    )
    .then(|| {
        crate::sim::movement::motion_query::ground_process_rests(
            entity,
            entities.body_facing_at(slot),
            frame,
        )
    })
}

/// Whether `entity` (a Unit of type `object`) cannot become quiet until a
/// future mutation to its own record (which clears `QUIET_IMPOSSIBLE` via
/// `wake_slot`), so [`super::steady_ai::mark_resting_after_pass`] can skip
/// loading its cold record on subsequent ticks while it remains steady.
///
/// Only checks immutable type flags, entity fields a hand-out clears, and the
/// slave manager record, whose appearance or removal wakes the entity; never
/// time-dependent fields or other external stores such as `bombs`.
pub(super) fn quiet_impossible(
    entity: &GameEntity,
    core: crate::sim::entity_store::HotCore,
    object: &ObjectType,
    rules: &RuleSet,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    miners: &crate::sim::miner::MinerStore,
) -> bool {
    let status = core.status();
    let health = core.health();
    object.is_gattling
        || object.turret_spins
        || object.idle_rate != 0
        || object.deploy_to_land
        || core.attack_target().target().is_some()
        || entity.navigation.nav_com().is_some()
        || health.current() != object.strength
        || !status.is_object_alive()
        || status.in_limbo()
        || status.is_dying()
        || entity.active_tube().is_some()
        || slave_managers.get(entity.stable_id()).is_some()
        || entity.capture_manager().is_some()
        || spawn_managers.get(entity.stable_id()).is_some()
        || entity.cloak().is_some()
        || entity.pending_entry().is_some()
        || entity.parasite().eater().is_some()
        || miners
            .get(entity.stable_id())
            .is_some_and(|miner| miner.harvesting())
        || extension_ai_acts(entity, health, object, rules)
}

/// Debug builds: a quiet unit still rests as [`rests`] asks.
#[cfg(debug_assertions)]
pub(super) fn check_quiet(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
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
        rests(
            entity,
            entities,
            slave_managers,
            spawn_managers,
            miners,
            slot,
            object,
            speed,
            frame,
            rules,
            bombs.has_bomb(id)
        ),
        "quiet unit {id} ({}) no longer rests on frame {frame}",
        interner.resolve(entity.type_ref())
    );
}

/// Whether every step a quiet turn skips finds `entity` (a Unit of type
/// `object`) off at `frame` and at every later frame while its state stays
/// as it is.
///
/// The type's facts come first, then what a fighting, moving or hurt unit
/// fails, so a unit that cannot go quiet answers after a few reads (every
/// term only reads, so the order changes no answer).
pub(crate) fn rests(
    entity: &GameEntity,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    miners: &crate::sim::miner::MinerStore,
    slot: crate::sim::entity_store::EntitySlot,
    object: &ObjectType,
    speed: SpeedRules<'_>,
    frame: u32,
    rules: &RuleSet,
    bombed: bool,
) -> bool {
    let ai = entities.ai_columns();
    let ares = rules.ares();
    let health = ai.health(slot);
    entity.category() == EntityCategory::Unit
        && !extension_ai_acts(entity, health, object, rules)
        // The fire visit (`UnitClass::AI @ 0x007365E1`, `0x007365E8`): no
        // Gattling stage to wind down and no spinning turret.
        && !object.is_gattling
        && !object.turret_spins
        // FootClass::AI's body counter (`0x004DA886..0x004DAA01`): no idle
        // frames to count.
        && object.idle_rate == 0
        && !object.deploy_to_land
        // The fire visit again: no target and no NavCom.
        && ai.attack_target(slot).target().is_none()
        && entity.navigation.nav_com().is_none()
        // Both self-heal steps leave an object at its type's Strength.
        && health.current() == object.strength
        // The body counter again: the unit does not walk, so the move sound
        // sees no change, and it holds no move sound to count down.
        && !crate::sim::movement::motion_query::is_moving_now(
            entity,
            ai.body_facing(slot),
            speed,
            frame,
        )
        && !ai.move_sound(slot).is_active()
        && {
            let status = ai.status(slot);
            status.is_object_alive()
                && !status.in_limbo()
                && !status.is_dying()
                // The prologue also advances an erase head when the tank can act.
                && !entity.needs_warp_ai(status)
        }
        // The tube tests (`UnitClass::AI @ 0x007360C0`) and the death count
        // (`0x0073635B`).
        && entity.active_tube().is_none()
        && !ai.unit_death_counter(slot).running()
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
        && slave_managers.get(entity.stable_id()).is_none()
        && entity.capture_manager().is_none()
        && spawn_managers.get(entity.stable_id()).is_none()
        && entity.cloak().is_none()
        && !super::techno_ai_cloak::cloak_producer_ticks(entity, object, ares)
        // The common stage clock.
        && ai.stage(slot).rests()
        // FootClass::AI's idle-entry latch clear.
        && entity.mission_leaf.foot_idle_entry_latch() == 0
        // FootClass::AI's pending entry and the eater's ParasiteClass AI.
        && entity.pending_entry().is_none()
        && entity.parasite().eater().is_none()
        // UnitClass::AI's harvesting clear.
        && miners
            .get(entity.stable_id())
            .is_none_or(|miner| !miner.harvesting())
        // The fire visit's Facing slot has nothing to do.
        && super::unit_post::facing_rests(
            entity,
            ai.body_facing(slot),
            ai.turret_rotation_latch(slot),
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
