//! `AircraftClass`'s missions. `MissionClass::AI @ 0x005B3060` runs an
//! aircraft's current mission handler (jump table `0x005B34E8`) once its
//! mission timer is due and restarts the timer with the frames the handler
//! returns ([`dispatch_mission`]). Every handler keeps its state in
//! Mission+0xBC (`MissionCom::handler_state`), which Commence and Assign zero.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/components, sim/combat, sim/docking, rules/.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

mod airfield;
pub mod attack_mission;
pub mod carryall;
pub mod drop_payload;
pub(crate) mod enter_mission;
pub(crate) mod fire_at;
pub(crate) mod guard_mission;
mod hunt_mission;
mod idle_entry;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use idle_entry::record_idle_calls_for_test;
pub(crate) use idle_entry::{IdleEntry, enter_idle_mode_for, enter_idle_mode_with};
pub(crate) mod landing_base;
mod leave_map;
pub(crate) mod move_mission;
pub mod paradrop_mission;
mod patrol_mission;
pub(crate) mod reinforcement_spawn;
mod retreat_mission;
pub(crate) mod spyplane_mission;
mod trailer;

#[cfg(all(test, tests_sim_a_b))]
mod ai_head_tests;
pub(crate) mod kratos_attitude;
#[cfg(all(test, tests_sim_a_b))]
mod kratos_attitude_tests;
#[cfg(all(test, tests_sim_a_b))]
mod foot_mission_tests;
#[cfg(all(test, tests_sim_a_b))]
mod release_tests;
#[cfg(all(test, tests_sim_a_b))]
mod trailer_tests;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::carryall::is_carryall;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::{MISSION_STUB_FRAMES, MissionId, MissionType};
use crate::sim::projectile::ProjectileStore;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::aircraft_approach;
use crate::sim::world::aircraft_approach_face;
use crate::sim::world::aircraft_begin_attack;
use crate::sim::world::aircraft_reengage;
use crate::sim::world::aircraft_reengage_state;
use crate::sim::world::damage_consequences::DamageCommitReceipt;
use crate::sim::world::{FrameEffects, ObjectAiCtx, Simulation};
pub(crate) use airfield::aircraft_find_docking_bay;
pub(crate) use airfield::aircraft_nearest_friendly_airfield_cell;
pub(crate) use leave_map::aircraft_may_leave_map;
pub(crate) use leave_map::remove_aircraft_off_map;
use std::ops::ControlFlow;
pub(crate) use trailer::emit_aircraft_trailer;

/// Techno `+0x3D4` (VERA name; the native name is unconfirmed): the object
/// was placed for a mission rather than for its owner to command. The
/// constructor clears it (`0x006F2F55`); Aircraft UnLimbo writes the stock
/// Selectable/Landable/camera answer, or Phobos `IsALoaner` when authored,
/// and every other writer only sets it ([`Self::mark`]):
/// - `AircraftClass::Unlimbo` (`0x004143EB`), for a type that is not
///   `Selectable=`, not `Landable=` or whose weapon 0 is a Camera;
/// - the reinforcement spawners, `TeamTypeClass::SpawnReinforcements`
///   (`0x0065DBF2`, the drop pod plane) and `CreateReinforcementMembers`
///   (`0x0065DFA1`, an air transport with an unload script);
/// - `HouseClass::SendParadropPlanes` (`0x0065E6BE`) and `SendSpyPlanes`
///   (`0x0065EB10`).
///
/// `Create_Air_Reinforcement` (`0x0065E8FF`) sets it for AirstrikeClass's
/// planes too. Never infer the flag from the
/// current type, mission, cargo or `+0x3D5`. The aircraft missions read it
/// to leave the map, and the ordinary click action (`0x00692766`) reads it;
/// forced `ObjectSelect @ 0x005F4578` has a separate vt+0xA0 prerequisite.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct MissionOnly(bool);

impl MissionOnly {
    /// Whether the object is mission-only.
    pub(crate) const fn get(self) -> bool {
        self.0
    }

    /// Mark the object mission-only, for the rest of its life.
    pub fn mark(&mut self) {
        self.0 = true;
    }

    /// Apply an authored `IsALoaner` at UnLimbo. `no` must clear the stock
    /// determination as well as `yes` setting it.
    pub(crate) fn apply_is_a_loaner(&mut self, value: bool) {
        self.0 = value;
    }
}

/// Batch driver for fixtures that dispatch every aircraft without the live
/// object pass, returning the aircraft whose visit was a strike. Production
/// dispatches each aircraft in its own LogicVector slot through
/// [`dispatch_mission`].
#[cfg(any(test, feature = "test-support"))]
pub fn tick_aircraft_missions(
    sim: &mut Simulation,
    rules: &RuleSet,
) -> std::collections::BTreeSet<u64> {
    let order = sim.substrate.logic.snapshot();
    order
        .into_iter()
        // This batch fixture has no resident overlay table.
        .filter(|&id| dispatch_mission(sim, id, rules, &mut ObjectAiCtx::default()).is_some())
        .collect()
}

/// Mission+0xBC as Mission_Move's and Mission_Attack's switches read it; a
/// value past a byte reads as a state past each of their cases.
pub fn handler_state(mission: crate::sim::mission::MissionCom) -> u8 {
    u8::try_from(mission.handler_state()).unwrap_or(u8::MAX)
}

/// Mission_Attack's state while Attack is the current mission (`+0xAC`) of
/// aircraft `entity`. `TechnoClass::Assign_Target` (`0x006FCDB0`) reads both
/// in its aircraft arm (`0x006FCE27..0x006FCE3B`).
pub(crate) fn attack_state(
    entity: &GameEntity,
    mission: crate::sim::mission::MissionCom,
) -> Option<u8> {
    (entity.category() == EntityCategory::Aircraft
        && mission.current() == MissionId::from_known(MissionType::Attack))
    .then(|| handler_state(mission))
}

/// The missions whose `+0x6D2` latch `AircraftClass::AI`'s head keeps: the
/// zero entries of its byte table `0x004151C0`, indexed by `+0xAC - 1`
/// (Attack, ParadropOverfly, SpyplaneApproach, SpyplaneOverfly).
const LATCH_KEEPING_MISSIONS: [MissionType; 4] = [
    MissionType::Attack,
    MissionType::ParadropOverfly,
    MissionType::SpyplaneApproach,
    MissionType::SpyplaneOverfly,
];

/// `AircraftClass::AI @ 0x00414BB0`'s head, before its TemporalClass::Update
/// (`0x00414BDB`): `+0x6D2` clears (`0x00414BD4`) unless the current mission
/// is one of [`LATCH_KEEPING_MISSIONS`]. The test is `DEC EAX; CMP EAX,0x1E;
/// JA` on `+0xAC`, so Sleep, NONE and any id past 31 clear too.
///
/// Assign_Mission (`0x005B2FD0`), Override_Mission (`0x005B3650`) and
/// Restore_Mission (`0x004D8F80`) write `+0xAC` without Commence's clear, so a
/// latched aircraft moved by a damage retaliation or a target expiry's
/// Restore relies on this clear to become ready (`0x0041B5F0`) again.
pub(crate) fn ai_head_latch_clear(
    entity: &mut GameEntity,
    mission: crate::sim::mission::MissionCom,
) {
    if entity.mission_leaf.as_aircraft().is_none() {
        return;
    }
    let keeps = mission
        .current()
        .known()
        .is_some_and(|mission| LATCH_KEEPING_MISSIONS.contains(&mission));
    if !keeps {
        entity.mission_leaf.set_aircraft_action_latch(false);
    }
}

/// Patrol restarted from its first state: Mission+0xBC 0 and `+0x6D2` clear.
/// Aircraft Enter_Idle_Mode writes it after restoring Patrol
/// (`0x00417719..0x00417723`).
pub(crate) fn restart_patrol(
    entity: &mut GameEntity,
    mission: &mut crate::sim::mission::MissionCom,
) {
    mission.set_handler_state(0);
    entity.mission_leaf.set_aircraft_action_latch(false);
}

/// The aircraft-Patrol arm `TechnoClass` runs after a Restore_Mission (vt+0x1F8)
/// on a target's detach: an Aircraft (`WhatAmI` vt+0x2C == 2) whose current
/// mission is now Patrol (0x19) restarts it ([`restart_patrol`]).
/// PointerExpired's suspended arm (`0x00707A4B..0x00707A6C`) and the detach
/// sweep (`0x0070D50D..0x0070D532`) share it.
pub(crate) fn restart_patrol_after_restore(
    entity: &mut GameEntity,
    mission: &mut crate::sim::mission::MissionCom,
) {
    if entity.category() == EntityCategory::Aircraft
        && mission.current() == MissionId::from_known(MissionType::Patrol)
    {
        restart_patrol(entity, mission);
    }
}

/// `MissionClass::AI @ 0x005B3060` for aircraft `id`: an alive aircraft whose
/// mission timer is due runs its current mission's handler and restarts the
/// timer with the frames it returns. `FootClass::AI @ 0x004DA530` runs it
/// before locomotor Process (`+0x40`), so the handlers' Scenario draws and
/// NavCom reservations interleave with the other objects' AI in Logic order.
///
/// The handlers: Mission_Move (`0x004166E0`, [`move_mission`]; a Carryall's
/// `0x00416D50`, [`carryall`]),
/// Mission_Attack (`0x00417FE0`, [`attack_mission`]), Mission_Guard for
/// Guard and Sticky and Mission_AreaGuard ([`guard_mission`]), Mission_Enter
/// ([`enter_mission`]), Mission_Hunt (`0x00414A80`, [`hunt_mission`]),
/// Mission_Retreat (`0x00415A50`), Mission_Unload (`0x004151E0`), the
/// paradrop plane's two (`0x004158E0`, `0x00415960`) and the Spy Plane's two
/// (vt+0x26C, vt+0x270).
///
/// A Mission_Attack strike visit (states 4..9) fires inside this visit, as
/// every FireAt of `0x00417FE0` does, before the aircraft's passive block
/// and Fly Process; its damage receipt is returned.
///
/// Every other slot of the aircraft's table is a MissionClass stub that
/// returns 450 frames (`0x005B2E10..0x005B2FB0`): Sleep, Harmless, Ambush,
/// Harvest, Return, Stop, Construction, Selling, Repair, Missile, Open and
/// Wait, and the Sleep slot QMove, Attack Move (29), NONE and any id past
/// 0x1F reach (`0x005B30BB`, `0x005B34C4`). An attack-move order never queues
/// 29 for an aircraft: its type refuses to attack-move, so
/// `Assign_Target_Command` answers Move.
///
/// The Foot missions an aircraft shares with the ground classes run the same
/// bodies the Unit and Infantry dispatch runs: Capture and Sabotage
/// (`FootClass::Mission_Capture @ 0x004D4B20`), Eaten (`0x004D4CB0`) and
/// Rescue (`0x004DDF90`). AircraftClass keeps those three addresses in its
/// own slots: the retail table at `0x007E22A4` holds `4D4B20` at `vt+0x214`,
/// `4D4CB0` at `vt+0x218` and `4DDF90` at `vt+0x258`. Their timers are
/// rearmed as gamemd's are, so an aircraft on one of them no longer hovers
/// over its destination with the timer due.
///
/// The bodies keep their native class tests: the capturer's building
/// destination and the Occupier exclusion belong to an infantryman, and the
/// idle and scatter exits run the receiver's own `Enter_Idle_Mode` (vt+0x484,
/// `AircraftClass::Enter_Idle_Mode @ 0x004176F0`) through
/// [`crate::sim::world::enter_idle_mode`] and the aircraft arm of
/// [`crate::sim::world::Simulation::scatter`].
///
/// RESIDUALS: [`crate::sim::mission::rescue`] records the two steps an
/// aircraft on Rescue still lacks, the approach (`0x004DDFEB`, whose Foot
/// body refuses an aircraft) and the House500200 home cell (only its
/// Unit/Infantry arm is ported). An aircraft that reaches the idle exit of
/// Capture or Eaten runs `AircraftClass::Enter_Idle_Mode @ 0x004176F0`,
/// which may fly it to its airfield, dock it, retreat it or, with
/// `AirportBound=`, crash it; the ground classes' idle exit does none of
/// those. Trigger: an aircraft on Capture or Eaten whose body reaches the
/// idle exit. Effect: the aircraft may leave the mission for its airfield.
/// Frequency: VERA's only Rescue producer queues on infantry and units, so
/// an aircraft on these missions comes from a map or a trigger. Downstream
/// risk: an aircraft given Capture or Eaten by a map leaves for its airfield
/// instead of holding the captured cell.
pub(crate) fn dispatch_mission(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> Option<DamageCommitReceipt> {
    let now = sim.session.binary_frame();
    let (entity, hot) = sim.substrate.entities.get_with_hot(id)?;
    let mission = hot.mission();
    if entity.category() != EntityCategory::Aircraft
        || !(hot.status().is_active()
            && hot.is_alive()
            && mission.dispatch_timer().due(now))
    {
        return None;
    }
    let registry = ctx.overlay_registry;
    let delay = match mission.current().known() {
        Some(MissionType::Move) => {
            let state = handler_state(mission);
            // The Move slot `0x004166C0`: a `Carryall=` type (Type+0xDFC)
            // tail-jumps to Mission_Move_Carryall `0x00416D50`.
            let (next, delay) = if is_carryall(&sim.substrate.entities, &sim.interner, id, rules) {
                sim.aircraft_move_carryall(id, state, rules, &mut ctx.effects)
            } else {
                sim.aircraft_move(id, state, rules, &mut ctx.effects)
            };
            write_state(&mut sim.substrate, id, state, next);
            delay
        }
        Some(MissionType::Attack) => {
            let state = handler_state(mission);
            let Some((next, delay)) = attack_visit(sim, id, state, rules, &mut ctx.effects) else {
                // The strike writes its own state and epilogue
                // (`combat::aircraft_release`).
                return Some(sim.commit_fire_visit(
                    crate::sim::combat::world_fire::FireVisit::AircraftStrike(id),
                    rules,
                    registry,
                    &mut ctx.effects,
                ));
            };
            write_state(&mut sim.substrate, id, state, next);
            delay
        }
        Some(MissionType::Guard | MissionType::Sticky) => {
            sim.aircraft_mission_guard(id, rules, ctx)
        }
        Some(MissionType::AreaGuard) => sim.aircraft_mission_area_guard(id, rules, ctx),
        // A stock aircraft can still be servicing a dock when a Move
        // destination arrives. Only Phobos treats that as an invalid sleep.
        Some(MissionType::Sleep) if rules.phobos() => idle_entry::aircraft_mission_sleep(
            entity.navigation.nav_com(),
            entity.ammo().and_then(|ammo| ammo.dock()),
            || {
                enter_idle_mode_for(sim, id, rules, &mut ctx.effects);
            },
        ),
        Some(MissionType::Enter) => sim.aircraft_mission_enter(id, rules, &mut ctx.effects),
        Some(MissionType::Hunt) => sim.aircraft_mission_hunt(id, rules, ctx),
        Some(MissionType::Patrol) => sim.aircraft_mission_patrol(id, rules, ctx),
        Some(MissionType::Retreat) => {
            let delay = retreat_mission::retreat(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &mut sim.scenario_rng,
                &sim.houses,
                rules,
                &sim.interner,
                &sim.map,
                id,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            delay
        }
        Some(MissionType::Unload) => {
            crate::sim::transport_unload::mission_unload(sim, id, rules, registry, &mut ctx.effects)
        }
        Some(MissionType::ParadropApproach) => {
            let delay = paradrop_mission::approach(
                &mut sim.substrate,
                &sim.terrain_objects,
                &sim.projectiles,
                sim.map.resolved_terrain.as_ref(),
                id,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            delay
        }
        Some(MissionType::ParadropOverfly) => {
            paradrop_mission::overfly(sim, id, rules, &mut ctx.effects)
        }
        Some(MissionType::SpyplaneApproach) => {
            spyplane_mission::approach(sim, id, rules, &mut ctx.effects)
        }
        Some(MissionType::SpyplaneOverfly) => {
            let delay = spyplane_mission::overfly(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &mut sim.substrate.call_follow_ups,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.projectiles,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.map.path_grid,
                &sim.map.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                rules,
                &mut ctx.effects,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            delay
        }
        Some(MissionType::Capture | MissionType::Sabotage) => {
            // `FootClass::Mission_Capture @ 0x004D4B20`, which Infantry,
            // Unit and Aircraft share (the retail table at `0x007E22A4`
            // holds it at `vt+0x214`).
            crate::sim::mission::capture::mission_capture(
                sim,
                rules,
                registry,
                id,
                &mut ctx.effects,
            )
        }
        Some(MissionType::Eaten) => {
            // `FootClass::Mission_Eaten @ 0x004D4CB0` (`vt+0x218`).
            crate::sim::mission::eaten::mission_eaten(sim, rules, registry, id, &mut ctx.effects)
        }
        Some(MissionType::Rescue) => {
            // `FootClass::Mission_Rescue @ 0x004DDF90`; AircraftClass keeps
            // that address in its own Rescue slot (`vt+0x258`).
            crate::sim::mission::rescue::mission_rescue(sim, rules, registry, id, &mut ctx.effects)
        }
        _ => MISSION_STUB_FRAMES,
    };
    if let Some(mission) = sim.substrate.entities.mission_mut(id) {
        mission.write_dispatch_epilogue(now as i32, delay);
    }
    None
}

/// `ObjectClass::Distance_To @ 0x005F6440` from the aircraft; a NULL target
/// answers 0 (`0x005F644B..0x005F6456`).
fn target_distance(
    entity_store: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    target: Option<crate::sim::combat::TargetKind>,
) -> i32 {
    let entities = entity_store;
    target
        .zip(entities.get(id))
        .and_then(|(target, plane)| {
            crate::sim::combat::object_distance_to(
                plane.stable_id(),
                &target,
                entity_store,
                terrain_objects,
                projectiles,
                terrain,
            )
        })
        .unwrap_or(0)
}

/// Whether the aircraft has no NavCom (`+0x5A4`).
fn nav_com_absent(entities: &EntityStore, id: u64) -> bool {
    entities
        .get(id)
        .is_some_and(|plane| plane.navigation.nav_com().is_none())
}

/// Mission+0xBC after a Mission_Move or Mission_Attack visit that read
/// `read` and left `next`. Those handlers write it only where it changes,
/// and never after their `Enter_Idle_Mode(0, 1)` (vt+0x484), whose Commence
/// zeroes it. The stores are the handlers' own: Mission_Move_NonCarryall
/// (`0x004166E0`) at `0x0041675D..0x00416AB6`, Mission_Move_Carryall
/// (`0x00416D50`) at `0x00416EFF..0x004172A6`, Mission_Attack (`0x00417FE0`)
/// at `0x0041801B..0x00418D17`.
fn write_state(substrate: &mut crate::sim::world::ObjectSubstrate, id: u64, read: u8, next: u8) {
    if next != read
        && let Some(mission) = substrate.entities.mission_mut(id)
    {
        mission.set_handler_state(u32::from(next));
    }
}

/// One Mission_Attack visit in the aircraft's dispatch: its state and delay,
/// or `None` for a strike visit (states 4..9), which fires through the
/// receiver, where VERA's FireAt lives (`combat::aircraft_release`).
fn attack_visit(
    sim: &mut Simulation,
    id: u64,
    state: u8,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> Option<(u8, i32)> {
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        attack_mission::enter_attack_state(entity, state);
    }
    Some(match state {
        0 => aircraft_begin_attack(&sim.substrate.entities, &sim.terrain_objects, id),
        1 => {
            let set = aircraft_reengage(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.substrate.spawn_managers,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.fog,
                sim.map.resolved_terrain.as_ref(),
                id,
                rules,
            );
            sim.apply_call_follow_ups(rules, frame_effects);
            aircraft_reengage_state(
                &sim.substrate.entities,
                &mut sim.scenario_rng,
                id,
                set,
                rules,
            )
        }
        3 => {
            let state = match aircraft_approach(
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.interner,
                &sim.terrain_objects,
                &sim.projectiles,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            ) {
                ControlFlow::Break(state) => state,
                ControlFlow::Continue(target) => {
                    sim.apply_call_follow_ups(rules, frame_effects);
                    let state = aircraft_approach_face(
                        &mut sim.substrate.entities,
                        &mut sim.substrate.call_follow_ups,
                        &sim.substrate.voxel_anims,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.projectiles,
                        sim.map.resolved_terrain.as_ref(),
                        sim.session.binary_frame(),
                        id,
                        target,
                        rules,
                    );
                    sim.apply_call_follow_ups(rules, frame_effects);
                    state
                }
            };
            (state, 1)
        }
        // Each strike state opens with its own Target and Ammo test
        // (`attack_mission::strike_leaves`).
        4..=9 => return None,
        10 => sim.aircraft_exit(id, rules, frame_effects),
        // State 2 (`0x00418D1D`) is the epilogue alone. Mission_Attack runs
        // as the Attack mission's handler, so its epilogue reads Attack's
        // Rate.
        state => (
            state,
            crate::sim::mission::authority::rate_epilogue(
                rules,
                MissionType::Attack,
                &mut sim.scenario_rng,
            ),
        ),
    })
}
