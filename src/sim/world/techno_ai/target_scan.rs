//! The target scan every Techno shares, and its gates:
//! - `TechnoClass::Retaliate_And_Scan @ 0x00709820` (vt+0x39C), the one
//!   scanner: the passive block calls it with mask 1, `FootClass::
//!   Mission_AreaGuard` with mask 2 (`0x004D6F06`) and `FootClass::
//!   Mission_Hunt` with mask 0 (`0x004D5392`);
//! - `TechnoClass::PassiveAcquireGate @ 0x00709290` and
//!   `TechnoClass::CanAcquireTarget @ 0x007091D0`;
//! - the passive block of `TechnoClass::AI_Update` (`0x006FA65A..0x006FA6EE`).
//!
//! A scan keeps the target it holds unless its own earlier scan installed it
//! (`+0x50C`) and GetFireError now answers ILLEGAL, CANT without a
//! SpawnManager, or RANGE. With no target left it asks Greatest_Threat and
//! assigns the pick. Nothing else retargets: a kill clears the killers'
//! targets through pointer expiry, and the next passive scan picks again.
//!
//! Native execution: `tools/spatial_oracle/techno_target_scan.py` runs the
//! original `0x00709820` with supplied callees; [`tests`] replays every row
//! (callee order and arguments, the draw, the timer, the target, the flag and
//! the estimate debit). `tools/spatial_oracle/passive_acquire_gate.py` runs
//! the original gate with CanAcquireTarget, which [`tests`] compares through
//! the production gate.

use super::ObjectAiCtx;
use super::scan_batch::ScanCall;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::targeting_delay::TargetingDelayKind;
use crate::rules::weapon_type::WeaponType;
use crate::sim::bomb::BombList;
use crate::sim::capture_manager::capture_manager_is_full;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::fire_error_world::FireSubject;
use crate::sim::combat::greatest_threat::ScanWorld;
use crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld;
use crate::sim::combat::{ScanMission, TargetKind, combat_weapon};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::ScanBatch;
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::planning::PlanningState;
use crate::sim::world::planning::planning_has_remaining_nodes;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::techno_ai::scan_batch::take_batched_scan;
use crate::sim::world::world_spawn::entity_object_type;

pub(crate) use vera20k_sim_world::sim::world::passive_scan_state::PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES;
pub use vera20k_sim_world::sim::world::passive_scan_state::PassiveScan;

/// Committed mission id of Area Guard (`+0xAC == 0xB`, `0x0070983A`).
const AREA_GUARD_MISSION: i32 = 0xB;

/// What `Retaliate_And_Scan` asks of its object, in the order it asks.
pub(super) trait ScanHost {
    /// A weapon GetWeapon (vt+0x3F8) returned.
    type Weapon: Copy;

    /// `Frame` (`0x00A8ED84`).
    fn frame(&self) -> i32;
    /// `+0x4FC`, the last-scan frame.
    fn set_last_scan_frame(&mut self, frame: i32);
    /// The committed mission (`+0xAC`) is Area Guard.
    fn committed_area_guard(&self) -> bool;
    /// Scenario `RandomRanged(min, max)`.
    fn random_ranged(&mut self, min: i32, max: i32) -> i32;
    /// The cadence the targeting timer re-arms with: the stock
    /// `[General] GuardAreaTargetingDelay=` (`Rules+0xE04`, Area Guard) or
    /// `NormalTargetingDelay=` (`Rules+0xE08`), unless a Phobos per-side or
    /// per-type `…TargetingDelay=` key overrides it.
    fn targeting_delay(&self, area_guard: bool) -> i32;
    /// The targeting timer (`+0x180` start, `+0x188` duration).
    fn arm_targeting_timer(&mut self, start: i32, duration: i32);
    /// `+0x2B4`.
    fn target(&self) -> Option<TargetKind>;
    /// `+0x50C`: the current target came from this object's passive scan.
    fn passively_acquired(&self) -> bool;
    /// SelectWeapon (vt+0x2E4).
    fn select_weapon(&mut self, target: Option<TargetKind>) -> i32;
    /// GetFireError (vt+0x3C0) with the range test.
    fn fire_error(&mut self, target: Option<TargetKind>, weapon: i32) -> FireError;
    /// A SpawnManager (`+0x2D0`).
    fn has_spawn_manager(&self) -> bool;
    /// `SpawnManagerClass::ClearAllTargets @ 0x006B7BB0`.
    fn clear_spawn_targets(&mut self);
    /// Assign_Target (vt+0x3C8).
    fn assign_target(&mut self, target: Option<TargetKind>);
    /// Phobos `AutoTargetOwnPosition`: the target forced before held-target
    /// checks and Greatest_Threat; `None` runs the stock scan.
    fn auto_target_own_position(&self) -> Option<TargetKind> {
        None
    }
    /// The scan's `pick` once assigned: another target, or none, where a Wasm
    /// module's `TargetChanged` decision may replace it.
    fn settled_pick(&self, pick: TargetKind) -> Option<TargetKind> {
        Some(pick)
    }
    /// Greatest_Threat (vt+0x3C4) with this mask around the scan anchor.
    fn greatest_threat(&mut self, mask: ScanMission) -> Option<TargetKind>;
    /// The type's `DistributedFire=` (`+0x6B0`, through vt+0x84).
    fn distributed_fire(&mut self) -> bool;
    /// `TechnoClass::DistributeFire @ 0x00709550`.
    fn distribute_fire(&mut self);
    /// GetWeapon (vt+0x3F8)'s WeaponType at this index.
    fn weapon(&mut self, index: i32) -> Option<Self::Weapon>;
    /// The weapon's projectile has `Inaccurate=` (BulletType `+0x2A2`).
    fn inaccurate(&self, weapon: Self::Weapon) -> bool;
    /// The object is a Techno (AbstractFlags `+0x14` bit 0).
    fn is_techno(&self, target: TargetKind) -> bool;
    /// `TechnoClass::EstimateDamage @ 0x006FDB80`.
    fn estimated_damage(&mut self, target: TargetKind, weapon: Self::Weapon) -> i32;
    /// `SUB [target+0x70], amount` (`0x007099B5`).
    fn debit(&mut self, target: TargetKind, amount: i32);
}

/// `TechnoClass::Retaliate_And_Scan @ 0x00709820(coords, mask)`:
/// 1. stamp `+0x4FC`, then one unconditional Scenario `RandomRanged(0, 2)`
///    and the targeting timer `{Frame, delay + draw}`, the delay by the
///    committed mission (`0x0070982E..0x007098B6`); with Phobos on, the delay
///    is the per-side or per-type key for the mission mode instead of the
///    stock `[General]` one (`Phobos Hooks.Targeting.cpp`); with a Phobos
///    `AutoTargetOwnPosition=` type, `Assign_Target` is given the object's
///    own cell or the object itself and the scan returns whether that target
///    is held (`Hooks.TargetEvaluation.cpp:8-25`, hook `0x7098B9`);
/// 2. a target the passive scan installed is dropped on ILLEGAL (5), CANT (6)
///    or RANGE (8); CANT with a SpawnManager clears the spawns' targets and
///    keeps it (`0x007098B9..0x00709912`);
/// 3. with no target: Greatest_Threat, then `DistributedFire=` hands off to
///    `DistributeFire` and returns; otherwise the pick is assigned and, for a
///    Techno pick and an accurate weapon, its estimate is debited
///    (`0x00709918..0x007099B5`);
/// 4. returns whether a target is held (`0x007099B8..0x007099C4`). It never
///    writes `+0x50C`; its passive caller does.
pub(super) fn retaliate_and_scan<H: ScanHost>(host: &mut H, mask: ScanMission) -> bool {
    let frame = host.frame();
    host.set_last_scan_frame(frame);
    let area_guard = host.committed_area_guard();
    let draw = host.random_ranged(0, 2);
    let duration = host.targeting_delay(area_guard).wrapping_add(draw);
    host.arm_targeting_timer(frame, duration);

    if let Some(target) = host.auto_target_own_position() {
        host.assign_target(Some(target));
        return host.target().is_some();
    }

    if host.target().is_some() && host.passively_acquired() {
        let weapon = host.select_weapon(host.target());
        match host.fire_error(host.target(), weapon) {
            FireError::Cant if host.has_spawn_manager() => host.clear_spawn_targets(),
            FireError::Cant | FireError::Illegal | FireError::Range => host.assign_target(None),
            _ => {}
        }
    }

    if host.target().is_none() {
        let pick = host.greatest_threat(mask);
        if host.distributed_fire() {
            host.distribute_fire();
            return host.target().is_some();
        }
        if pick.is_some() {
            host.assign_target(pick);
        }
        let weapon_index = host.select_weapon(host.target());
        let techno_pick = pick
            .and_then(|pick| host.settled_pick(pick))
            .filter(|pick| host.is_techno(*pick));
        let weapon = host.weapon(weapon_index);
        if let (Some(pick), Some(weapon)) = (techno_pick, weapon)
            && !host.inaccurate(weapon)
        {
            let amount = host.estimated_damage(pick, weapon);
            host.debit(pick, amount);
        }
    }
    host.target().is_some()
}

/// Run the scan for `id` with the caller's mask literal.
pub(crate) fn scan(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    mask: ScanMission,
    ctx: &mut ObjectAiCtx<'_>,
    scan_coord: Option<[i32; 3]>,
) -> bool {
    if !sim.substrate.entities.contains(id) {
        return false;
    }
    // Kratos `Wreck` (`kratos_freeze`): a frozen object neither scans for a
    // target nor retaliates, the target half of `OnUpdate_Freeze`'s clear.
    if rules.kratos()
        && sim.substrate.entities.get(id).is_some_and(|entity| {
            entity.kratos_ae_frozen()
                || entity_object_type(&sim.interner, entity, rules)
                    .is_some_and(|object| object.kratos_freeze().frozen())
        })
    {
        return false;
    }
    retaliate_and_scan(
        &mut WorldScan {
            sim,
            rules,
            id,
            ctx: ctx.reborrow(),
            scan_coord,
        },
        mask,
    )
}

/// The passive block of `TechnoClass::AI_Update` (`0x006FA65A..0x006FA6EE`),
/// after mission dispatch:
/// - only once the targeting timer has run out (a stopped timer counts as
///   run out only with a zero duration);
/// - an attack-mover (MegaMissionIsAttackMove, vt+0x4C4) runs its
///   Arrival_Target_Handler (vt+0x4CC) instead
///   ([`Simulation::foot_arrival_target_handler`], `0x006FA681..0x006FA695`);
/// - otherwise only on Move (2), Harvest (10) or Guard (5);
/// - then [`passive_target_acquire`]'s body, which the block inlines.
///
/// The block has no Health gate: an infantry corpse, still IsAlive, scans
/// too.
pub fn passive_acquire_step(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) {
    let Some((slot, entity)) = sim.substrate.entities.get_in_hot_slot(id) else {
        return;
    };
    if entity.category().is_aircraft()
        && attack_move_paused(
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            entity,
            sim.substrate.entities.status_at(slot).on_bridge(),
            rules,
        )
    {
        return;
    }
    let passive_scan = sim.substrate.entities.passive_scan_at(slot);
    let mission = sim.substrate.entities.mission_at(slot);
    match targeting_slot(entity, mission, passive_scan, sim.session.binary_frame()) {
        TargetingSlot::Skip => {}
        TargetingSlot::ArrivalHandler => sim.foot_arrival_target_handler(id, rules, ctx),
        TargetingSlot::PassiveAcquire => {
            passive_target_acquire(sim, id, rules, ctx);
        }
    }
}

/// Phobos `TechnoClass_Update_AttackMovePaused` (`0x6FA68B`): an extended
/// mission aircraft in attack-move enters the Arrival_Target_Handler arm only
/// while it is in the air with rounds. A docked or empty aircraft skips the
/// passive block, which keeps a loop-waypoint aircraft from searching at its
/// airport.
fn attack_move_paused(
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    rules: &RuleSet,
) -> bool {
    if !entity.category().is_aircraft() || !entity.seldom.mega_mission.is_attack_move() {
        return false;
    }
    let extended = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| {
            object.extended_aircraft_missions(rules.general.extended_aircraft_missions)
        });
    if !extended {
        return false;
    }
    let ammo = entity.ammo().map_or(0, |ammo| ammo.current());
    // A height lookup off the map updates the shared fallback cell, even when empty.
    let in_air =
        crate::sim::movement::air_movement::current_fly_height(entity, on_bridge, terrain) > 0;
    ammo == 0 || !in_air
}

/// Where the passive block goes ([`targeting_slot`]).
pub(super) enum TargetingSlot {
    /// The targeting timer still runs, or the mission is none of the three.
    Skip,
    /// An attack-mover's Arrival_Target_Handler.
    ArrivalHandler,
    /// [`passive_target_acquire`] on this mission.
    PassiveAcquire,
}

/// Where the passive block of `TechnoClass::AI_Update` goes for `entity` at
/// `now` ([`passive_acquire_step`]).
pub(super) fn targeting_slot(
    entity: &crate::sim::game_entity::GameEntity,
    mission: crate::sim::mission::MissionCom,
    passive_scan: PassiveScan,
    now: u32,
) -> TargetingSlot {
    if !passive_scan.timer().due(now) {
        return TargetingSlot::Skip;
    }
    targeting_slot_when_due(entity, mission)
}

/// [`targeting_slot`] once the targeting timer has run out.
fn targeting_slot_when_due(
    entity: &crate::sim::game_entity::GameEntity,
    mission: crate::sim::mission::MissionCom,
) -> TargetingSlot {
    if entity.seldom.mega_mission.is_attack_move() {
        return TargetingSlot::ArrivalHandler;
    }
    let mission = crate::sim::game_entity::GameEntity::passive_acquire_mission(mission);
    if !matches!(
        mission,
        MissionType::Move | MissionType::Guard | MissionType::Harvest
    ) {
        return TargetingSlot::Skip;
    }
    TargetingSlot::PassiveAcquire
}

/// Whether the passive block acts for this actor when its targeting timer runs out:
/// an attack-mover's arrival handler, or a scan [`passive_acquire_gate`]
/// admits. On Guard and Area Guard every term reads the actor's own state and
/// type and its owner's control, so it holds while those stay as they are
/// (`world::idle_sleep`).
pub(in crate::sim::world) fn passive_block_acts(
    view: &crate::sim::world::parallel_ai::ActorView<'_>,
    slot: crate::sim::entity_store::EntitySlot,
    entity: &crate::sim::game_entity::GameEntity,
) -> bool {
    let entities = view.world.entities;
    let mission = entities.mission_at(slot);
    match targeting_slot_when_due(entity, mission) {
        TargetingSlot::Skip => false,
        TargetingSlot::ArrivalHandler => true,
        TargetingSlot::PassiveAcquire => passive_scan_allowed(
            view,
            entity,
            mission,
            entities.attack_target_at(slot).target(),
        ),
    }
}

pub(super) fn passive_scan_allowed(
    view: &crate::sim::world::parallel_ai::ActorView<'_>,
    entity: &crate::sim::game_entity::GameEntity,
    mission: crate::sim::mission::MissionCom,
    target: Option<TargetKind>,
) -> bool {
    let world = &view.world;
    passive_acquire_gate(
        world.occupancy,
        world.entities,
        world.interner,
        world.terrain_objects,
        world.session,
        world.alliances,
        world.teams,
        world.houses,
        world.bombs,
        world.terrain,
        world.overlays,
        view.planning,
        entity,
        view.rules,
        crate::sim::game_entity::GameEntity::passive_acquire_mission(mission),
        target,
    )
}

/// `TechnoClass::Passive_Target_Acquire @ 0x00709480`: false unless
/// [`passive_acquire_gate`] passes (it reads the current mission itself);
/// then `+0x4FC = Frame`, the scan with mask 1, and `+0x50C = 1` when the scan
/// holds a target that differs from the one before it (`0x007094C8`).
/// Answers whether the scan holds a target. TeleportLocomotionClass's
/// TimerCheck (`0x00719C31`) calls it; AI_Update's passive block inlines the
/// same body.
pub(crate) fn passive_target_acquire(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> bool {
    let entities = &sim.substrate.entities;
    let Some((slot, entity)) = entities.get_in_hot_slot(id) else {
        return false;
    };
    let mission =
        crate::sim::game_entity::GameEntity::passive_acquire_mission(entities.mission_at(slot));
    let before = entities.attack_target_at(slot).target();
    if !passive_acquire_gate(
        &sim.substrate.occupancy,
        entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        &sim.bombs,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.planning,
        entity,
        rules,
        mission,
        before,
    ) {
        return false;
    }
    let now = sim.session.binary_frame();
    if let Some(scan) = sim.substrate.entities.passive_scan_mut(id) {
        scan.stamp_scan(now);
    }
    let (mask, scan_coord) = PASSIVE_SCAN;
    let held = scan(sim, id, rules, mask, ctx, scan_coord);
    if held
        && sim
            .substrate
            .entities
            .attack_target(id)
            .is_some_and(|tar| tar.target() != before)
        && let Some(scan) = sim.substrate.entities.passive_scan_mut(id)
    {
        scan.mark_acquired();
    }
    held
}

/// The passive block's scan (`TechnoClass::Retaliate_And_Scan @ 0x00709820`,
/// from Passive_Target_Acquire): the Guard mask around the object's own
/// coordinate. The serial block scans with it, the pass answers it side by
/// side, and Phase 1's plan reads and takes that answer.
const PASSIVE_SCAN: (ScanMission, Option<[i32; 3]>) = (ScanMission::Guard, None);

/// Pre-evaluated passive-scan commit plan built on a Phase 1 worker.
/// Covers both empty batched scans (no target held, batched scan found nothing)
/// and held-target timer re-arms (target kept without scanning).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sim::world) struct PlannedPassiveScan {
    /// The worker resolves the mission, side and any type override once.
    pub(in crate::sim::world) delay: i32,
    /// True when the empty scan must clear the retarget-after-stop latch.
    pub(in crate::sim::world) clears_retarget_after_stop: bool,
    /// True when the batched empty scan encountered an unblinking disguised
    /// candidate, requiring fallback if a disguise blink starts earlier in the pass.
    pub(in crate::sim::world) met_idle_disguise: bool,
    /// True when the unit already holds a target and only re-arms its passive
    /// targeting timer; false when consuming an empty batched scan result.
    pub(in crate::sim::world) requires_held_target: bool,
    /// True when `requires_held_target` and the target was passively acquired.
    pub(in crate::sim::world) passively_acquired: bool,
}

/// Plan a due passive block on a Phase 1 worker without committing any state.
/// Returns `Some(PlannedPassiveScan)` when the passive block only stamps the
/// last-scan frame, draws the targeting-delay jitter, re-arms the targeting
/// timer, and (at most) clears the retarget-after-stop latch.
pub(in crate::sim::world) fn plan_passive_scan(
    view: &crate::sim::world::parallel_ai::ActorView<'_>,
    slot: crate::sim::entity_store::EntitySlot,
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    scan_batch: Option<&super::scan_batch::ScanAnswer>,
) -> Option<PlannedPassiveScan> {
    let rules = view.rules;
    let world = &view.world;
    let entities = world.entities;
    if rules.kratos() || entity.seldom.mega_mission.is_attack_move() {
        return None;
    }
    if object.auto_target_own_position_enabled(rules.phobos()) {
        return None;
    }
    let id = entity.stable_id();
    let delay = || {
        resolved_targeting_delay(
            entities,
            world.interner,
            world.session,
            world.houses,
            rules,
            id,
            entities.mission_at(slot).current().raw() == AREA_GUARD_MISSION,
        )
    };
    match entities.attack_target_at(slot).target() {
        None => {
            let details = super::scan_batch::turn_scan_finds_nothing_details(
                scan_batch,
                id,
                PASSIVE_SCAN.0,
                PASSIVE_SCAN.1,
            )?;
            Some(PlannedPassiveScan {
                delay: delay(),
                clears_retarget_after_stop: details.foot_wrapper_entered
                    && entity.seldom.foot_retarget_after_stop.get(),
                met_idle_disguise: details.met_idle_disguise,
                requires_held_target: false,
                passively_acquired: false,
            })
        }
        Some(target) => {
            let acquired = entities.passive_scan_at(slot).acquired();
            if acquired {
                let selection_world = WeaponSelectionWorld {
                    houses: world.houses,
                    bombs: world.bombs,
                    occupancy: Some(world.occupancy),
                };
                let weapon = select_weapon(
                    entities,
                    world.interner,
                    world.terrain_objects,
                    world.alliances,
                    world.terrain,
                    world.overlays,
                    world.session.binary_frame(),
                    rules,
                    id,
                    Some(target),
                    Some(&selection_world),
                );
                let code = world
                    .fire_subject(rules, Some(view.fog), entity, object, target, weapon)
                    .fire_error(true);
                if matches!(
                    code,
                    FireError::Cant | FireError::Illegal | FireError::Range
                ) {
                    return None;
                }
            }
            Some(PlannedPassiveScan {
                delay: delay(),
                clears_retarget_after_stop: false,
                met_idle_disguise: false,
                requires_held_target: true,
                passively_acquired: acquired,
            })
        }
    }
}

/// The cadence this object's passive scan re-arms its targeting timer with.
///
/// Under Phobos, picks an attack-mover's key first, then Area Guard's, then
/// the normal one by whether the owner is human-controlled, with TechnoType
/// values overriding global `[General]` values. Without Phobos, falls back to
/// stock `NormalTargetingDelay=` / `GuardAreaTargetingDelay=`.
pub(in crate::sim::world) fn resolved_targeting_delay(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
    area_guard: bool,
) -> i32 {
    let general = &rules.general;
    if !rules.phobos() {
        return general.native_targeting_delay(if area_guard {
            TargetingDelayKind::GuardArea
        } else {
            TargetingDelayKind::Normal
        });
    }
    let kind = if crate::sim::mission::mega_mission::mega_mission(entities, id).is_attack_move() {
        TargetingDelayKind::AttackMove
    } else if area_guard {
        TargetingDelayKind::GuardArea
    } else {
        TargetingDelayKind::Normal
    };
    let human = entities
        .get(id)
        .is_some_and(|entity| owner_is_human(session, houses, entity.owner()));
    entities
        .get(id)
        .and_then(|entity| entity_object_type(interner, entity, rules))
        .and_then(|object| object.targeting_delay(kind, human))
        .unwrap_or_else(|| general.targeting_delay(kind, human))
}

/// Only the jitter draw and the local clock write need the ordered turn.
pub(in crate::sim::world) fn commit_planned_passive_scan(
    entities: &mut EntityStore,
    scenario_rng: &mut SimRng,
    #[cfg(any(test, feature = "test-support"))] scan_batch: &mut Option<ScanBatch>,
    #[cfg(not(any(test, feature = "test-support")))] _scan_batch: &mut Option<ScanBatch>,
    planned: PlannedPassiveScan,
    slot: crate::sim::entity_store::EntitySlot,
    frame: u32,
    id: u64,
) {
    let draw = scenario_rng.next_range_i32_inclusive(0, 2);
    entities.complete_steady_scan(
        slot,
        id,
        frame,
        planned.delay.wrapping_add(draw) as u32,
        planned.clears_retarget_after_stop,
    );
    #[cfg(any(test, feature = "test-support"))]
    if !planned.requires_held_target
        && let Some(batch) = scan_batch.as_mut()
    {
        batch.note_fast_used();
    }
}

/// `TechnoClass::PassiveAcquireGate @ 0x00709290`, in native order:
/// 1. a computer-owned Foot with no target, in a team whose TeamType is
///    `Aggressive=yes` and `Suicide=no`, passes on Move without
///    CanAcquireTarget (`0x0070929A..0x007092EC`);
/// 2. otherwise [`passive_scanner_type`] must pass;
/// 3. on Move, an eligible object parked on its NavCom's cell without
///    remaining planned nodes passes, and a
///    `BalloonHover=` object that is no Foot fails ([`parked_on_move`],
///    `0x00709301..0x007093D3`);
/// 4. `OpportunityFire=` (`+0x6AF`) passes (`0x007093D5`);
/// 5. any mission but Guard fails;
/// 6. on Guard, the weapon in slot `SprayAttack ? 0 : 1` (vt+0x3E4,
///    `0x0070DD70`) refuses when it has `AreaFire=` (`+0x150`) and
///    SelectWeapon picks that slot for the current target
///    (`0x007093F8..0x00709449`).
///
/// Native execution: `tools/spatial_oracle/passive_acquire_gate.py` runs the
/// original gate and CanAcquireTarget with supplied queries ([`tests`]).
fn passive_acquire_gate(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    bombs: &BombList,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    planning: &PlanningState,
    entity: &crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
    mission: MissionType,
    target: Option<TargetKind>,
) -> bool {
    let id = entity.stable_id();
    let is_foot = matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    );
    if mission == MissionType::Move
        && target.is_none()
        && is_foot
        && !owner_is_human(session, houses, entity.owner())
        && teams
            .member_team_type(id)
            .is_some_and(|team_type| !team_type.suicide && team_type.aggressive)
    {
        return true;
    }
    let Some(obj) = passive_scanner_type(entities, interner, session, houses, entity, rules) else {
        return false;
    };
    if mission == MissionType::Move
        && let Some(passes) = parked_on_move(terrain, planning, entity, obj, is_foot)
    {
        return passes;
    }
    if obj.opportunity_fire {
        return true;
    }
    if mission != MissionType::Guard {
        return false;
    }
    let (slot, _) = combat_weapon::deploy_weapon(entity, obj, rules);
    let area_fire =
        combat_weapon::get_weapon_against(entity, obj, slot, entities, rules, interner, target)
            .is_some_and(|weapon| weapon.area_fire);
    !(area_fire
        && select_weapon(
            entities,
            interner,
            terrain_objects,
            alliances,
            terrain,
            overlays,
            session.binary_frame(),
            rules,
            id,
            target,
            Some(&WeaponSelectionWorld {
                houses,
                bombs,
                occupancy: Some(occupancy),
            }),
        ) == slot)
}

/// The gate's Move arms (`0x00709301..0x007093D3`), for an object whose
/// NavCom (`+0x5A4`) is its own cell and that holds no waypoint-planning token
/// with nodes (`+0x514`, `0x00636DC0`): a `BalloonHover=` Foot (`+0xD6A`,
/// `0x00709317`) or a Unit whose type is `IsSimpleDeployer=` (`+0xE13`,
/// `0x00709394`) passes. That is a Rocketeer, Lunar infantryman, Kirov or
/// Siege Chopper parked where a Move order left it: native
/// `FootClass::Mission_Move @ 0x004D4200` keeps Move while the NavCom is set
/// (read from the body, not executed). A `BalloonHover=` object that is no
/// Foot fails the gate outright (`0x00709333`). The own cell is vt+0x1BC,
/// `ObjectClass::GetCell @ 0x005F6960` for every Foot class: the cell holding
/// the Location, which `position.rx`/`ry` name. Answers the gate's verdict, or
/// `None` to go on.
///
fn parked_on_move(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    planning: &PlanningState,
    entity: &crate::sim::game_entity::GameEntity,
    obj: &crate::rules::object_type::ObjectType,
    is_foot: bool,
) -> Option<bool> {
    // Each admitted arm calls +1BC independently, including its two ordered
    // physical Map queries. Comparing an already-retained NavCom pointer must
    // not itself look up/stamp Dummy again.
    let on_own_cell = || {
        let Some(terrain) = resolved_terrain else {
            // Bare fixtures without a map retain their coordinate projection.
            return entity.navigation.nav_com()
                == Some(crate::sim::components::NavTargetRef::cell(
                    entity.position.rx(),
                    entity.position.ry(),
                ));
        };
        let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let physical = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let cell = crate::sim::movement::ground_pose::query_object_cell(&query, physical);
        match entity.navigation.nav_com() {
            Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) => {
                use crate::map::cell_index::NativeCellIdentity;
                let nav = terrain
                    .native_fixed_cell_index(rx as i16, ry as i16)
                    .map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real);
                cell == nav
            }
            _ => false,
        }
    };
    if obj.balloon_hover {
        if !is_foot {
            return Some(false);
        }
        if on_own_cell() && !planning_has_remaining_nodes(planning, entity.stable_id()) {
            return Some(true);
        }
    }
    (entity.category().is_unit()
        && obj.is_simple_deployer
        && on_own_cell()
        && !planning_has_remaining_nodes(planning, entity.stable_id()))
    .then_some(true)
}

/// `TechnoClass::CanAcquireTarget @ 0x007091D0`: false when
/// - the object's Temporal holds a target (vt+0x1DC, `0x0070C5D0`);
/// - it is a slave (`+0x2DC`);
/// - its type has `CanPassiveAquire=no` (`+0xD99`);
/// - it is a building whose type `CanBeOccupied=` (`+0x157B`) with no
///   occupants (vt+0x408, `0x004581F0`);
/// - its CaptureManager is full (`0x004722A0`);
/// - it is an `Engineer=` infantryman (vt+0x330, `0x005224D0`) of a human
///   house;
/// - it is not armed (vt+0x2AC).
///
/// Every term is a pure predicate, so their order is not observable.
pub(super) fn passive_scanner_type<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    entity: &crate::sim::game_entity::GameEntity,
    rules: &'a RuleSet,
) -> Option<&'a crate::rules::object_type::ObjectType> {
    if entity.temporal().is_warping_someone() {
        return None;
    }
    // Ares7091D6 ->10049F70 returns70927D before the remaining passive gates.
    if rules.ares() && entity.driver_killed() {
        return None;
    }
    if entity.seldom.slave.owner().is_some() {
        return None;
    }
    let obj = interner.object_type(entity.type_ref(), rules)?;
    if !obj.can_passive_acquire {
        return None;
    }
    if entity.category().is_structure()
        && obj.can_be_occupied
        && entity.passenger_role().occupants().is_empty()
    {
        return None;
    }
    if capture_manager_is_full(entities, interner, entity.stable_id(), rules) {
        return None;
    }
    if entity.category().is_infantry()
        && obj.engineer
        && owner_is_human(session, houses, entity.owner())
    {
        return None;
    }
    combat_weapon::is_armed(entity, obj, entities, rules, interner).then_some(obj)
}

pub(super) fn fire_subject<'a>(
    occupancy: &'a OccupancyGrid,
    entities: &'a EntityStore,
    spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &'a crate::sim::bomb::BombList,
    voxel_anims: &'a VoxelAnimStore,
    interner: &'a StringInterner,
    terrain_objects: &'a TerrainObjectStore,
    session: &'a ScenarioSession,
    fog: &'a FogState,
    alliances: &'a HouseAlliances,
    active_wave_links: &'a ActiveWaveLinks,
    houses: &'a Houses,
    terrain: Option<&'a ResolvedTerrainGrid>,
    overlays: Option<&'a crate::sim::overlay_grid::OverlayGrid>,
    power_states: &'a PowerStates,
    rules: &'a RuleSet,
    id: u64,
    target: Option<TargetKind>,
    weapon_index: i32,
) -> Option<FireSubject<'a>> {
    let firer = entities.get(id)?;
    let obj = interner.object_type(firer.type_ref(), rules)?;
    Some(FireSubject {
        occupancy,
        entities,
        spawn_managers,
        bombs,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        fog: Some(fog.fire_view(alliances)),
        firer,
        obj,
        target,
        weapon_index,
    })
}

/// GetWeapon (vt+0x3F8)'s WeaponType at `index`; an occupied building's is
/// its firing occupant's for every index (`0x004526F0`).
pub(crate) fn weapon_at_index<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &'r RuleSet,
    id: u64,
    index: i32,
) -> Option<&'r WeaponType> {
    // The record `FireSubject::weapon_at` reads, taken here so the weapon
    // keeps the rules' lifetime rather than the subject's.
    let firer = entities.get(id)?;
    let obj = interner.object_type(firer.type_ref(), rules)?;
    combat_weapon::get_weapon(firer, obj, index, entities, rules, interner)
}

/// SelectWeapon (vt+0x2E4) for `target`.
pub(super) fn select_weapon(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    target: Option<TargetKind>,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> i32 {
    let Some((slot, firer)) = entities.get_in_hot_slot(id) else {
        return 0;
    };
    let Some(obj) = interner.object_type(firer.type_ref(), rules) else {
        return 0;
    };
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    //7098D2/709971 dispatch the shared SelectWeapon ladder on an arbitrary
    //target Object. Terrain facts belong to that owner, not a second AI adapter.
    crate::sim::combat::phobos_multiweapon::select_weapon_index_against_in_query_with_world(
        rules,
        firer,
        obj,
        &combat_weapon::attacker_facts_with_gattling_stage(
            firer,
            entities.mission_at(slot),
            obj,
            entities.gattling_at(slot).stage(),
        ),
        target.as_ref(),
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells.as_ref(),
        Some(alliances),
        world,
    )
    .unwrap_or(0)
}

/// `TechnoClass::CanFireAt @ 0x006F77B0` (vt+0x3A8): InRange for `target`
/// with `weapon_index`, measured from the object's own coordinate.
pub(crate) fn can_fire_at(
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
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    id: u64,
    target: TargetKind,
    weapon_index: i32,
) -> bool {
    fire_subject(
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
        rules,
        id,
        Some(target),
        weapon_index,
    )
    .is_some_and(|subject| subject.in_range())
}

/// GetFireError (vt+0x3C0) for `target` with `weapon_index`; `check_range`
/// false is vt+0x3BC. Range-bearing callers carry the match's overlay types
/// into the shared InRange line query (6F7642 -> 4CC310 -> 4CC360).
pub(super) fn fire_error_at(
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
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    id: u64,
    target: Option<TargetKind>,
    weapon_index: i32,
    check_range: bool,
) -> FireError {
    fire_subject(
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
        rules,
        id,
        target,
        weapon_index,
    )
    .map_or(FireError::Illegal, |subject| {
        subject.fire_error(check_range)
    })
}

impl Simulation {
    /// GetFireError (vt+0x3C0, range asked when `check_range`) of the slot
    /// SelectWeapon (vt+0x2E4) picks for `target`.
    /// `TechnoClass::What_Action_OnObject @ 0x006FFEC0` asks it with range
    /// (`0x0070022D`, `0x00700542`): ILLEGAL ends an unforced Attack action
    /// (`0x00700548`) unless the Infiltrate arm (`0x007004A0..0x00700531`)
    /// overrides it. `Coordinate_Attack` asks it of the team leader with
    /// range (`0x006EB5B0..0x006EB5CD`).
    pub fn selected_weapon_fire_error(
        &self,
        rules: &RuleSet,
        id: u64,
        target: TargetKind,
        check_range: bool,
    ) -> FireError {
        selected_weapon_fire_error(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.bombs,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.power_states,
            rules,
            id,
            target,
            check_range,
        )
    }

    /// NPATCH (NPExt bug-fix item 92, issue #2952): whether the slot
    /// SelectWeapon (vt+0x2E4) picks carries a vanilla receiver-side immunity
    /// the target type holds. GetFireError (`0x006FCB6A` Verses,
    /// `0x006FC3F4` mind control) tests neither ReceiveDamage's
    /// `Radiation=`/`ImmuneToRadiation=` gate (`0x701BFE`) nor
    /// `PsychicDamage=`/`ImmuneToPsionicWeapons=` (`0x701C31`) nor
    /// `Poison=`/`ImmuneToPoison=` (`0x701C64`), so an unforced action must
    /// ask this apart. The Psychedelic/ImmuneToPsionics pair is already
    /// refused by the T26 check and stays out. Only under the switch; a
    /// forced order and the Infiltrate/C4 arm stay overrides.
    pub fn selected_warhead_type_immune(&self, rules: &RuleSet, id: u64, target: u64) -> bool {
        selected_warhead_type_immune(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            &self.houses,
            &self.bombs,
            &self.map,
            self.session.binary_frame(),
            rules,
            id,
            target,
        )
    }
}

/// NPATCH (NPExt bug-fix item 92, issue #2952): whether the slot
/// SelectWeapon (vt+0x2E4) picks carries a vanilla receiver-side immunity
/// the target type holds. GetFireError (`0x006FCB6A` Verses,
/// `0x006FC3F4` mind control) tests neither ReceiveDamage's
/// `Radiation=`/`ImmuneToRadiation=` gate (`0x701BFE`) nor
/// `PsychicDamage=`/`ImmuneToPsionicWeapons=` (`0x701C31`) nor
/// `Poison=`/`ImmuneToPoison=` (`0x701C64`), so an unforced action must
/// ask this apart. The Psychedelic/ImmuneToPsionics pair is already
/// refused by the T26 check and stays out. Only under the switch; a
/// forced order and the Infiltrate/C4 arm stay overrides.
pub fn selected_warhead_type_immune(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    map: &WorldMap,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    target: u64,
) -> bool {
    if !rules.npatch_fixes() {
        return false;
    }
    let weapon = select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        binary_frame,
        rules,
        id,
        Some(TargetKind::Entity(target)),
        Some(&WeaponSelectionWorld {
            houses,
            bombs,
            occupancy: None,
        }),
    );
    let Some(warhead) = weapon_at_index(entities, interner, rules, id, weapon)
        .and_then(|weapon| rules.weapon_warhead(weapon))
    else {
        return false;
    };
    let Some(target_type) = entities
        .get(target)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
    else {
        return false;
    };
    crate::sim::combat::damage::warhead_type_immunity(warhead, target_type).any()
}

/// GetFireError (vt+0x3C0, range asked when `check_range`) of the slot
/// SelectWeapon (vt+0x2E4) picks for `target`.
/// `TechnoClass::What_Action_OnObject @ 0x006FFEC0` asks it with range
/// (`0x0070022D`, `0x00700542`): ILLEGAL ends an unforced Attack action
/// (`0x00700548`) unless the Infiltrate arm (`0x007004A0..0x00700531`)
/// overrides it. `Coordinate_Attack` asks it of the team leader with
/// range (`0x006EB5B0..0x006EB5CD`).
pub fn selected_weapon_fire_error(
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
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    id: u64,
    target: TargetKind,
    check_range: bool,
) -> FireError {
    let weapon = select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        id,
        Some(target),
        Some(&WeaponSelectionWorld {
            houses,
            bombs,
            occupancy: Some(occupancy),
        }),
    );
    fire_error_at(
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
        rules,
        id,
        Some(target),
        weapon,
        check_range,
    )
}

/// RFC 0001 `Engage`, for the slot SelectWeapon (vt+0x2E4) picks
/// against object `target`: GetFireError without range (vt+0x3BC),
/// whether that slot's Warhead has `Verses` exactly 0 against the target
/// type's armor (the test SelectWeapon itself makes, `0x006F36E3`,
/// `0x006F3716`), and CanFireAt's InRange (`0x006F77B0`). Range is asked
/// apart so that a transient answer (Rearm and the like) cannot hide it.
pub fn engage_check(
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
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    id: u64,
    target: u64,
) -> (FireError, bool, bool) {
    let kind = TargetKind::Entity(target);
    let weapon = select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        id,
        Some(kind),
        Some(&WeaponSelectionWorld {
            houses,
            bombs,
            occupancy: Some(occupancy),
        }),
    );
    let error = fire_error_at(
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
        rules,
        id,
        Some(kind),
        weapon,
        false,
    );
    let warhead_at_target = || {
        weapon_at_index(entities, interner, rules, id, weapon)
            .and_then(|weapon| rules.weapon_warhead(weapon))
    };
    let armor = entities.get(target).map(|entity| {
        warhead_at_target().map_or_else(
            || {
                interner
                    .object_type(entity.type_ref(), rules)
                    .map_or(crate::rules::armor::ArmorId::NONE, |object| {
                        object.armor_id()
                    })
            },
            |warhead| {
                crate::sim::shield::warhead_armor_for_target(interner, rules, entity, warhead)
            },
        )
    });
    let no_damage =
        armor.is_some_and(|armor| combat_weapon::verses_is_zero(warhead_at_target(), armor));
    (
        error,
        no_damage,
        can_fire_at(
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
            rules,
            id,
            kind,
            weapon,
        ),
    )
}

/// RFC 0001 `TargetInRange` and `CanFireAtTarget` of `id` against
/// `target` (its TarCom), for the slot SelectWeapon (vt+0x2E4) picks:
/// CanFireAt's InRange (`0x006F77B0`), and whether GetFireError with
/// range (vt+0x3C0) answers Ok.
pub fn target_check(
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
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    id: u64,
    target: TargetKind,
) -> (bool, bool) {
    let weapon = select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        id,
        Some(target),
        Some(&WeaponSelectionWorld {
            houses,
            bombs,
            occupancy: Some(occupancy),
        }),
    );
    (
        can_fire_at(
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
            rules,
            id,
            target,
            weapon,
        ),
        fire_error_at(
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
            rules,
            id,
            Some(target),
            weapon,
            true,
        ) == FireError::Ok,
    )
}

/// The production scan host.
struct WorldScan<'s, 'r> {
    sim: &'s mut Simulation,
    rules: &'r RuleSet,
    id: u64,
    ctx: ObjectAiCtx<'r>,
    scan_coord: Option<[i32; 3]>,
}

impl WorldScan<'_, '_> {
    fn entity(&self) -> &crate::sim::game_entity::GameEntity {
        self.sim
            .substrate
            .entities
            .get(self.id)
            .expect("the scanning object stays present")
    }
}

impl<'r> ScanHost for WorldScan<'_, 'r> {
    type Weapon = &'r WeaponType;

    fn frame(&self) -> i32 {
        self.sim.session.binary_frame() as i32
    }

    fn set_last_scan_frame(&mut self, frame: i32) {
        if let Some(scan) = self.sim.substrate.entities.passive_scan_mut(self.id) {
            scan.stamp_scan(frame as u32);
        }
    }

    /// `Retaliate_And_Scan @ 0x00709820`'s test `+0xAC == 0xB` (`0x0070983A`).
    fn committed_area_guard(&self) -> bool {
        self.sim
            .substrate
            .entities
            .mission(self.id)
            .expect("scan subject exists")
            .current()
            .raw()
            == AREA_GUARD_MISSION
    }

    fn random_ranged(&mut self, min: i32, max: i32) -> i32 {
        self.sim.scenario_rng.next_range_i32_inclusive(min, max)
    }

    fn targeting_delay(&self, area_guard: bool) -> i32 {
        resolved_targeting_delay(
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.session,
            &self.sim.houses,
            self.rules,
            self.id,
            area_guard,
        )
    }

    fn arm_targeting_timer(&mut self, start: i32, duration: i32) {
        if let Some(scan) = self.sim.substrate.entities.passive_scan_mut(self.id) {
            scan.arm_timer(start as u32, duration as u32);
        }
    }

    /// TarCom `+0x2B4`, as `Retaliate_And_Scan @ 0x00709820` reads it.
    fn target(&self) -> Option<TargetKind> {
        self.sim.substrate.entities.attack_target_of(self.id)
    }

    fn passively_acquired(&self) -> bool {
        self.sim
            .substrate
            .entities
            .passive_scan(self.id)
            .is_some_and(PassiveScan::acquired)
    }

    fn select_weapon(&mut self, target: Option<TargetKind>) -> i32 {
        let world = WeaponSelectionWorld {
            houses: &self.sim.houses,
            bombs: &self.sim.bombs,
            occupancy: Some(&self.sim.substrate.occupancy),
        };
        select_weapon(
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.house_alliances,
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            self.sim.session.binary_frame(),
            self.rules,
            self.id,
            target,
            Some(&world),
        )
    }

    fn fire_error(&mut self, target: Option<TargetKind>, weapon: i32) -> FireError {
        // Original7098DA PUSH1 before7098E6 GetFireError(vt+3C0): the
        // held passive target must pass the live wall-aware range query.
        fire_error_at(
            &self.sim.substrate.occupancy,
            &self.sim.substrate.entities,
            &self.sim.substrate.spawn_managers,
            &self.sim.bombs,
            &self.sim.substrate.voxel_anims,
            &self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.session,
            &self.sim.fog,
            &self.sim.house_alliances,
            &self.sim.active_wave_links,
            &self.sim.houses,
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            &self.sim.power_states,
            self.rules,
            self.id,
            target,
            weapon,
            true,
        )
    }

    fn settled_pick(&self, pick: TargetKind) -> Option<TargetKind> {
        let decided = self
            .sim
            .trigger_runtime
            .module_decides(vera20k_wasm_ext_abi::triggers::EVENT_TARGET_CHANGED);
        if decided { self.target() } else { Some(pick) }
    }

    /// The SpawnManager `+0x2D0` that `Retaliate_And_Scan @ 0x00709820` tests.
    fn has_spawn_manager(&self) -> bool {
        self.sim.substrate.spawn_manager(self.id).is_some()
    }

    fn clear_spawn_targets(&mut self) {
        crate::sim::spawn_manager::clear_all_spawn_targets(
            self.sim,
            self.id,
            self.rules,
            &mut self.ctx.effects,
        );
    }

    fn assign_target(&mut self, target: Option<TargetKind>) {
        let _ =
            self.sim
                .assign_target_represented(self.id, target, self.rules, &mut self.ctx.effects);
    }

    fn auto_target_own_position(&self) -> Option<TargetKind> {
        if !self.rules.phobos() {
            return None;
        }
        let actor = self.sim.substrate.entities.get(self.id)?;
        let object = entity_object_type(&self.sim.interner, actor, self.rules)?;
        if !object.auto_target_own_position_enabled(true) {
            return None;
        }
        if object.auto_target_own_position_targets_self() {
            Some(TargetKind::Entity(self.id))
        } else {
            Some(TargetKind::Cell(actor.position.rx(), actor.position.ry()))
        }
    }

    /// Through the object's `+0x3C4` override, or this pass's batched answer
    /// ([`super::scan_batch`]). Natively Hunt (`0x004D5392`), Area Guard
    /// (`0x004D6F06`) and the targeting slot all scan the world as the
    /// object's turn finds it; an answer scanned it as the pass began, a
    /// sim-scale deviation.
    fn greatest_threat(&mut self, mask: ScanMission) -> Option<TargetKind> {
        batched_greatest_threat(
            self.sim.playfield_bounds(),
            self.sim.playfield_size_height(),
            &mut self.sim.substrate,
            &self.sim.bombs,
            &self.sim.interner,
            &self.sim.type_tech_levels,
            &self.sim.terrain_objects,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &self.sim.fog,
            &self.sim.house_alliances,
            &self.sim.active_wave_links,
            &*self.sim.team_script_vm,
            &self.sim.houses,
            &mut self.sim.scan_batch,
            self.sim.map.zone_grid.as_ref(),
            self.sim.map.path_grid.as_deref(),
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            self.sim.map.bridge_state.as_ref(),
            &self.sim.power_states,
            ScanCall::Turn,
            self.rules,
            self.ctx.overlay_registry,
            self.id,
            mask,
            self.scan_coord,
            Some(&self.sim.ext_modules),
        )
    }

    fn distributed_fire(&mut self) -> bool {
        self.sim
            .interner
            .object_type(self.entity().type_ref(), self.rules)
            .is_some_and(|obj| obj.distributed_fire)
    }

    fn distribute_fire(&mut self) {
        let assignment = self
            .sim
            .substrate
            .entities
            .get_mut(self.id)
            .and_then(|entity| entity.select_distributed_fire_target());
        //709550's empty-list branch makes no setter call. Nonempty but
        // nonpositive scores still call the concrete AssignTarget(NULL).
        if let Some(target) = assignment {
            self.assign_target(target);
        }
    }

    fn weapon(&mut self, index: i32) -> Option<&'r WeaponType> {
        weapon_at_index(
            &self.sim.substrate.entities,
            &self.sim.interner,
            self.rules,
            self.id,
            index,
        )
    }

    fn inaccurate(&self, weapon: &'r WeaponType) -> bool {
        self.rules
            .weapon_projectile(weapon)
            .is_some_and(|projectile| projectile.inaccurate)
    }

    fn is_techno(&self, target: TargetKind) -> bool {
        //70997B tests AbstractFlags bit0 before estimated-health debit.
        //The legacy Entity arm also carries Terrain Object IDs.
        matches!(target, TargetKind::Entity(id) if self.sim.substrate.entities.contains(id))
    }

    fn estimated_damage(&mut self, target: TargetKind, weapon: &'r WeaponType) -> i32 {
        let TargetKind::Entity(target_id) = target else {
            return 0;
        };
        crate::sim::combat::estimated_damage_on(
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.session,
            &self.sim.houses,
            self.rules,
            self.id,
            target_id,
            weapon,
        )
    }

    fn debit(&mut self, target: TargetKind, amount: i32) {
        if let TargetKind::Entity(target_id) = target
            && let Some(estimated) = self.sim.substrate.entities.estimated_health_mut(target_id)
        {
            estimated.debit(amount);
        }
    }
}

impl Simulation {
    /// `id`'s concrete Greatest_Threat against the live world. The immutable
    /// selector reports whether Foot was reached; this adapter commits its empty
    /// result latch write before the caller performs any target assignment.
    /// Per-class Greatest_Threat (vtable `+0x3C4`); the latch write is
    /// `FootClass::Greatest_Threat @ 0x004D9920`'s `+0x688` clear (`0x004D9951..0x004D9955`).
    /// [`greatest_threat_represented_with_bridge_state`] against the live
    /// world, so a scan sees the bridges a Phobos attack target crosses.
    pub(crate) fn greatest_threat_represented_with_bridge_state(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        id: u64,
        mask: ScanMission,
        scan_coord: Option<[i32; 3]>,
    ) -> Option<TargetKind> {
        greatest_threat_represented_with_bridge_state(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.bombs,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.map.bridge_state.as_ref(),
            &self.power_states,
            rules,
            overlay_registry,
            id,
            mask,
            scan_coord,
            Some(&self.ext_modules),
        )
    }
}

/// `id`'s concrete Greatest_Threat against the live world. The immutable
/// selector reports whether Foot was reached; this adapter commits its empty
/// result latch write before the caller performs any target assignment.
/// Per-class Greatest_Threat (vtable `+0x3C4`); the latch write is
/// `FootClass::Greatest_Threat @ 0x004D9920`'s `+0x688` clear (`0x004D9951..0x004D9955`).
pub(crate) fn greatest_threat_represented_with_bridge_state(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    bridge_state: Option<&crate::sim::bridge_state::BridgeRuntimeState>,
    power_states: &PowerStates,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
    ext_modules: Option<&crate::sim::ext_modules::ExtModules>,
) -> Option<TargetKind> {
    let result = threat_scan(
        ScanWorld {
            playfield_bounds,
            playfield_size_height,
            display: &substrate.display,
            occupancy: &substrate.occupancy,
            raw_occupation: &substrate.raw_cell_occupation,
            entities: &substrate.entities,
            spawn_managers: &substrate.spawn_managers,
            bombs,
            voxel_anims: &substrate.voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            rng,
            alliances,
            active_wave_links,
            teams,
            houses,
            ext_modules,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            bridge_state,
            power_states,
        },
        fog,
        rules,
        overlay_registry,
        id,
        mask,
        scan_coord,
    );
    Simulation::commit_threat_scan(&mut *rng, &mut substrate.entities, id, result)
}

/// World-less/fixture entry point: a scan with no bridge records. Production
/// callers use [`greatest_threat_represented_with_bridge_state`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn greatest_threat_represented(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
) -> Option<TargetKind> {
    greatest_threat_represented_with_bridge_state(
        playfield_bounds,
        playfield_size_height,
        substrate,
        bombs,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        rng,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        None,
        power_states,
        rules,
        overlay_registry,
        id,
        mask,
        scan_coord,
        None,
    )
}

/// [`Self::greatest_threat_represented`] for a scan the batch answers:
/// the answer made for `call`'s scan when it takes one
/// ([`Self::take_batched_scan`]), else the live scan. A Phobos attack scan
/// always takes the live path, since batch answers carry no bridge records.
fn batched_greatest_threat(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    scan_batch_slot: &mut Option<ScanBatch>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    bridge_state: Option<&crate::sim::bridge_state::BridgeRuntimeState>,
    power_states: &PowerStates,
    call: ScanCall,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
    ext_modules: Option<&crate::sim::ext_modules::ExtModules>,
) -> Option<TargetKind> {
    // A batch answer is made without the live bridge record vector, and only
    // the non-Phobos masks are batched. Phobos attack and move scans therefore
    // take the live path below so target types 33/37 can read the linked
    // bridge.
    let batched = if matches!(
        mask,
        ScanMission::PhobosAttack { .. } | ScanMission::PhobosMove { .. }
    ) {
        None
    } else {
        take_batched_scan(
            &substrate.occupancy,
            &substrate.entities,
            &substrate.spawn_managers,
            bombs,
            &substrate.voxel_anims,
            interner,
            terrain_objects,
            session,
            fog,
            alliances,
            active_wave_links,
            teams,
            houses,
            scan_batch_slot,
            terrain,
            overlays,
            power_states,
            call,
            rules,
            id,
            mask,
            scan_coord,
        )
    };
    if let Some(result) = batched {
        return Simulation::commit_threat_scan(rng, &mut substrate.entities, id, result);
    }
    greatest_threat_represented_with_bridge_state(
        playfield_bounds,
        playfield_size_height,
        substrate,
        bombs,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        rng,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        bridge_state,
        power_states,
        rules,
        overlay_registry,
        id,
        mask,
        scan_coord,
        ext_modules,
    )
}

/// The coordinate a direct Greatest_Threat call ([`direct_greatest_threat`])
/// scans around: a copy of the object's Location (`Object+0x9C..0xA4`),
/// not its virtual GetCoords.
pub(super) fn direct_scan_coord(
    terrain: Option<&ResolvedTerrainGrid>,
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
) -> [i32; 3] {
    let coord = crate::sim::movement::ground_pose::object_location(entity, on_bridge, terrain);
    [coord.x, coord.y, coord.z]
}

/// `id`'s Greatest_Threat
/// ([`crate::sim::combat::combat_targeting::greatest_threat_for_entity`])
/// against the world as it stands.
pub(super) fn threat_scan(
    world: ScanWorld<'_>,
    fog: &FogState,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
) -> crate::sim::combat::greatest_threat::ThreatScanOutcome {
    let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::TARGETING);
    crate::sim::combat::combat_targeting::greatest_threat_for_entity(
        world.entities,
        world.occupancy,
        rules,
        world.interner,
        id,
        Some(fog),
        world.terrain,
        world.playfield_bounds.is_some(),
        mask,
        world.zone_grid,
        crate::sim::combat::line_of_fire::LineOfFireInputs {
            overlay_grid: world.overlays,
            overlay_registry,
            alliances: Some(world.alliances),
            buildings: Some(crate::sim::combat::line_of_fire::CellBuildings::of(
                world.occupancy,
                world.entities,
            )),
        },
        Some(world),
        scan_coord,
        Some(crate::sim::combat::greatest_threat::ThreatGateContext {
            frame: world.session.binary_frame() as i32,
            alliances: world.alliances,
        }),
    )
}

impl Simulation {
    /// A scan's writes to its scanner, in the order the adapter commits them,
    /// and its pick. The Scenario stream is written only by a scan that drew
    /// (`util::forked`).
    pub(crate) fn commit_threat_scan(
        scenario_rng: &mut SimRng,
        entities: &mut EntityStore,
        id: u64,
        mut result: crate::sim::combat::greatest_threat::ThreatScanOutcome,
    ) -> Option<TargetKind> {
        // The computer's disguise detection draws during the scan
        // (Evaluate_Candidate 0x006F851C).
        result.commit_scenario_rng(scenario_rng);
        if let Some(collected) = result.take_collected()
            && let Some(entity) = entities.get_mut(id)
        {
            entity.replace_distributed_fire_candidates(collected);
        }
        if result.foot_wrapper_entered()
            && let Some(entity) = entities.get_mut(id)
        {
            entity
                .seldom
                .foot_retarget_after_stop
                .finish_scan(result.target().is_some());
        }
        result.target()
    }
}
impl Simulation {
    /// [`Self::direct_greatest_threat`] for a test outside the simulation.
    #[cfg(any(test, feature = "test-support"))]
    pub fn direct_greatest_threat_for_test(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        scanner: u64,
        mask: ScanMission,
    ) -> Option<TargetKind> {
        self.direct_greatest_threat(rules, overlay_registry, scanner, mask)
    }
}

/// An object's `Greatest_Threat` through its `+0x3C4` override, called
/// directly with the caller's literal mask around the object's own Location:
/// a team leader's for script actions 0,16 and 57 (`0x006ED15E`,
/// `0x006ECE06`, `0x006F0253`),
/// and an aircraft's own for Mission_Hunt (`0x00414B24`, `0x00414B64`).
/// It takes a batched answer made for a direct call with that mask and
/// coordinate ([`ScanCall::Direct`]), which only the team step makes, for its
/// patrolling leaders (`scan_batch`).
pub(crate) fn direct_greatest_threat(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    scan_batch_slot: &mut Option<ScanBatch>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    bridge_state: Option<&crate::sim::bridge_state::BridgeRuntimeState>,
    power_states: &PowerStates,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    scanner: u64,
    mask: ScanMission,
    ext_modules: Option<&crate::sim::ext_modules::ExtModules>,
) -> Option<TargetKind> {
    // These callers explicitly copy Object+9C..A4, not virtual GetCoords.
    // Preserve the shared direct-call owner for all of them. Original Steam
    // gamemd:6ED132,6ECDEF,6F0222 and414B3D.
    let (entity, status) = substrate.entities.get_with_status(scanner)?;
    let coord = direct_scan_coord(terrain, entity, status.on_bridge());
    batched_greatest_threat(
        playfield_bounds,
        playfield_size_height,
        substrate,
        bombs,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        rng,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        scan_batch_slot,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        bridge_state,
        power_states,
        ScanCall::Direct,
        rules,
        overlay_registry,
        scanner,
        mask,
        Some(coord),
        ext_modules,
    )
}

#[cfg(all(test, tests_sim_world_techno))]
mod tests {
    use super::*;
    use serde_json::Value;

    /// Original7098DA pushes1 before GetFireError(vt+3C0): a held passive
    /// target must pass the same wall-aware InRange as ordinary fire. The
    /// existing171-row scanner corpus consumes that argument/order with
    /// supplied callees; this test joins it to the real stock range query.
    #[test]
    fn stock_passive_scan_drops_a_held_target_behind_a_new_wall() {
        let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &fixture.rules;
        let registry =
            OverlayTypeRegistry::from_ini(&fixture.processed_rules, Some(&fixture.fixed_art));
        let weapon = rules.weapon("M60").unwrap();
        assert_eq!(rules.object("E1").unwrap().primary(), Some("M60"));
        assert_eq!(weapon.projectile.as_deref(), Some("InvisibleLow"));
        assert!(rules.projectile("InvisibleLow").unwrap().subject_to_walls);
        assert!(
            !rules
                .warhead(weapon.warhead.as_deref().unwrap())
                .unwrap()
                .wall
        );
        let wall = registry.id_for_name("GAWALL").unwrap();
        assert!(registry.flags(wall).unwrap().wall);

        for blocked in [false, true] {
            let mut sim = crate::sim::arena_fixture::rival_arena(rules, 626);
            let scanner = sim
                .spawn_object("E1", "Americans", 12, 12, 0, rules)
                .unwrap();
            let victim = sim
                .spawn_object("E1", "Russians", 15, 12, 0, rules)
                .unwrap();
            // The player has seen the enemy: the campaign scan gate needs +0x41B.
            crate::sim::arena_fixture::discover(&mut sim, victim);
            let owner = sim.substrate.entities.get(scanner).unwrap().owner();
            sim.fog.mark_visible_for_owner(owner, 15, 12);
            sim.session.set_binary_frame_for_test(100);
            sim.substrate
                .entities
                .passive_scan_mut_for_test(scanner)
                .unwrap()
                .timer_mut_for_test()
                .clear();
            let mut ctx = ObjectAiCtx {
                overlay_registry: Some(&registry),
                ..ObjectAiCtx::default()
            };
            passive_acquire_step(&mut sim, scanner, rules, &mut ctx);
            assert_eq!(
                sim.substrate.entities.attack_target_of(scanner),
                Some(TargetKind::Entity(victim))
            );
            assert!(
                sim.substrate
                    .entities
                    .passive_scan(scanner)
                    .unwrap()
                    .acquired(),
                "the real passive scan installed this target"
            );

            let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(32, 32);
            if blocked {
                overlays.place_overlay(13, 12, wall, 0);
            }
            sim.map.overlay_grid = Some(overlays);
            let actor = sim.substrate.entities.get(scanner).unwrap();
            let subject = FireSubject {
                occupancy: &sim.substrate.occupancy,
                entities: &sim.substrate.entities,
                spawn_managers: &sim.substrate.spawn_managers,
                bombs: &sim.bombs,
                voxel_anims: &sim.substrate.voxel_anims,
                interner: &sim.interner,
                terrain_objects: &sim.terrain_objects,
                session: &sim.session,
                alliances: &sim.house_alliances,
                active_wave_links: &sim.active_wave_links,
                houses: &sim.houses,
                terrain: sim.map.resolved_terrain.as_ref(),
                overlays: sim.map.overlay_grid.as_ref(),
                power_states: &sim.power_states,
                rules,
                fog: Some(sim.fog.fire_view(&sim.house_alliances)),
                firer: actor,
                obj: rules.object("E1").unwrap(),
                target: Some(TargetKind::Entity(victim)),
                weapon_index: select_weapon(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.house_alliances,
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    sim.session.binary_frame(),
                    rules,
                    scanner,
                    Some(TargetKind::Entity(victim)),
                    None,
                ),
            };
            assert_eq!(
                subject.in_range(),
                !blocked,
                "stock wall/no-wall geometry control"
            );
            sim.substrate
                .entities
                .passive_scan_mut_for_test(scanner)
                .unwrap()
                .timer_mut_for_test()
                .clear();
            let mut expected_scenario = sim.scenario_rng.clone();
            let jitter = expected_scenario.next_range_u32_inclusive(0, 2);
            let main = sim.main_rng.state();
            let mapgen = sim.mapgen_rng.state();
            passive_acquire_step(&mut sim, scanner, rules, &mut ctx);
            let scan = sim.substrate.entities.passive_scan(scanner).unwrap();
            assert_eq!(scan.last_scan_frame(), 100);
            assert_eq!(scan.timer().start_frame(), 100);
            assert_eq!(
                scan.timer().duration(),
                rules.general.normal_targeting_delay as u32 + jitter
            );
            assert_eq!(sim.scenario_rng.state(), expected_scenario.state());
            assert_eq!(sim.main_rng.state(), main);
            assert_eq!(sim.mapgen_rng.state(), mapgen);
            assert_eq!(
                sim.substrate.entities.attack_target_of(scanner),
                (!blocked).then_some(TargetKind::Entity(victim)),
                "a passive target behind an unbreakable wall must be dropped, blocked={blocked}",
            );
            assert_eq!(scan.acquired(), !blocked);
            let after_scan = sim.scenario_rng.state();
            passive_acquire_step(&mut sim, scanner, rules, &mut ctx);
            assert_eq!(
                sim.scenario_rng.state(),
                after_scan,
                "the rearmed timer gates another scan"
            );
        }
    }

    /// Neither `Retaliate_And_Scan` (`0x00709820`, vt+0x39C for every class)
    /// nor `Greatest_Threat` tests ammo or `Is_Armed`. A docked aircraft with
    /// no ammo left still passes Foot Mission_AreaGuard's CanAcquireTarget
    /// (`0x004D6ED9`; `Is_Armed` has no ammo term), and Foot Mission_Hunt
    /// scans an unarmed unit (`0x004D5392`). Both run
    /// `FootClass::Greatest_Threat` (`0x004D9920`), whose empty scan clears the
    /// `+0x688` latch (`0x004D9951..0x004D9955`). Neither picks the enemy in
    /// reach: their flags word holds no class bit (`0x006F821A`).
    #[test]
    fn an_empty_scan_clears_the_foot_latch_without_ammo_or_a_weapon() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::house_state::HouseState;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[AircraftTypes]\n0=PLANE\n\
             [InfantryTypes]\n[BuildingTypes]\n\
             [PLANE]\nStrength=150\nSpeed=14\nAmmo=1\nLandable=yes\nFighter=yes\n\
             Primary=TestGun\nLocomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
             [TestGun]\nDamage=10\nRange=6\nROF=60\nProjectile=TestShot\nWarhead=TestWH\n\
             [TestShot]\nROT=0\n[TestWH]\nVerses=100%\n\
             [TANK]\nStrength=1000\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .expect("rules");
        let mut sim = Simulation::new();
        // The enemy is human and not passive, so its objects stay in the
        // scans (`0x006F826E`).
        for (index, (name, human)) in [("Americans", false), ("Russians", true)]
            .into_iter()
            .enumerate()
        {
            let id = sim.interner.intern(name);
            let house = HouseState::new(id, index as u8, None, human, 0, 10);
            sim.houses.register(house);
        }
        let plane = sim
            .spawn_object_at_height("PLANE", "Americans", 10, 10, 0, 0, &rules)
            .expect("aircraft");
        let tank = sim
            .spawn_object("TANK", "Americans", 20, 10, 0, &rules)
            .expect("unarmed tank");
        sim.spawn_object("TANK", "Russians", 15, 10, 0, &rules)
            .expect("enemy in reach");
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.ammo_mut().unwrap().set_current_for_test(0);
        for (scanner, mask) in [(plane, ScanMission::AreaGuard), (tank, ScanMission::Hunt)] {
            sim.substrate
                .entities
                .get_mut(scanner)
                .unwrap()
                .seldom
                .foot_retarget_after_stop
                .mark_stopped_cannot_fire();
            let held = scan(
                &mut sim,
                scanner,
                &rules,
                mask,
                &mut ObjectAiCtx::default(),
                None,
            );
            let entity = sim.substrate.entities.get(scanner).unwrap();
            assert!(!held, "{scanner}: no class bit, no pick");
            assert_eq!(
                sim.substrate.entities.attack_target_of(scanner),
                None,
                "{scanner}"
            );
            assert!(
                !entity.foot_retarget_after_stop(),
                "{scanner}: the Foot scan ran and cleared +0x688"
            );
        }
    }

    #[test]
    fn scan_estimates_only_real_techno_targets() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::terrain_object::TerrainObjectState;

        let rules =
            RuleSet::from_ini(&IniFile::from_str("[VehicleTypes]\n0=TEST\n[TEST]\n")).unwrap();
        let mut sim = Simulation::new();
        sim.substrate
            .entities
            .insert(GameEntity::test_default(1, "TEST", "Americans", 5, 5));
        let tree_type = sim.interner.intern("TREE01");
        sim.terrain_objects
            .objects_mut_for_test()
            .insert(2, TerrainObjectState::for_test(2, tree_type, 7, 5));
        let host = WorldScan {
            sim: &mut sim,
            rules: &rules,
            id: 1,
            ctx: ObjectAiCtx::default(),
            scan_coord: None,
        };
        assert!(host.is_techno(TargetKind::Entity(1)));
        assert!(!host.is_techno(TargetKind::Entity(2)));
        assert!(!host.is_techno(TargetKind::Entity(999)));
        assert!(!host.is_techno(TargetKind::Cell(7, 5)));
    }

    const TARGET: i64 = 0x2000_4000;
    const OTHER: i64 = 0x2000_4800;

    fn kind(pointer: i64) -> Option<TargetKind> {
        match pointer {
            0 => None,
            TARGET => Some(TargetKind::Entity(1)),
            OTHER => Some(TargetKind::Entity(2)),
            other => panic!("unexpected pointer {other:#x}"),
        }
    }

    fn pointer(target: Option<TargetKind>) -> i64 {
        match target {
            None => 0,
            Some(TargetKind::Entity(1)) => TARGET,
            Some(TargetKind::Entity(2)) => OTHER,
            other => panic!("unexpected target {other:?}"),
        }
    }

    /// The oracle's supplied callees: each returns the row's value, applies the
    /// row's mutation for it, and is logged with its arguments.
    struct Recorded<'a> {
        row: &'a Value,
        target: Option<TargetKind>,
        passive: bool,
        last_scan: i32,
        timer: (i32, i32),
        health: [i64; 2],
        events: Vec<(String, Vec<i64>)>,
    }

    impl Recorded<'_> {
        fn call(&mut self, name: &str, args: Vec<i64>) {
            self.events.push((name.to_string(), args));
            if let Some(changes) = self.row["mutations"][name].as_object() {
                for (field, value) in changes {
                    let value = value.as_i64().unwrap();
                    match field.as_str() {
                        "target" => self.target = kind(value),
                        "estimated_health" => self.health[0] = value,
                        other => panic!("unexpected mutation {other}"),
                    }
                }
            }
        }

        fn input(&self, key: &str) -> i64 {
            self.row[key].as_i64().unwrap()
        }
    }

    impl ScanHost for Recorded<'_> {
        type Weapon = ();

        fn frame(&self) -> i32 {
            173
        }
        fn set_last_scan_frame(&mut self, frame: i32) {
            self.last_scan = frame;
        }
        fn committed_area_guard(&self) -> bool {
            self.input("mission") == 11
        }
        fn random_ranged(&mut self, min: i32, max: i32) -> i32 {
            self.call("random", vec![min.into(), max.into()]);
            self.input("jitter") as i32
        }
        fn targeting_delay(&self, area_guard: bool) -> i32 {
            if area_guard { 41 } else { 23 }
        }
        fn arm_targeting_timer(&mut self, start: i32, duration: i32) {
            self.timer = (start, duration);
        }
        fn target(&self) -> Option<TargetKind> {
            self.target
        }
        fn passively_acquired(&self) -> bool {
            self.passive
        }
        fn select_weapon(&mut self, target: Option<TargetKind>) -> i32 {
            self.call("select_weapon", vec![pointer(target)]);
            1
        }
        fn fire_error(&mut self, target: Option<TargetKind>, weapon: i32) -> FireError {
            self.call("fire_error", vec![pointer(target), weapon.into(), 1]);
            match self.input("error") {
                0 => FireError::Ok,
                1 => FireError::Ammo,
                2 => FireError::Facing,
                3 => FireError::Rearm,
                4 => FireError::Rotating,
                5 => FireError::Illegal,
                6 => FireError::Cant,
                7 => FireError::Moving,
                8 => FireError::Range,
                _ => FireError::Cloaked,
            }
        }
        fn has_spawn_manager(&self) -> bool {
            self.row["spawn"] == true
        }
        fn clear_spawn_targets(&mut self) {
            self.call("spawn_abandon", vec![]);
        }
        fn assign_target(&mut self, target: Option<TargetKind>) {
            // The fixture setter writes the target and clears the flag first.
            self.target = target;
            self.passive = false;
            self.call("assign_target", vec![pointer(target)]);
        }
        fn greatest_threat(&mut self, mask: ScanMission) -> Option<TargetKind> {
            self.call("greatest_threat", vec![i64::from(mask.literal_mask())]);
            kind(self.input("pick"))
        }
        fn distributed_fire(&mut self) -> bool {
            self.call("get_type", vec![]);
            self.input("distributed") != 0
        }
        fn distribute_fire(&mut self) {
            self.call("distributed_fire", vec![]);
        }
        fn weapon(&mut self, index: i32) -> Option<()> {
            self.call("get_weapon", vec![index.into()]);
            (self.row["weapon"] == true).then_some(())
        }
        fn inaccurate(&self, _weapon: ()) -> bool {
            self.input("projectile_debit_excluded") != 0
        }
        fn is_techno(&self, target: TargetKind) -> bool {
            target != TargetKind::Entity(1) || self.input("pick_flags") & 1 != 0
        }
        fn estimated_damage(&mut self, target: TargetKind, _weapon: ()) -> i32 {
            self.call("estimated_damage", vec![pointer(Some(target))]);
            self.input("damage") as i32
        }
        fn debit(&mut self, target: TargetKind, amount: i32) {
            let slot = usize::from(target == TargetKind::Entity(2));
            self.health[slot] = i64::from((self.health[slot] as i32).wrapping_sub(amount));
        }
    }

    /// Every `techno_target_scan.json` row: the callee sequence with its
    /// target, weapon and mask arguments, the returned flag, and the retained
    /// target, passive flag, last-scan frame, timer and estimates.
    #[test]
    fn retaliate_and_scan_matches_the_original() {
        let rows: Vec<Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/techno_target_scan.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 171);
        for row in &rows {
            let input = &row["input"];
            let mut host = Recorded {
                row: input,
                target: kind(input["target"].as_i64().unwrap()),
                passive: input["passive"] != 0,
                last_scan: 99,
                timer: (33, 55),
                health: [input["health"].as_i64().unwrap(), 456],
                events: Vec::new(),
            };
            let mask = match input["mask"].as_i64().unwrap() & 3 {
                0 => ScanMission::Hunt,
                1 => ScanMission::Guard,
                2 => ScanMission::AreaGuard,
                // Mask 3 reaches Greatest_Threat as 3; VERA has no such
                // caller. Its only difference is the argument.
                _ => ScanMission::AreaGuard,
            };
            let held = retaliate_and_scan(&mut host, mask);
            let name = input["name"].as_str().unwrap();

            let native: Vec<(String, Vec<i64>)> = row["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(|event| {
                    let name = event["name"].as_str().unwrap().to_string();
                    let args: Vec<i64> = event["args"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|a| a.as_i64().unwrap())
                        .collect();
                    let args = match name.as_str() {
                        "greatest_threat" => vec![args[0]],
                        "estimated_damage" => vec![args[0]],
                        "get_weapon" => vec![args[0]],
                        _ => args,
                    };
                    (name, args)
                })
                .collect();
            let mut ours = host.events.clone();
            if input["mask"].as_i64().unwrap() & 3 == 3 {
                for event in &mut ours {
                    if event.0 == "greatest_threat" {
                        event.1 = vec![3];
                    }
                }
            }
            assert_eq!(ours, native, "{name}");

            let after = &row["after"];
            let field = |key: &str| after[key].as_i64().unwrap();
            assert_eq!(pointer(host.target), field("target"), "{name}");
            assert_eq!(i64::from(host.passive), field("passive"), "{name}");
            assert_eq!(i64::from(host.last_scan), field("last_scan"), "{name}");
            assert_eq!(i64::from(host.timer.0), field("timer_start"), "{name}");
            assert_eq!(i64::from(host.timer.1), field("timer_duration"), "{name}");
            assert_eq!(
                host.health[0] as u32,
                field("estimated_health") as u32,
                "{name}"
            );
            assert_eq!(host.health[1], field("other_health"), "{name}");
            assert_eq!(
                i64::from(held),
                row["returned_al"].as_i64().unwrap(),
                "{name}"
            );
        }
    }

    /// Parity with `tools/spatial_oracle/passive_acquire_gate.json`: the
    /// original gate and CanAcquireTarget, through the production gate with a
    /// type carrying the row's flags. A token of no nodes compares as VERA's
    /// absent token. Positive counts use real planned-order ingress. Not
    /// compared: a Foot class without the Foot flag, which VERA cannot hold;
    /// and the Temporal, slave,
    /// CaptureManager, team, garrison and AreaFire-selection rows, whose
    /// inputs this fixture does not build (those arms predate the Move arms).
    #[test]
    fn passive_acquire_gate_matches_the_native_gate() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::components::NavTargetRef;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::house_state::HouseState;

        let corpus: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/passive_acquire_gate.json",
        ))
        .expect("corpus parses");
        let native_only = |input: &Value| {
            let name = input["name"].as_str().unwrap();
            input["foot"] == false
                || input["team"].is_object()
                || [
                    "warping",
                    "slave",
                    "capture_full",
                    "capture_not_full",
                    "empty_garrison",
                    "garrisoned",
                    "guard_no_weapon",
                ]
                .contains(&name)
                || name.starts_with("guard_area1")
        };
        let flag = |input: &Value, key: &str, default: bool| match &input[key] {
            Value::Bool(value) => *value,
            Value::Number(value) => value.as_i64() != Some(0),
            _ => default,
        };
        let class = |input: &Value| input["class"].as_str().unwrap_or("infantry").to_string();
        let type_name = |input: &Value| {
            let bits: String = [
                ("balloon_hover", true),
                ("simple_deployer", false),
                ("opportunity_fire", false),
                ("can_passive_acquire", true),
                ("engineer", false),
                ("armed", true),
            ]
            .iter()
            .map(|(key, default)| if flag(input, key, *default) { '1' } else { '0' })
            .collect();
            format!("{}{bits}", class(input).to_uppercase())
        };
        let rows: Vec<&Value> = corpus
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| !native_only(&row["input"]))
            .collect();
        let mut lists: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
        let mut sections = String::new();
        for row in &rows {
            let input = &row["input"];
            let name = type_name(input);
            let list = match class(input).as_str() {
                "unit" => "VehicleTypes",
                "aircraft" => "AircraftTypes",
                "building" => "BuildingTypes",
                _ => "InfantryTypes",
            };
            if lists.values().any(|names| names.contains(&name)) {
                continue;
            }
            let yes = |value: bool| if value { "yes" } else { "no" };
            sections += &format!(
                "[{name}]\nStrength=100\nBalloonHover={}\nIsSimpleDeployer={}\n\
                 OpportunityFire={}\nCanPassiveAquire={}\nEngineer={}\n{}",
                yes(flag(input, "balloon_hover", true)),
                yes(flag(input, "simple_deployer", false)),
                yes(flag(input, "opportunity_fire", false)),
                yes(flag(input, "can_passive_acquire", true)),
                yes(flag(input, "engineer", false)),
                if flag(input, "armed", true) {
                    "Primary=GUN\n"
                } else {
                    ""
                },
            );
            lists.entry(list).or_default().push(name);
        }
        let mut ini = String::from(
            "[Warheads]\n0=WH\n[GUN]\nDamage=10\nROF=10\nRange=5\nWarhead=WH\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        for (list, names) in &lists {
            ini += &format!("[{list}]\n");
            for (index, name) in names.iter().enumerate() {
                ini += &format!("{index}={name}\n");
            }
        }
        ini += &sections;
        let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).expect("gate rules");

        let mut compared = Vec::new();
        for row in &rows {
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let mut sim = Simulation::new();
            sim.install_fixture_path_grid(Some(&crate::sim::pathfinding::PathGrid::new(40, 40)));
            let owner = sim.interner.intern("Americans");
            let human = input["human"].as_bool().unwrap_or(true);
            sim.houses
                .register(HouseState::new(owner, 0, None, human, 0, 10));
            let mut entity = GameEntity::test_default(1, "X", "Americans", 10, 10);
            entity.set_owner_for_test(owner);
            entity.set_type_ref_for_test(sim.interner.intern(&type_name(input)));
            entity.set_category_for_test(match class(input).as_str() {
                "unit" => EntityCategory::Unit,
                "aircraft" => EntityCategory::Aircraft,
                "building" => EntityCategory::Structure,
                _ => EntityCategory::Infantry,
            });
            entity
                .navigation
                .set_nav_com_for_test(match &input["nav_com"] {
                    Value::Null if input.get("nav_com").is_some() => None,
                    Value::String(other) if other == "other" => Some(NavTargetRef::cell(11, 10)),
                    _ => Some(NavTargetRef::cell(10, 10)),
                });
            sim.substrate.entities.insert(entity);
            for index in 0..input["token"].as_i64().unwrap_or(0).max(0) {
                let record = crate::sim::world::planning::encode_planning_order_record(
                    &sim.substrate.entities,
                    &sim.session,
                    &sim.houses,
                    owner,
                    &crate::sim::command::Command::Move {
                        entity_id: 1,
                        target_rx: 12 + index as u16,
                        target_ry: 10,
                    },
                    None,
                )
                .unwrap();
                let envelope = crate::sim::world::world_commands::decode_native_command_record(
                    &sim.substrate.entities,
                    &sim.session,
                    &sim.houses,
                    &record,
                    sim.session.tick(),
                )
                .unwrap();
                assert!(sim.apply_command("Americans", &envelope.payload, Some(&rules)));
            }
            let mission = match input["mission"].as_str().unwrap_or("move") {
                "attack" => MissionType::Attack,
                "sleep" => MissionType::Sleep,
                "hunt" => MissionType::Hunt,
                "area_guard" => MissionType::AreaGuard,
                "guard" => MissionType::Guard,
                "none" => MissionType::None,
                _ => MissionType::Move,
            };
            assert_eq!(
                passive_acquire_gate(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.house_alliances,
                    &*sim.team_script_vm,
                    &sim.houses,
                    &sim.bombs,
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    &sim.planning,
                    sim.substrate.entities.get(1).unwrap(),
                    &rules,
                    mission,
                    sim.substrate.entities.attack_target_of(1),
                ),
                row["output"]["passes"].as_bool().unwrap(),
                "{name}"
            );
            compared.push(name);
        }
        assert_eq!(compared.len(), 35, "{compared:?}");
    }

    #[test]
    fn attack_move_paused_skips_docked_or_empty_extended_aircraft() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::ammo::TechnoAmmo;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::mission::mega_mission::MegaMission;

        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[General]\nExtendedAircraftMissions=yes\n\
                 [AircraftTypes]\n0=ORCA\n\
                 [ORCA]\nStrength=150\nSpeed=8\nAmmo=1\nAirportBound=yes\n\
                 ExtendedAircraftMissions=yes\n\
                 Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n",
            ),
            &IniFile::from_str(""),
        )
        .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
            &IniFile::from_str(""),
        ));
        assert!(
            rules.object("ORCA").is_some_and(|object| {
                object.extended_aircraft_missions(rules.general.extended_aircraft_missions)
            }),
            "the test type carries ExtendedAircraftMissions"
        );
        let mut sim = Simulation::new();
        let type_ref = sim.interner.intern("ORCA");
        let mut aircraft = GameEntity::test_default_of_category(
            1,
            "ORCA",
            "Americans",
            10,
            10,
            EntityCategory::Aircraft,
        );
        aircraft.set_type_ref_for_test(type_ref);
        aircraft.install_ammo_for_test(Some(TechnoAmmo::new(4)));
        aircraft.ammo_mut().unwrap().set_current_for_test(0);
        *aircraft.seldom.mega_mission = MegaMission::attack_move(Some(TargetKind::Cell(1, 1)));
        aircraft.position.set_exact_z_leptons_for_test(Some(1000));
        sim.substrate.entities.insert(aircraft);

        let entity = sim.substrate.entities.get(1).unwrap();
        assert!(
            entity.seldom.mega_mission.is_attack_move(),
            "the fixture is an attack-move"
        );
        assert_eq!(entity.ammo().map(|ammo| ammo.current()), Some(0));
        assert!(
            sim.interner
                .object_type(entity.type_ref(), &rules)
                .is_some_and(|object| object
                    .extended_aircraft_missions(rules.general.extended_aircraft_missions)),
            "the simulator interner resolves the extended type"
        );
        let grid = crate::map::resolved_terrain::test_flat_ground_grid(4);
        grid.stamp_dummy_cell_requested_coord(1, 1);
        assert!(
            attack_move_paused(&sim.interner, Some(&grid), entity, false, &rules),
            "empty"
        );
        assert_eq!(grid.dummy_cell_requested_coord(), (10, 10));
        let terrain = sim.map.resolved_terrain.as_ref();

        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .ammo_mut()
            .unwrap()
            .set_current_for_test(1);
        let entity = sim.substrate.entities.get(1).unwrap();
        assert!(
            !attack_move_paused(&sim.interner, terrain, entity, false, &rules),
            "airborne with rounds"
        );

        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(0));
        let entity = sim.substrate.entities.get(1).unwrap();
        assert!(
            attack_move_paused(&sim.interner, terrain, entity, false, &rules),
            "grounded"
        );
    }

    /// Phobos `AutoTargetOwnPosition`: `Retaliate_And_Scan`'s `0x7098B9` hook
    /// assigns the object's own cell, or passes the object itself to
    /// `Assign_Target` (`Self=yes`), before any held target or Greatest_Threat
    /// scan. Native `Assign_Target` folds a self target to the object's cell
    /// (`0x006FCEB8`), so both keys store the own cell on a stock unit.
    /// `CanPassiveAquire=no` still gates the caller.
    #[test]
    fn autofire_revenge_auto_target_own_position_forces_the_own_cell_and_needs_passive_acquire() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::world::intern_rule_type_ids;

        fn rules(self_target: bool, can_passive: bool) -> RuleSet {
            let self_key = if self_target {
                "AutoTargetOwnPosition.Self=yes\n"
            } else {
                ""
            };
            let passive = if can_passive {
                ""
            } else {
                "CanPassiveAquire=no\n"
            };
            let ini = format!(
                "[General]\nPhobos=yes\n\
                 [Countries]\n0=Americans\n1=Russians\n\
                 [VehicleTypes]\n0=AUTO\n1=TANK\n2=PLAIN\n3=AUTO2\n\
                 [WeaponTypes]\n0=GUN\n\
                 [Projectiles]\n0=P\n[P]\nInviso=yes\n\
                 [Warheads]\n0=WH\n[WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                 [GUN]\nDamage=10\nRange=6\nROF=20\nSpeed=100\nProjectile=P\nWarhead=WH\nOmniFire=yes\n\
                 [AUTO]\nOwner=Americans\nStrength=500\nArmor=heavy\nSpeed=6\nROT=5\nSight=9\nAmmo=20\n\
                 Primary=GUN\nAutoTargetOwnPosition=yes\n{self_key}{passive}\
                 [PLAIN]\nOwner=Americans\nStrength=500\nArmor=heavy\nSpeed=6\nROT=5\nSight=9\n\
                 Primary=GUN\n\
                 [AUTO2]\nOwner=Americans\nStrength=500\nArmor=heavy\nSpeed=6\nROT=5\nSight=9\nAmmo=20\n\
                 Primary=GUN\nAutoTargetOwnPosition=yes\n\
                 [TANK]\nOwner=Russians\nStrength=500\nArmor=heavy\nSpeed=6\nROT=5\nSight=6\n"
            );
            RuleSet::from_ini_with_fixed_art_for_test(
                &crate::sim::arena_fixture::clear_ground_ini(&ini),
                &IniFile::from_str(""),
            )
            .expect("auto target rules")
        }

        fn run(
            self_target: bool,
            can_passive: bool,
        ) -> (
            Option<TargetKind>,
            bool,
            crate::sim::combat::fire_error::FireError,
            i32,
            i32,
        ) {
            use crate::sim::combat::fire_error::FireError;
            let rules = rules(self_target, can_passive);
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA170);
            intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let scanner = sim
                .spawn_object("AUTO", "Americans", 12, 12, 0, &rules)
                .expect("AUTO");
            assert!(sim.apply_command(
                "Americans",
                &crate::sim::command::Command::Guard {
                    entity_id: scanner,
                    target: Some(TargetKind::Cell(12, 12)),
                },
                Some(&rules),
            ));
            let enemy = sim
                .spawn_object("TANK", "Russians", 15, 12, 0, &rules)
                .expect("TANK");
            crate::sim::arena_fixture::discover(&mut sim, enemy);
            let owner = sim.substrate.entities.get(scanner).unwrap().owner();
            sim.fog.mark_visible_for_owner(owner, 15, 12);
            sim.session.set_binary_frame_for_test(100);
            sim.substrate
                .entities
                .passive_scan_mut_for_test(scanner)
                .unwrap()
                .timer_mut_for_test()
                .clear();
            passive_acquire_step(&mut sim, scanner, &rules, &mut ObjectAiCtx::default());
            let target = sim.substrate.entities.attack_target_of(scanner);
            let acquired = sim
                .substrate
                .entities
                .passive_scan(scanner)
                .unwrap()
                .acquired();
            let initial_fire_error = target.map_or(FireError::Illegal, |cell| {
                sim.selected_weapon_fire_error(&rules, scanner, cell, true)
            });
            let ammo_before = sim
                .substrate
                .entities
                .get(scanner)
                .unwrap()
                .ammo()
                .map(|ammo| ammo.current())
                .unwrap_or(0);
            let mut effects = crate::sim::world::FrameEffects::default();
            if acquired {
                sim.commit_fire_visit(
                    crate::sim::combat::world_fire::FireVisit::UnitTarget(scanner),
                    &rules,
                    None,
                    &mut effects,
                );
            }
            let ammo_after = sim
                .substrate
                .entities
                .get(scanner)
                .unwrap()
                .ammo()
                .map(|ammo| ammo.current())
                .unwrap_or(0);
            (
                target,
                acquired,
                initial_fire_error,
                ammo_before,
                ammo_after,
            )
        }

        let (cell, acquired, initial_fire_error, ammo_before, ammo_after) = run(false, true);
        assert_eq!(
            cell,
            Some(TargetKind::Cell(12, 12)),
            "Self=no targets the unit's own cell despite an enemy in reach"
        );
        assert!(acquired, "the forced target is marked passively acquired");
        assert_eq!(
            initial_fire_error,
            crate::sim::combat::fire_error::FireError::Ok,
            "the forced own-cell target passes SelectWeapon/GetFireError"
        );
        assert!(
            ammo_after < ammo_before,
            "the unit actually fires at its own cell: ammo {ammo_before} -> {ammo_after}"
        );

        let (self_cell, acquired, initial_fire_error, ammo_before, ammo_after) = run(true, true);
        assert_eq!(
            self_cell,
            Some(TargetKind::Cell(12, 12)),
            "Self=yes passes the object itself to Assign_Target, whose 0x006FCEB8 arm stores its cell"
        );
        assert!(acquired);
        assert_eq!(
            initial_fire_error,
            crate::sim::combat::fire_error::FireError::Ok,
            "Self=yes keeps the own-cell target fireable"
        );
        assert!(
            ammo_after < ammo_before,
            "Self=yes actually fires at its own cell: ammo {ammo_before} -> {ammo_after}"
        );

        let (none, acquired, initial_fire_error, ammo_before, ammo_after) = run(true, false);
        assert_eq!(none, None, "CanPassiveAquire=no blocks passive acquisition");
        assert!(!acquired);
        assert_eq!(
            initial_fire_error,
            crate::sim::combat::fire_error::FireError::Illegal
        );
        assert_eq!(ammo_after, ammo_before, "no acquired target means no shot");
    }

    /// Phobos `FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:888-890`): a
    /// conversion away from `AutoTargetOwnPosition=` calls `SetTarget(null)`,
    /// while a conversion between two enabled types keeps the forced target.
    #[test]
    fn autofire_revenge_conversion_clears_auto_target_own_position_target() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::object_type::ObjectCategory;
        use crate::rules::superweapon_type::DeliveryType;
        use crate::sim::world::intern_rule_type_ids;

        let ini = "[General]\nPhobos=yes\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [VehicleTypes]\n0=AUTO\n1=TANK\n2=PLAIN\n3=AUTO2\n\
             [WeaponTypes]\n0=GUN\n\
             [Projectiles]\n0=P\n[P]\nInviso=yes\n\
             [Warheads]\n0=WH\n[WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [GUN]\nDamage=10\nRange=6\nROF=20\nSpeed=100\nProjectile=P\nWarhead=WH\n\
             [AUTO]\nOwner=Americans\nStrength=500\nArmor=heavy\nSpeed=6\nSight=9\n\
             Primary=GUN\nAutoTargetOwnPosition=yes\n\
             [PLAIN]\nOwner=Americans\nStrength=500\nArmor=heavy\nSpeed=6\nSight=9\n\
             Primary=GUN\n\
             [AUTO2]\nOwner=Americans\nStrength=500\nArmor=heavy\nSpeed=6\nSight=9\n\
             Primary=GUN\nAutoTargetOwnPosition=yes\n\
             [TANK]\nOwner=Russians\nStrength=500\nArmor=heavy\nSpeed=6\nSight=6\n";
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(ini),
            &IniFile::from_str(""),
        )
        .expect("conversion auto target rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA171);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let scanner = sim
            .spawn_object("AUTO", "Americans", 12, 12, 0, &rules)
            .expect("AUTO");
        let enemy = sim
            .spawn_object("TANK", "Russians", 15, 12, 0, &rules)
            .expect("TANK");
        crate::sim::arena_fixture::discover(&mut sim, enemy);
        let owner = sim.substrate.entities.get(scanner).unwrap().owner();
        sim.fog.mark_visible_for_owner(owner, 15, 12);
        sim.session.set_binary_frame_for_test(100);
        sim.substrate
            .entities
            .passive_scan_mut_for_test(scanner)
            .unwrap()
            .timer_mut_for_test()
            .clear();
        passive_acquire_step(&mut sim, scanner, &rules, &mut ObjectAiCtx::default());
        assert_eq!(
            sim.substrate.entities.attack_target_of(scanner),
            Some(TargetKind::Cell(12, 12)),
            "the enabled type first acquires its own cell"
        );
        let convert = |sim: &mut crate::sim::world::Simulation, id: &str| {
            let target = DeliveryType {
                category: ObjectCategory::Vehicle,
                id: id.to_owned(),
            };
            sim.convert_techno_type(
                scanner,
                &target,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
        };
        assert!(convert(&mut sim, "AUTO2"));
        assert_eq!(
            sim.substrate.entities.attack_target_of(scanner),
            Some(TargetKind::Cell(12, 12)),
            "another enabled type keeps the target"
        );
        assert!(convert(&mut sim, "PLAIN"));
        assert_eq!(
            sim.substrate.entities.attack_target_of(scanner),
            None,
            "converting to a type without AutoTargetOwnPosition clears the target"
        );
    }
}
