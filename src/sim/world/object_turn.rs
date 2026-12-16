//! One live object turn: AI, locomotor tails and synchronous cell/lifecycle effects.
//!
//! The master frame owns phase order. This owner completes one object's effects
//! before the live Logic cursor advances; no lifecycle work is deferred to a
//! batch tail. Native order and coordinate evidence remain beside each seam.

#[path = "actor_pass.rs"]
mod actor_pass;
#[path = "combat_phase.rs"]
mod combat_phase;
#[path = "movement_phase.rs"]
mod movement_phase;
#[cfg(all(test, tests_sim_world_t_z))]
pub(super) use movement_phase::serial_arrivals_for_test;

use super::{Simulation, techno_ai};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::carryall::carryall_carry_cargo;
use crate::sim::aircraft::emit_aircraft_trailer;
use crate::sim::aircraft::remove_aircraft_off_map;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_firestorm::ares_foot_firestorm;
use crate::sim::ares_tiberium::ares_foot_tiberium_heal;
use crate::sim::cloak_disguise::update_unit_disguise;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::module_motion_active;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::limpet::wrap_drone_stage;
use crate::sim::mission::authority::queue_mission;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::begin_track_end_continuation;
use crate::sim::movement::complete_pending_order;
use crate::sim::movement::foot_idle_scatter;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::foot_path_request_runs;
use crate::sim::movement::infantry_action::infantry_crash_impact;
use crate::sim::movement::locomotor_owner::try_end_piggyback;
use crate::sim::movement::path_batch::finish_batched_path_searches;
use crate::sim::movement::process_mech_head;
use crate::sim::movement::run_walk_boundary;
use crate::sim::movement::teleport_movement::process_teleport;
use crate::sim::movement::teleport_movement::teleport_warp_anim;
use crate::sim::movement::track_process_prefix;
use crate::sim::movement::track_turn::track_process_rest_tail;
use crate::sim::movement::{self, teleport_movement};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::trigger_runtime::dispatch_airborne_cell_tag_event;
use crate::sim::visceroid::unit_update_visceroid;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::client_world;
use crate::sim::world::crash::aircraft_crash_smoke;
use crate::sim::world::follow_ups::has_world_follow_ups;
use crate::sim::world::idle_sleep::sleep_after_turn;
use crate::sim::world::lifecycle::lose_projectile_targets;
use crate::sim::world::playfield_membership::promote_balloon_playfield_membership_before_process;
#[cfg(debug_assertions)]
use crate::sim::world::quiet_units::check_quiet;
use crate::sim::world::shroud_refresh::fog_viewers;
use crate::sim::world::shroud_refresh::refresh_high_flying_sight_before_process;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::sim_object_admission::{WARM_AHEAD, next_live_object};
use crate::sim::world::steady_ai::mark_resting_after_pass;
use crate::sim::world::techno_ai::finish_batched_scans;
use crate::sim::world::techno_ai::object_ai_post_movement_promote_one;
use crate::sim::world::turn_streams::begin_turn_streams;
use crate::sim::world::turn_streams::end_turn_streams;
use crate::sim::world::turn_streams::enter_turn_stream;
use crate::sim::world::turn_streams::enter_turn_stream_phase;
use crate::sim::world::turn_streams::leave_turn_stream;
use crate::sim::world::unit_repair_seek::unit_ai_seek_repair;
use crate::sim::world::world_spawn::entity_object_type;

/// Reusable per-pass scratch buffers for [`Simulation::advance_live_object_pass`]
/// so large per-tick vectors retain heap capacity across ticks instead of
/// triggering `malloc`/`madvise` churn every frame. Never serialized or hashed.
#[derive(Default)]
pub struct PassScratch(Option<Box<PassScratchState>>);

impl Clone for PassScratch {
    fn clone(&self) -> Self {
        Self(None)
    }
}

#[derive(Default)]
struct PassScratchState {
    initial_logic: Vec<u64>,
    non_entities: Vec<usize>,
    deferred_phase1: Vec<usize>,
    candidates: Vec<movement::parallel_pass::MoveCandidate>,
    clock_buckets: Vec<Vec<crate::sim::entity_store::ParallelClockEntry>>,
    clock_candidates: Vec<(u32, movement::parallel_pass::MoveCandidate)>,
    /// Dense slot -> `initial_logic` index for parallel-committed `Entry::Clock`
    /// entries on recovery frames (`u32::MAX` when absent), reused across ticks.
    clock_logic_idx_by_slot: Vec<u32>,
    /// Reverse-sorted `(clock_logic_idx, entity_id)` entries whose estimated
    /// health was debited by an earlier serial scan on a recovery frame.
    pending_clock_recovers: Vec<(usize, u64)>,
    serial_clock_fallbacks: Vec<usize>,
    exception_candidates: Vec<(u32, movement::parallel_pass::MoveCandidate)>,
    bullet_ids: Vec<u64>,
    stepped_appended_bullets: Vec<u64>,
    anim_ids: Vec<u64>,
    stepped_appended_anims: Vec<u64>,
    other_non_entities: Vec<u64>,
    admission: super::parallel_ai::Batch,
    movement: movement::parallel_pass::MovementScratch,
    fire: crate::sim::combat::parallel_fire::Batch,
}

impl PassScratchState {
    fn clear(&mut self) {
        self.initial_logic.clear();
        self.non_entities.clear();
        self.deferred_phase1.clear();
        self.candidates.clear();
        for bucket in &mut self.clock_buckets {
            bucket.clear();
        }
        self.clock_candidates.clear();
        self.pending_clock_recovers.clear();
        self.serial_clock_fallbacks.clear();
        self.exception_candidates.clear();
        self.bullet_ids.clear();
        self.stepped_appended_bullets.clear();
        self.anim_ids.clear();
        self.stepped_appended_anims.clear();
        self.other_non_entities.clear();
        self.admission.clear();
        self.movement.clear();
        self.fire.clear();
    }
}

/// Whether this Foot visit reaches the shared body-counter cadence.
///
/// An entry-active TubeMovement owns the UnitClass AI call and returns before
/// FootClass AI. Tube state armed later during an ordinary Foot visit does not
/// retroactively suppress work already reached by that visit, so only the
/// entry snapshot belongs in this admission predicate.
pub(super) fn foot_body_counter_admitted(tube_active_at_entry: bool) -> bool {
    !tube_active_at_entry
}

/// `UnitClass::AI` (`0x007360C0`) and `InfantryClass::AI` (`0x0051BAB0`)
/// give an object holding a tube (`Foot+0x684`) the whole turn
/// ([`Simulation::tube_object_turn`]).
fn tube_active(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
) -> bool {
    !status.is_dying()
        && matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        )
        && entity.active_tube().is_some()
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "track_object_turn_tests.rs"]
mod track_object_turn_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "forced_track_object_turn_tests.rs"]
mod forced_track_object_turn_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "teleport_anim_object_turn_tests.rs"]
mod teleport_anim_object_turn_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "per_cell_object_turn_tests.rs"]
mod per_cell_object_turn_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "airborne_cell_tag_tests.rs"]
mod airborne_cell_tag_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "periodic_cell_object_turn_tests.rs"]
mod periodic_cell_object_turn_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "object_turn_lookup_tests.rs"]
mod object_turn_lookup_tests;

#[derive(Default)]
pub(super) struct LiveObjectPassOutcome {
    /// Foots that executed TubeMovement instead of their locomotor. A mover
    /// which just left already has an empty tube byte.
    pub(super) tube_turns: std::collections::BTreeSet<u64>,
    pub destroyed_structure: bool,
    pub bridge_state_changed: bool,
    ownership_changed: bool,
}

impl LiveObjectPassOutcome {
    pub(super) fn ownership_changed(&self) -> bool {
        self.ownership_changed
    }
}

#[derive(Default)]
pub(crate) struct GroundLocomotorOutcome {
    pub(super) movement: movement::MovementTickStats,
    pub(super) bridge_state_changed: bool,
}

#[derive(Default)]
pub(super) struct ObjectTurnOutcome {
    tube_turn: bool,
    movement: movement::MovementTickStats,
    destroyed_structure: bool,
    bridge_state_changed: bool,
    ownership_changed: bool,
    /// When running [`TurnStage::PreMovement`], the Foot suspended before its
    /// locomotor Process so the parallel movement phase can batch it.
    suspended: Option<movement::parallel_pass::MoveCandidate>,
}

/// Phase salts for independent per-object, per-phase deterministic RNG streams
/// when [`Simulation::advance_live_object_pass`] splits an object turn across
/// system-by-system ECS phases.
const PHASE_MOVEMENT_RNG_SALT: u64 = 0x9E37_79B9_7F4A_7C15;
const PHASE_POST_MOVE_RNG_SALT: u64 = 0xBF58_476D_1CE4_E5B9;

/// Which part of one live object turn [`Simulation::run_live_object_turn`] runs.
#[derive(Clone, Copy)]
enum TurnStage {
    /// Complete single-object turn (tests, `--sleep-check`, non-Entities,
    /// and objects appended after Phase 1).
    Full,
    /// Phase 1: pre-movement AI, Buildings, Tube Foots, and Foot prelude;
    /// suspends surviving non-tube Foots before their locomotor Process.
    PreMovement { skip_steady_recheck: bool },
    /// Phase 3: post-movement Foot/Class tail, firing, and class suffixes.
    PostMovement { entered_quiet: bool },
}

/// A live Foot suspended between Phase 1 (pre-movement AI) and Phase 3
/// (post-movement tail & firing) while Phase 2 runs parallel movement.
struct SuspendedFoot {
    candidate: movement::parallel_pass::MoveCandidate,
    #[cfg(feature = "debug-tools")]
    debug_before: Option<crate::sim::debug_event_log::DebugObservation>,
}

/// How [`visit_live_object`] executes an object slot.
enum VisitStage {
    Full,
    PreMovement {
        skip_steady_recheck: bool,
    },
    PostMovement {
        entered_quiet: bool,
        survived: bool,
        #[cfg(feature = "debug-tools")]
        debug_before: Option<crate::sim::debug_event_log::DebugObservation>,
    },
}

/// What one object's locomotor Process did this turn.
#[derive(Default)]
pub(crate) struct LocomotorProcess {
    /// FootClass::AI admitted the Process (`0x004DA806..0x004DA877`).
    admitted: bool,
    movement: movement::MovementTickStats,
    bridge_state_changed: bool,
    /// The Process ran `Per_Cell_Process(2)`: a Hover, tube-exit, touchdown
    /// or warp arrival.
    per_cell_ran: bool,
    /// The Process UnInit its owner: an aircraft impact or a dead missile.
    ended: bool,
}

impl LocomotorProcess {
    pub(crate) fn bridge_state_changed(&self) -> bool {
        self.bridge_state_changed
    }
    fn from_ground(ground: GroundLocomotorOutcome) -> Self {
        Self {
            admitted: true,
            movement: ground.movement,
            bridge_state_changed: ground.bridge_state_changed,
            per_cell_ran: false,
            ended: false,
        }
    }

    fn admitted() -> Self {
        Self {
            admitted: true,
            ..Self::default()
        }
    }
}

/// Whether Kratos freezes this object's movement: its type is a `Wreck`
/// (`kratos_freeze`) in a game that plays Kratos.
fn frozen_for_movement(
    entities: &EntityStore,
    interner: &StringInterner,
    stable_id: u64,
    rules: &RuleSet,
) -> bool {
    rules.kratos()
        && entities
            .get(stable_id)
            .and_then(|entity| entity_object_type(interner, entity, rules))
            .is_some_and(|object| object.kratos_freeze().frozen())
}

/// InfantryAI51BCB2..51BDCF, after the complete FootAI visit: an idle
/// Infantry standing in an ordinary Building scatters through the one
/// Infantry51D0D0 owner. This is also the first no-rally barracks exit.
///
/// Original joined construction controls reach51BDC9 on frames269/486;
/// Scatter's51D385 draw precedes its synchronous Walk Process51D478.
/// Evidence: basic-factory-output-idle-prerequisite-research, original
/// construction/no-rally and planning-header controls (gamemd).
///
/// The Scatter ends the check: left for the caller
/// ([`super::CallFollowUp::Scatter`]), which makes it when its
/// call returns.
fn scatter_idle_infantry_from_building(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    ares_firestorm: &FirestormHouses,
    stable_id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    use crate::sim::mission::MissionType;
    use crate::sim::movement::ScatterFlags;

    let Some((infantry, hot)) = entities.get_with_hot(stable_id) else {
        return Ok(());
    };
    let status = hot.status();
    if infantry.category() != EntityCategory::Infantry
        || !status.is_object_alive()
        || status.in_limbo()
        || !matches!(
            hot.mission().effective().known(),
            Some(MissionType::Guard | MissionType::AreaGuard)
        )
    {
        return Ok(());
    }
    let Some(terrain) = resolved_terrain else {
        return Ok(());
    };
    let coord = movement::ground_pose::position_world_coord(&infantry.position);
    let Some(building_id) = ground_building_in_cell(occupancy, resolved_terrain, infantry) else {
        return Ok(());
    };
    let Some((building, building_hot)) = entities.get_with_hot(building_id) else {
        return Err("InfantryAI ground Building has a retired identity".into());
    };
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return Err("InfantryAI ground Building has no type".into());
    };
    if object.invisible_in_game || (object.gate && building.is_open_gate(building_hot.mission())) {
        return Ok(());
    }
    // Ares 3.0 InfantryClass_Update 10014DB0 (hook 0x51BD4C): an `IsPassable`
    // building is ignored (0x51BD7D); a `Firestorm.Wall` one takes the
    // stock FirestormWall branch (0x51BD56) in place of `FirestormWall=`:
    // only while its owner's firestorm is up does the man scatter.
    if rules.ares() {
        if object.building_type_ext().is_passable {
            return Ok(());
        }
        if object.building_type_ext().firestorm_wall {
            if !ares_firestorm.is_active(building.owner()) {
                return Ok(());
            }
        } else if object.laser_fence {
            return Ok(());
        }
    }
    // RESIDUAL: specialized fence state. This prefix compares LaserFence+618
    // with8/12 and reads its owner's Firestorm+1FA. Their runtime
    // owners are absent. Such types retain the prior no-Scatter behavior
    // until those separate mechanisms establish the required state.
    // Stock GAPILE and all ordinary barracks have both type flags false.
    // (While Ares plays, its firestorm arm above takes this place; the
    // hook leaves the stock `FirestormWall=` flag unread.)
    if !rules.ares() && (object.laser_fence || object.firestorm_wall) {
        return Ok(());
    }
    let slaves = crate::sim::slave_deposit::SlaveDepositQuery {
        entities,
        slave_managers,
        occupancy,
        terrain,
        rules,
        interner,
    };
    // SlaveOwner+2DC, its manager+2D8 and this ground
    // Building must match before the shared6B0880 deposit predicate.
    if slaves.master(stable_id) == Some(building_id) {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let queried = movement::ground_pose::query_object_cell(&cells, coord);
        if slaves.admits(stable_id, building_id, queried) {
            return Ok(());
        }
    }
    call_follow_ups.scatter(stable_id, None, ScatterFlags::new(true, true));
    Ok(())
}

/// The first ground Building in the cell under `infantry`'s physical
/// location (Object+9C, not the virtual+4C navigation or bridge XY), which
/// [`scatter_idle_infantry_from_building`] scatters it out of. A
/// sleeping infantryman is woken by one (`world::idle_sleep`).
pub(crate) fn ground_building_in_cell(
    occupancy: &OccupancyGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    infantry: &crate::sim::game_entity::GameEntity,
) -> Option<u64> {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::sim::movement::locomotor::MovementLayer;
    let terrain = resolved_terrain?;
    let coord = movement::ground_pose::position_world_coord(&infantry.position);
    let cell = terrain.native_cell_identity(((coord.x / 256) as i16, (coord.y / 256) as i16));
    let NativeCellIdentity::Real(index) = cell else {
        return None;
    };
    let c = &terrain.cells()[index];
    occupancy.first_building_on_layer(c.rx, c.ry, MovementLayer::Ground)
}

impl Simulation {
    /// FootClass::AI's one call of the active locomotor's Process
    /// (`0x004DA877`, `ILocomotion` vtable `+0x40`).
    ///
    /// - Admission (`0x004DA806..0x004DA86E`): a locomotor (Foot `+0x674`),
    ///   not sinking (`+0x3CD`), not falling (`+0x8D`) and not in limbo
    ///   (`+0x81`). The DirectRocker link test (`+0x2A8` against TechnoType
    ///   `+0x692`) is dormant: no retail warhead sets `DirectRocker=`, and
    ///   VERA keeps no link.
    /// - The active class picks the one Process: the ground corridor for
    ///   Drive, Ship and Walk, the air pass for Fly and Jumpjet, and Hover's,
    ///   Teleport's, Rocket's and Tunnel's own.
    pub(crate) fn process_active_locomotor(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        ctx: &mut techno_ai::ObjectAiCtx<'_>,
    ) -> Result<LocomotorProcess, super::FrameAdvanceError> {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::MOVEMENT);
        let overlay_registry = ctx.overlay_registry;
        use crate::rules::locomotor_type::LocomotorKind;
        // A quiet unit is not falling (`world::quiet_units`).
        let quiet = self.quiet(stable_id);
        let admitted = self
            .substrate
            .entities
            .get_with_status(stable_id)
            .and_then(|(entity, status)| {
                let sinking = entity.sinking().is_active();
                entity.locomotor.as_ref().and_then(|locomotor| {
                    (!sinking && (quiet || !entity.is_falling_down()) && !status.in_limbo())
                        .then(|| locomotor.active_kind())
                })
            });
        let Some(kind) = admitted else {
            return Ok(LocomotorProcess::default());
        };
        // Ares TechnoExt::CreateWithDroppod (10044030) installs the DropPod
        // locomotor over the Foot's own: its Process (`0x004B5B70`) is the
        // one this call makes until the pod lands.
        if rules.ares()
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.ares_drop_pod().is_some())
        {
            self.process_drop_pod_locomotor(stable_id, rules, overlay_registry, &mut ctx.effects);
            return Ok(LocomotorProcess::admitted());
        }
        // Wasm module movement (`ext_modules::motion`): a `Push` or a
        // `MoveFrame` answer takes the frame of a ground mover whose
        // locomotor has no step in flight, in place of its Process.
        if module_motion_active(&self.trigger_runtime, &self.ext_modules)
            && let Some(module) =
                self.module_locomotor_frame(stable_id, rules, overlay_registry, &mut ctx.effects)?
        {
            return Ok(LocomotorProcess {
                admitted: true,
                bridge_state_changed: module.bridge_state_changed,
                per_cell_ran: module.per_cell_ran,
                ..LocomotorProcess::default()
            });
        }
        match kind {
            LocomotorKind::Drive
            | LocomotorKind::Ship
            | LocomotorKind::Walk
            | LocomotorKind::Mech => self
                .process_ground_locomotor_one(stable_id, rules, overlay_registry, &mut ctx.effects)
                .map(LocomotorProcess::from_ground),
            LocomotorKind::Hover => {
                complete_pending_order(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    stable_id,
                    rules,
                );
                self.apply_call_follow_ups(rules, &mut ctx.effects);
                self.process_hover_locomotor(stable_id, rules, overlay_registry, &mut ctx.effects)
                    .map(|hover| LocomotorProcess {
                        admitted: true,
                        bridge_state_changed: hover.bridge_state_changed,
                        per_cell_ran: hover.per_cell_ran,
                        ..LocomotorProcess::default()
                    })
            }
            LocomotorKind::Fly | LocomotorKind::Jumpjet => {
                self.process_air_locomotor(stable_id, rules, overlay_registry, &mut ctx.effects)
            }
            LocomotorKind::Teleport => self.process_teleport_locomotor(stable_id, rules, ctx),
            LocomotorKind::Rocket => {
                let outcome = self.process_rocket(stable_id, rules, &mut ctx.effects);
                Ok(process_rocket_locomotor(
                    &self.substrate.entities,
                    stable_id,
                    outcome.bridge_state_changed,
                ))
            }
            LocomotorKind::Tunnel => {
                complete_pending_order(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    stable_id,
                    rules,
                );
                self.apply_call_follow_ups(rules, &mut ctx.effects);
                let tunnel = self.process_tunnel_locomotor(
                    stable_id,
                    rules,
                    overlay_registry,
                    &mut ctx.effects,
                );
                Ok(LocomotorProcess {
                    admitted: true,
                    bridge_state_changed: tunnel.bridge_state_changed,
                    per_cell_ran: tunnel.per_cell_ran,
                    ..LocomotorProcess::default()
                })
            }
        }
    }

    /// Fly and Jumpjet Process: the air pass inside the Fly cell-list
    /// transaction, then a touchdown's `Per_Cell_Process(2)` or an impact.
    fn process_air_locomotor(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) -> Result<LocomotorProcess, super::FrameAdvanceError> {
        // Kratos `Wreck` (`kratos_freeze`): a frozen aircraft holds its
        // position and heading as the ground arm does.
        if frozen_for_movement(&self.substrate.entities, &self.interner, stable_id, rules) {
            return Ok(LocomotorProcess::admitted());
        }
        let mut process = LocomotorProcess::admitted();
        complete_pending_order(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            stable_id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let jumpjet = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| {
                entity.locomotor.as_ref().is_some_and(|locomotor| {
                    locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Jumpjet
                })
            });
        let air = self.tick_air_movement_with_cell_lists_one(
            stable_id,
            rules,
            overlay_registry,
            effects,
        )?;
        process.bridge_state_changed |= air.bridge_state_changed;
        if air.touched_down && jumpjet {
            // Jumpjet54C8F0/54C8FF run the class PerCell2 and NULL
            // setter synchronously while the installed instance is phase4.
            process.per_cell_ran = true;
        } else if air.touched_down {
            process.bridge_state_changed |= self.per_cell_process(
                stable_id,
                movement::PerCellReason::Arrival,
                rules,
                overlay_registry,
                effects,
            )?;
            process.per_cell_ran = true;
        }
        if !air.impact {
            return Ok(process);
        }
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return Ok(process);
        };
        if entity.category() == EntityCategory::Infantry {
            // The Infantry notice keeps the infantryman: its class AI runs on
            // to the sequencer and locomotion actions.
            self.substrate.aircraft_tracker_remove(stable_id);
            infantry_crash_impact(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &*self.team_script_vm,
                &mut self.houses,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.ares_firestorm,
                &self.trigger_runtime,
                stable_id,
                rules,
                effects,
            );
            self.apply_call_follow_ups(rules, effects);
            return Ok(process);
        }
        // The impact UnInits the object; `FootClass::AI` returns on the
        // cleared Object+90 (`0x004DA87E`) and the class AI after it
        // (`AircraftClass::AI 0x00414DAA`).
        if jumpjet {
            process.bridge_state_changed |=
                self.jumpjet_crash_impact(stable_id, rules, overlay_registry, effects);
        } else {
            self.fly_crash_impact(stable_id, rules, overlay_registry, effects);
        }
        process.ended = true;
        Ok(process)
    }

    /// Teleport Process (`0x007192F0`): the warp and its arrival. A
    /// Chronosphere warp (the latch, or a state past 0) takes the whole
    /// Process (`0x00719351..0x00719361`, `movement::teleport_chrono`). Its
    /// arrival runs its own `Per_Cell_Process(2)` in state 5; the coordinate
    /// change in state 4 supplies no additional callback.
    fn process_teleport_locomotor(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        ctx: &mut techno_ai::ObjectAiCtx<'_>,
    ) -> Result<LocomotorProcess, super::FrameAdvanceError> {
        let overlay_registry = ctx.overlay_registry;
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.active_chrono_warp().is_some())
        {
            let bridge_state_changed = self.process_chrono_warp(stable_id, rules, ctx)?;
            return Ok(LocomotorProcess {
                admitted: true,
                bridge_state_changed,
                per_cell_ran: true,
                ..LocomotorProcess::default()
            });
        }
        complete_pending_order(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            stable_id,
            rules,
        );
        self.apply_call_follow_ups(rules, &mut ctx.effects);
        let sim = self;
        let mut process = LocomotorProcess::admitted();
        let teleport_armed = sim
            .substrate
            .entities
            .get(stable_id)
            .and_then(|entity| entity.teleport_state())
            .is_some_and(|state| state.phase() == teleport_movement::TeleportPhase::Relocate);
        // Teleport Process 0x007197AF: already on the destination, no warp.
        let teleport_reached = sim.substrate.entities.get(stable_id).is_some_and(|entity| {
            teleport_movement::warp_destination_reached(entity, sim.map.resolved_terrain.as_ref())
        });
        let teleport_relocating = teleport_armed && !teleport_reached;
        if teleport_relocating {
            // `0x007193C7`: the detach sweep (`0x0070D4A0`) with the owner,
            // so every Techno aiming at it restores its mission and takes the
            // class NULL target setter.
            sim.stop_all_targeting_target(TargetKind::Entity(stable_id), rules, &mut ctx.effects);
            // 7193CC..7193F4: walk the Bullet array backwards before WarpOut,
            // Mark(UP), or relocation changes the target's original pose.
            lose_projectile_targets(
                &sim.substrate.entities,
                &sim.substrate.spotlights,
                &sim.substrate.particle_systems,
                &sim.interner,
                &sim.terrain_objects,
                sim.object_placement_scope.depth(),
                &mut sim.projectiles,
                sim.map.resolved_terrain.as_ref(),
                sim.map.smudge_grid.as_ref(),
                stable_id,
                rules,
            );
            // `0x00719442`: the departure WarpOut at its Location.
            teleport_warp_anim(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                stable_id,
                false,
                false,
                rules,
            );
            // 0x007195BF..0x007195CF: a parasite is ejected (ExitUnit, no
            // suppression).
            if let Some(eater) = sim
                .substrate
                .entities
                .get(stable_id)
                .and_then(|entity| entity.parasite().eater())
            {
                sim.parasite_exit_unit(eater, rules, &mut ctx.effects);
            }
            // `0x007195DB` Mark(UP) and `0x007196BF` Mark(DOWN) bracket the
            // relocation: the cell list entry, and a Unit's raw 0x20, leave
            // the old cell and join the new one on its OnBridge layer. An
            // infantryman's sub-cell bit stays: his Mark reaches no receiver,
            // and the window calls none of its own.
            // ChronoOut plays at the old Location (`0x0071962C`).
            foot_mark_remove(
                sim.playfield_bounds(),
                &mut sim.substrate,
                &sim.interner,
                &mut sim.lifecycle_test_events,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells,
                &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid,
                stable_id,
                rules,
                overlay_registry,
            );
            Self::teleport_warp_sound(
                &mut sim.interner,
                &sim.substrate,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.sound_events,
                stable_id,
                teleport_movement::WarpSound::Out,
                rules,
            );
        }
        if process_teleport(
            &mut sim.substrate.entities,
            &sim.map,
            sim.session.binary_frame(),
            stable_id,
        ) {
            sim.teleport_timer_check(stable_id, rules, ctx);
        }
        if teleport_relocating {
            foot_mark_put(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells,
                &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid,
                &mut sim.power_states,
                &sim.trigger_runtime,
                stable_id,
                rules,
                overlay_registry,
            );
        }
        // Teleport Process's warp step (`0x007192F0`), after the relocation.
        // Its `vt+0x480(NULL, 1)` is the owner's class setter
        // (`crate::sim::movement::track_path::assign_null_destination`), which reaches the
        // Teleport's own Stop_Moving through Foot's null arm.
        if teleport_reached {
            // 0x007197B4: vt+0x480(NULL, 1) before Stop_Moving.
            assign_null_destination(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                &sim.map.path_grid,
                &sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &sim.ares_tunnels,
                &sim.trigger_runtime,
                stable_id,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
        }
        if teleport_relocating {
            // 0x00719710: ChronoIn at the new Location.
            Self::teleport_warp_sound(
                &mut sim.interner,
                &sim.substrate,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.sound_events,
                stable_id,
                teleport_movement::WarpSound::In,
                rules,
            );
            // Relocation 0x0071971C calls vt+0x18C(2), including a same-cell
            // relocation; ordinary Fly motion has no such call.
            process.bridge_state_changed |= sim.per_cell_process(
                stable_id,
                movement::PerCellReason::Arrival,
                rules,
                overlay_registry,
                &mut ctx.effects,
            )?;
            process.per_cell_ran = true;
            // 0x00719725: Process's own Stop_Moving, after the arrival
            // Per_Cell_Process, which still read Is_Moving set.
            if let Some(locomotor) = sim
                .substrate
                .entities
                .get_mut(stable_id)
                .and_then(|entity| entity.locomotor.as_mut())
            {
                locomotor.teleport_process_stop();
            }
            // 0x0071972E CellClass::PickupCrate (`0x00481A00`) on the
            // destination cell for the linked Foot; its answer is not read.
            let cell = sim
                .substrate
                .entities
                .get(stable_id)
                .map(|entity| (entity.position.rx() as i16, entity.position.ry() as i16));
            if let Some(cell) = cell {
                let _ =
                    sim.pickup_crate_at(stable_id, cell, rules, overlay_registry, &mut ctx.effects);
            }
            // 0x0071973C: vt+0x480(NULL, 1). A Teleporter still in radio
            // contact gets a Drive here, which the FootClass::AI tail ends
            // again.
            assign_null_destination(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                &sim.map.path_grid,
                &sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &sim.ares_tunnels,
                &sim.trigger_runtime,
                stable_id,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            // 0x00719742..0x00719791: the arrival WarpOut at the Location.
            teleport_warp_anim(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                stable_id,
                true,
                false,
                rules,
            );
        }
        Ok(process)
    }
}

/// What Rocket Process (`0x006622C0`, [`Simulation::process_rocket`],
/// which the caller runs) did to the Foot's AI. A detonation UnInits its
/// owner, which ends `FootClass::AI` and `AircraftClass::AI`
/// (`0x004DA87A`).
fn process_rocket_locomotor(
    entities: &EntityStore,
    stable_id: u64,
    bridge_state_changed: bool,
) -> LocomotorProcess {
    let mut process = LocomotorProcess::admitted();
    process.bridge_state_changed = bridge_state_changed;
    process.ended = !entities.is_object_alive(stable_id);
    process
}

/// One post-order read of the ground mover: the active kind and whether it
/// is a Walk piggyback.
#[derive(Clone, Copy)]
struct GroundMoverFacts {
    kind: Option<crate::rules::locomotor_type::LocomotorKind>,
    walk_piggyback: bool,
}

impl Simulation {
    /// Component-based movement fixtures enter the same Process corridor as
    /// live object turns, or the tube turn that replaces it. This exposes no
    /// alternate physics or callback loop.
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_ground_locomotor_for_test(
        &mut self,
        id: u64,
        rules: Option<&RuleSet>,
        grid: Option<&crate::sim::pathfinding::PathGrid>,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Result<movement::MovementTickStats, super::FrameAdvanceError> {
        install_fixture_path_grid(&mut self.map.path_grid, grid);
        self.process_ground_locomotor_stats_for_test(id, rules, registry)
    }

    /// The ordinary ground locomotor Process corridor, without Object/Techno AI,
    /// or the tube turn of an object holding a tube.
    /// Infantry Scatter51D478 calls the active locomotor synchronously; its
    /// PerCell and boundary receivers must finish before Scatter returns.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn process_ground_locomotor_stats_for_test(
        &mut self,
        stable_id: u64,
        rules: Option<&RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Result<movement::MovementTickStats, super::FrameAdvanceError> {
        let mut effects = super::FrameEffects::default();
        if self
            .substrate
            .entities
            .get_with_status(stable_id)
            .is_some_and(|(entity, status)| tube_active(entity, status))
        {
            return self
                .tube_object_turn(
                    stable_id,
                    rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
                    overlay_registry,
                    &mut effects,
                )
                .map(|turn| turn.movement);
        }
        self.process_ground_locomotor_one(
            stable_id,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            overlay_registry,
            &mut effects,
        )
        .map(|outcome| outcome.movement)
    }

    pub(crate) fn process_ground_locomotor_one(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) -> Result<GroundLocomotorOutcome, super::FrameAdvanceError> {
        // Kratos `Wreck` (`kratos_freeze`): a frozen type never advances its
        // locomotor, so it keeps its coordinate, facing and pending route
        // untouched (`TechnoStatus::OnUpdate_Freeze` stops it every update).
        if frozen_for_movement(&self.substrate.entities, &self.interner, stable_id, rules) {
            return Ok(GroundLocomotorOutcome {
                movement: Default::default(),
                bridge_state_changed: false,
            });
        }
        // Sleep-check keeps the full native Process in the loop.
        if !self.idle_sleep.check && self.substrate.entities.is_locomotor_resting(stable_id) {
            self.idle_sleep.locomotor += 1;
            sample_ground_locomotor_slope(
                &mut self.substrate.entities,
                self.map.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                stable_id,
            );
            return Ok(GroundLocomotorOutcome::default());
        }
        complete_pending_order(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            stable_id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        // Walk75AC80..75AC93 keeps the walking controller installed for its
        // whole Process, including arrival and new-destination callbacks.
        // One post-order read answers the two guards the corridor would
        // otherwise look up separately: the Walk piggyback latch and Mech's
        // head.
        let facts = self
            .substrate
            .entities
            .get(stable_id)
            .map(|entity| GroundMoverFacts {
                kind: entity.locomotor.as_ref().map(|loco| loco.active_kind()),
                walk_piggyback: entity.locomotor.as_ref().is_some_and(|loco| {
                    loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Walk
                        && loco.piggyback().is_some()
                }),
            });
        let guard_walk = facts.is_some_and(|facts| facts.walk_piggyback)
            && self
                .substrate
                .entities
                .get_mut_if(stable_id, |entity| {
                    entity.locomotor.as_ref().is_some_and(|loco| {
                        loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Walk
                            && loco.piggyback().is_some()
                    })
                })
                .and_then(|entity| entity.locomotor.as_mut())
                .is_some_and(|loco| {
                    loco.set_walk_processing(true);
                    true
                });
        let result = self.process_ground_movement(
            stable_id,
            GroundStart::Fresh(facts),
            rules,
            overlay_registry,
            effects,
        );
        if guard_walk
            && let Some(loco) = self
                .substrate
                .entities
                .get_mut(stable_id)
                .and_then(|e| e.locomotor.as_mut())
        {
            loco.set_walk_processing(false);
        }
        result
    }
}

/// Drive4B050B..0557 / Ship69FC1B..FC67 samples the containing cell
/// slope before any active-track, destination or turn return.
fn sample_ground_locomotor_slope(
    entities: &mut EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    stable_id: u64,
) {
    let Some(entity) = entities.get(stable_id) else {
        return;
    };
    if movement::slope_transition::state_for_entity(entity).is_none() {
        return;
    }
    let Some(slope) = resolved_terrain
        .and_then(|terrain| terrain.cell(entity.position.rx(), entity.position.ry()))
        .map(|cell| cell.slope_type)
    else {
        return;
    };
    if let Some((entity, status)) = entities.get_mut_if_with_status(stable_id, |entity, status| {
        movement::slope_transition::process_entry_changes(entity, status.on_bridge(), slope)
    }) {
        movement::slope_transition::sample_process_entry(
            entity,
            status.on_bridge(),
            slope,
            binary_frame,
        );
    }
}

/// A track arrival has already paid for the steps leading to the
/// first live callback. Continuations still calculate their speed afresh.
enum GroundStart {
    Fresh(Option<GroundMoverFacts>),
    PaidTrack {
        family: movement::track_process::TrackFamily,
        budget: i32,
        moved: u32,
    },
}

impl Simulation {
    fn process_ground_movement(
        &mut self,
        stable_id: u64,
        start: GroundStart,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) -> Result<GroundLocomotorOutcome, super::FrameAdvanceError> {
        let sim = self;
        let mut outcome = GroundLocomotorOutcome::default();
        let (mut pending_movement, mut prepared) = match start {
            GroundStart::PaidTrack {
                family,
                budget,
                moved,
            } => (
                movement::movement_tick::PendingMovementPass::active_track(
                    stable_id, family, moved,
                ),
                Some(budget),
            ),
            GroundStart::Fresh(facts) => {
                if facts.is_some_and(|facts| {
                    facts.kind == Some(crate::rules::locomotor_type::LocomotorKind::Mech)
                }) && let Some(head) = process_mech_head(
                    sim.playfield_bounds(),
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.session,
                    &sim.object_placement_scope,
                    &sim.fog,
                    &mut sim.lifecycle_test_events,
                    &mut sim.houses,
                    &mut sim.map,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    stable_id,
                    rules,
                    overlay_registry,
                ) {
                    if let movement::MechHead::Completed(head) = head {
                        outcome.bridge_state_changed |= sim.run_completed_walk_step(
                            stable_id,
                            head,
                            rules,
                            overlay_registry,
                            effects,
                        )?;
                    }
                    outcome.movement.movers_total += 1;
                    return Ok(outcome);
                }
                sample_ground_locomotor_slope(
                    &mut sim.substrate.entities,
                    sim.map.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    stable_id,
                );
                match sim.process_track_turn(
                    stable_id,
                    rules,
                    overlay_registry,
                    effects,
                    &mut outcome.bridge_state_changed,
                )? {
                    movement::track_turn::TrackProcessEntry::Movement => {}
                    movement::track_turn::TrackProcessEntry::Tail => {
                        track_process_rest_tail(
                            &mut sim.substrate.entities,
                            &mut sim.substrate.call_follow_ups,
                            &sim.substrate.voxel_anims,
                            &sim.interner,
                            &sim.terrain_objects,
                            &sim.session,
                            &sim.house_alliances,
                            &sim.houses,
                            &sim.map,
                            stable_id,
                            rules,
                        );
                        sim.apply_call_follow_ups(rules, effects);
                        movement::track_turn::track_rest_speed_tail(
                            &mut sim.substrate.entities,
                            stable_id,
                        );
                        return Ok(outcome);
                    }
                    movement::track_turn::TrackProcessEntry::Return => return Ok(outcome),
                }
                // The grid is borrowed in place, beside the other fields: a snapshot
                // would count a shared handle up and down for every mover's visit.
                let pending_movement = movement::movement_tick::begin_movement(
                    &mut sim.substrate.entities,
                    stable_id,
                    sim.map.path_grid.as_deref(),
                    sim.session.binary_frame(),
                    sim.map.resolved_terrain.as_ref(),
                    sim.playfield_bounds,
                    &sim.interner,
                    rules,
                    &sim.houses,
                    sim.path_batch.as_ref(),
                );
                (pending_movement, None)
            }
        };
        // Process_Movement's no-queue request and the Process_Track after it.
        // When the active-track Process_Track(0) ends its track, the same
        // Process continues into Process_Movement and Process_Track(1)
        // (Drive 0x4B0583..0x4B0667 / Ship 0x69FC93..0x69FD0E;
        // `movement::track_continuation`).
        let frame_error = |sim: &Simulation, cause| super::FrameAdvanceError {
            tick: sim.session.tick(),
            binary_frame: sim.session.binary_frame(),
            entity_id: stable_id,
            cause,
        };
        let mut retry = false;
        let mut process_tail = true;
        loop {
            if let Some(mut request) = pending_movement.take_foot_path_request() {
                let resumed = foot_path_request_runs(
                    &mut sim.substrate,
                    &mut sim.path_batch,
                    &sim.map,
                    &mut request,
                )
                .map_err(|cause| frame_error(sim, cause))?
                    && sim
                        .run_walk_path_request(&request, rules, overlay_registry, effects)
                        .map_err(|cause| frame_error(sim, cause))?;
                if resumed {
                    pending_movement.reenter_mover(
                        sim.playfield_bounds(),
                        &mut sim.substrate.entities,
                        &sim.interner,
                        &sim.houses,
                        sim.map.path_grid.as_deref(),
                        sim.map.resolved_terrain.as_ref(),
                        sim.session.binary_frame(),
                        movement::movement_tick::MoverReentry::FootPath(request),
                        rules,
                        sim.path_batch.as_ref(),
                    );
                }
            }
            if let Some(request) = pending_movement.take_walk_admission_request() {
                let retry = sim
                    .run_walk_admission_request(request, rules, overlay_registry, effects)
                    .map_err(|cause| frame_error(sim, cause))?;
                if let Some(request) = retry {
                    //75B716/75BABB/75BC04: one recursive Process(0),
                    //with the already prepared mover visit retained.
                    pending_movement.request_foot_path(request);
                    continue;
                }
            }
            // Drive4B0A79 / Ship6A0142 and the track-end continuation
            // 4B0647 / 69FCEE: Process_Movement(&out, 1, 0); Process_Track
            // follows unless the out byte is set or the Foot died
            // (4B0A7E..4B0AAA, 4B064C..4B0667).
            if let Some((id, family)) = pending_movement.take_track_movement() {
                let out = sim
                    .run_track_process_movement(
                        id,
                        family,
                        movement::ProcessMovementArgs::OUTER,
                        rules,
                        effects,
                    )
                    .map_err(|cause| frame_error(sim, cause))?;
                // Drive4B0A7E/4B064C: the out byte returns the Process
                // immediately; it must not run the common rest-speed tail.
                if out {
                    process_tail = false;
                }
                // A follower can reach the end of a step just before
                // the leader frees the next one. Leave the unused part of
                // this step for the next turn. A full blocked turn still
                // clears it, so waiting can never accumulate movement.
                if retry
                    && !out
                    && sim
                        .path_batch
                        .as_ref()
                        .is_some_and(|batch| batch.in_file(id))
                    && let Some(actor) = sim.substrate.entities.get(id)
                    && actor.locomotor.as_ref().is_some_and(|l| {
                        l.track_progress(family)
                            .is_some_and(|pr| pr.turn_index() == -1)
                    })
                    && sim
                        .path_batch
                        .as_ref()
                        .is_some_and(|batch| batch.rolling_file(&sim.substrate.entities, actor))
                {
                    break;
                }
                if !out && sim.substrate.entities.is_object_alive(id) {
                    pending_movement.record_native_track(
                        movement::track_process::TrackInvocation::after_process_movement(
                            id, family,
                        ),
                    );
                }
            }
            let Some(invocation) = pending_movement
                .take_native_track()
                // Ordinary Process reloads Object+90 after the fresh receiver.
                .filter(|invocation| {
                    sim.substrate
                        .entities
                        .is_object_alive(invocation.entity_id)
                })
            else {
                break;
            };
            let invocation = movement::track_process::TrackInvocation {
                retry,
                ..invocation
            };
            let budget = if let Some(budget) = prepared.take() {
                debug_assert!(invocation.active_gate && !retry);
                Some(budget)
            } else {
                track_process_prefix(
                    sim.playfield_bounds(),
                    &mut sim.substrate,
                    &sim.interner,
                    &mut sim.lifecycle_test_events,
                    &sim.houses,
                    &mut sim.map,
                    invocation,
                    rules,
                    overlay_registry,
                )
                .map_err(|cause| frame_error(sim, cause))?
                .map(|fresh_budget| {
                    let Some(batch) = sim.path_batch.as_ref() else {
                        return fresh_budget;
                    };
                    let id = invocation.entity_id;
                    let entities = &sim.substrate.entities;
                    let occupancy = &sim.substrate.occupancy;
                    let speeds = movement::SpeedRules::new(rules, &sim.interner, &sim.houses);
                    let speed = batch.deck_budget(id, fresh_budget, entities, occupancy, speeds);
                    let budget = movement::path_batch::group_pace::limit(Some(batch), id, speed);
                    if !invocation.retry
                        && rules.general.astar_corridor
                        && invocation.family == movement::track_process::TrackFamily::Drive
                        && let Some((actor, core)) = entities.get_with_core(id)
                        && (!core.status().on_bridge() || batch.in_file(id))
                        && let Some(loco) = actor.locomotor.as_ref()
                        && let Some(progress) = loco.track_progress(invocation.family)
                        && let Some(head) = loco.track_head(invocation.family)
                    {
                        batch.column_budget(
                            actor,
                            &progress,
                            head,
                            actor.navigation.path_replay().first_direction(),
                            core.status().on_bridge(),
                            budget,
                            entities,
                            occupancy,
                            speeds,
                        )
                    } else {
                        budget
                    }
                })
            };
            let pass = match budget {
                Some(speed) => sim
                    .try_run_track_points_observed(
                        invocation,
                        speed,
                        rules,
                        overlay_registry,
                        &mut |_, _, _| {},
                        effects,
                    )
                    .map_err(|cause| frame_error(sim, cause))?,
                None => Default::default(),
            };
            outcome.bridge_state_changed |= pass.bridge_state_changed;
            pending_movement.record_track_movement(pass.moved);
            // Only the FIRST, active-track call tests Process_Track's AL
            // (4B057B). The post-fresh call ignores AL and goes through the
            // live-owner check to the common tail (4B0AAF..4B0ABC).
            if invocation.active_gate && pass.aborted {
                process_tail = false;
                break;
            }
            if retry || !invocation.active_gate {
                break;
            }
            let continued = begin_track_end_continuation(
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                invocation.entity_id,
                invocation.family,
                rules,
            );
            sim.apply_call_follow_ups(rules, effects);
            if !continued.map_err(|cause| frame_error(sim, cause))? {
                break;
            }
            pending_movement.reenter_mover(
                sim.playfield_bounds(),
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                movement::movement_tick::MoverReentry::AfterTrackEnd(invocation.entity_id),
                rules,
                sim.path_batch.as_ref(),
            );
            retry = true;
        }
        if let Some((id, head)) = pending_movement.take_walk_per_cell() {
            outcome.bridge_state_changed |=
                sim.run_completed_walk_step(id, head, rules, overlay_registry, effects)?;
        }
        if let Some((id, coord)) = pending_movement.take_walk_boundary() {
            run_walk_boundary(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells,
                &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                coord,
                rules,
                overlay_registry,
            );
            pending_movement.record_track_movement(1);
        }

        outcome
            .movement
            .merge(movement::movement_tick::finish_movement_pass(
                pending_movement,
            ));
        if process_tail {
            track_process_rest_tail(
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                &sim.map,
                stable_id,
                rules,
            );
            sim.apply_call_follow_ups(rules, effects);
            movement::track_turn::track_rest_speed_tail(&mut sim.substrate.entities, stable_id);
        }
        Ok(outcome)
    }

    /// FootClass::AI's sound steps after the move sound, in native order.
    /// `quiet`: the object is quiet now (`world::quiet_units`).
    fn foot_edge_sounds(
        &mut self,
        stable_id: u64,
        quiet: bool,
        rules: &RuleSet,
        effects: &mut super::FrameEffects<'_>,
    ) {
        foot_edge_sounds(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.super_weapons,
            stable_id,
            quiet,
            rules,
            effects,
        )
    }
}

/// FootClass::AI's sound steps after the move sound, in native order.
/// `quiet`: the object is quiet now (`world::quiet_units`).
fn foot_edge_sounds(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    stable_id: u64,
    quiet: bool,
    rules: &RuleSet,
    effects: &mut super::FrameEffects<'_>,
) {
    // Foot AI 4DAB3C..4DABB1: a DropAsBomb object starting to fall plays
    // its type's VoiceFalling at its Location, before the sinking/crash
    // edges and looping-sound position update (PlayAt7509E0, ungated).
    // A quiet unit has no fall edge.
    if !quiet
        && let Some((entity, status)) = substrate
            .entities
            .get_mut_if_with_status(stable_id, |entity, _| entity.falling_edge_pending())
        && entity.observe_falling_edge()
        && let Some(voice) = interner
            .object_type(entity.type_ref(), rules)
            .and_then(|object| object.voice_falling.as_deref())
    {
        let event = super::SimSoundEvent::voc_at_location(
            rules.sound_name(voice),
            entity,
            status.on_bridge(),
            terrain,
        );
        sounds.emit(event);
    }
    crate::sim::world::Simulation::sinking_edge_sounds(
        interner,
        &mut *substrate,
        &mut *sounds,
        stable_id,
        rules,
    );
    crate::sim::world::Simulation::crash_edge_sounds(
        interner,
        &mut *substrate,
        &mut *sounds,
        session,
        houses,
        stable_id,
        rules,
    );
    // Foot4DADF0 ->750D40 uses the coordinate BEFORE those callbacks
    // and Unit's subsequent hull lowering. Finish PlayAt/Release first.
    if let Some(entity) = substrate.entities.get(stable_id) {
        effects.update_looping_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    &substrate.entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
            stable_id,
            crate::sim::world::Simulation::movement_sound_world(entity),
        );
    }
}

impl Simulation {
    /// FootClass::AI's pending entry, then the eater's ParasiteClass AI.
    /// `quiet`: the object is quiet now (`world::quiet_units`), and has
    /// neither.
    fn foot_pending_entry_and_parasite(
        &mut self,
        stable_id: u64,
        quiet: bool,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) {
        let sim = self;
        if quiet {
            return;
        }
        // FootClass::AI 0x004DAED0..0x004DAEDC: with vt+0x1D8 (the warp-in)
        // clear, the pending entry (`Unit+0x500`) asks for its slot.
        if sim
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| !entity.is_warping_in() && entity.pending_entry().is_some())
        {
            crate::sim::docking::building_dock::try_pending_entry(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.object_placement_scope,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &*sim.team_script_vm,
                &sim.houses,
                &sim.map,
                &sim.ares_firestorm,
                &sim.ares_tunnels,
                &sim.trigger_runtime,
                rules,
                stable_id,
            );
            sim.apply_call_follow_ups(rules, effects);
        }
        // FootClass::AI tail 0x004DAEE1..0x004DAEF3, after the piggyback swap:
        // an infected Foot runs its eater's ParasiteClass AI in its own turn.
        sim.parasite_ai_for_victim(stable_id, rules, overlay_registry, effects);
    }

    pub(super) fn advance_live_object_pass(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) -> Result<LiveObjectPassOutcome, super::FrameAdvanceError> {
        // The pass's key for its turns' own streams, drawn on every frame
        // alike (`world::turn_streams`, sim-scale).
        begin_turn_streams(
            &mut self.scenario_rng,
            self.turn_streams,
            self.session.binary_frame(),
        );
        self.team_script_vm
            .sync_unlatched_infantry(&self.substrate.entities);
        self.substrate
            .occupancy
            .sync_entity_slots(&self.substrate.entities);
        // Bind types and refresh the map before any worker takes a
        // read-only view. No new names or cell changes land during planning.
        self.interner.cover_types(rules);
        if let Some(terrain) = self.map.resolved_terrain.as_mut() {
            terrain.refresh_hot_cells();
        }
        let dummy = crate::sim::world::sim_state_access::effective_shared_cell_dummy(
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
        );
        let mut scratch = self.pass_scratch.0.take().unwrap_or_default();
        scratch.clear();
        if self.turn_streams && !self.idle_sleep.check {
            self.prepare_actor_pass(
                rules,
                overlay_registry,
                Some((&dummy, effects.has_sound_boundary())),
                &mut scratch.admission,
            );
        } else {
            self.prepare_actor_pass(rules, overlay_registry, None, &mut scratch.admission);
        }
        let mut object_ctx = techno_ai::ObjectAiCtx {
            effects: effects.reborrow(),
            overlay_registry,
        };

        let mut outcome = LiveObjectPassOutcome::default();
        // Sight writes to the maps the pass never reads wait for its end,
        // and apply map by map in parallel (`vision::Planes`). Without a
        // current house the app's sound boundary reads the map of whichever
        // house it falls back to, so none waits.
        if let Some(current) = self.session.current_house() {
            let kept = self
                .houses
                .keys()
                .copied()
                .filter(|&house| owner_is_human(&self.session, &self.houses, house))
                .chain([current])
                // A module seat's map answers its module's decisions during
                // the pass (`Visible`, `Revealed`).
                .chain(self.houses.module_seats().iter().copied())
                .collect();
            self.fog.defer_plane_writes(kept);
        }
        // The pass's sight walks ask the client maps once, and each owner's
        // viewers once until the ally graph changes (`vision::RevealViewers`).
        let clients = fog_viewers(&self.session, &self.houses, &self.reveal_viewers);
        let vision_config = super::shroud_refresh::read_sight_reveal_config(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.houses,
            rules,
        );
        self.reveal_viewers
            .begin_with_config(clients, self.houses.len(), vision_config);
        // Its garrisonable civilian buildings walk the Houses for the
        // Civilian-side one once between them (`CivilianSideHouse`).
        self.civilian_house_memo.begin();
        // Its deaths count for the VERA commanders that saw them at its end
        // (`vera_commander::KillWitnesses`).
        self.kill_witnesses.begin();
        // A failed visit stops the pass before the next object; the writes
        // of the visits before it remain (this is not a rollback).
        let mut walked = Ok(());
        if !self.turn_streams || self.idle_sleep.check {
            let mut walk = super::sim_object_admission::LiveObjectWalk::default();
            // Match the movement pass's order even if some vehicles have
            // already parked. Only participating slots change places. An
            // object removed and reinserted takes its new slot normally.
            let mark = self.substrate.logic.append_watermark();
            let mut files = self
                .path_batch
                .as_ref()
                .map(|batch| batch.file_turns())
                .unwrap_or_default();
            loop {
                let logic = &self.substrate.logic;
                let slot = next_live_object(logic, &self.substrate.entities, &mut walk);
                let present = |id| logic.first_append_number(id).is_some_and(|n| n < mark);
                let stable_id = match (slot, self.path_batch.as_ref()) {
                    (Some(id), Some(batch)) if batch.in_file(id) && present(id) => {
                        let Some(next) = files.take_slot(batch, id) else {
                            continue;
                        };
                        if !present(next) {
                            continue;
                        }
                        next
                    }
                    (Some(id), _) => id,
                    (None, _) => {
                        let Some(next) = files.remaining() else { break };
                        if !present(next) {
                            continue;
                        }
                        next
                    }
                };
                if let Err(error) =
                    visit_full_turn(self, stable_id, rules, &mut object_ctx, &mut outcome)
                {
                    walked = Err(error);
                    break;
                }
            }
        } else {
            // System-by-system ECS live object pass:
            //   Phase 1: parallel pre-movement sleep/steady admission + one serial
            //            walk in Logic order: deferred Entity AI, Buildings, Tube
            //            Foots and Foot preludes, and the planned counts in place
            //   Phase 2: parallel narrow-component movement + deterministic deferred commit
            //            + parallel post-movement body-frame & move-sound evaluation
            //   Phase 3: parallel post-movement Unit/Infantry firing, facing, action & sleep
            //            + serial deferred shooters/Aircraft/effects
            //   Phase 4: non-Entity LogicVector objects (Bullets, Waves, Effects,
            //            Terrain) plus objects appended during Phases 1-4.
            scratch
                .initial_logic
                .extend_from_slice(self.substrate.logic.as_slice());
            self.substrate.entities.set_defer_compaction(true);
            self.substrate.logic.begin_deferred_removals();
            let initial_logic = &scratch.initial_logic;
            let initial_appended_mark = self.substrate.logic.append_watermark();
            let mut appended_mark = initial_appended_mark;
            let logic_removals_before = self.substrate.logic.removals();
            let rad_gen_before = self.radiation.generation();
            let owner_changes_before = self.substrate.entities.owner_changes();
            let building_entries_before = self.substrate.occupancy.building_entries();
            let zone_gen_before = self
                .map
                .zone_grid
                .as_ref()
                .map(|z| z.hierarchy_generation());
            let pre_plans = &scratch.admission;
            let non_entities = &mut scratch.non_entities;
            let deferred_phase1 = &mut scratch.deferred_phase1;
            pre_plans.publish(
                initial_logic,
                &mut self.substrate.entities,
                non_entities,
                deferred_phase1,
            );
            movement::answer_batched_approaches(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                &*self.team_script_vm,
                &self.houses,
                &self.map,
                &self.trigger_runtime,
                self.path_batch.is_some(),
                &mut self.approach_threat_memos,
                &mut self.approach_batch,
                rules,
                overlay_registry,
                initial_logic,
                deferred_phase1,
            );
            let candidates = &mut scratch.candidates;
            let clock_buckets = &mut scratch.clock_buckets;
            let clock_candidates = &mut scratch.clock_candidates;
            let clock_logic_idx_by_slot = &mut scratch.clock_logic_idx_by_slot;
            let pending_clock_recovers = &mut scratch.pending_clock_recovers;
            let serial_clock_fallbacks = &mut scratch.serial_clock_fallbacks;
            let exception_candidates = &mut scratch.exception_candidates;
            #[cfg(feature = "debug-tools")]
            let mut debug_before_list: Vec<
                Option<crate::sim::debug_event_log::DebugObservation>,
            > = Vec::new();
            #[cfg(feature = "debug-tools")]
            let mut exception_debug_before: Vec<
                Option<crate::sim::debug_event_log::DebugObservation>,
            > = Vec::new();
            {
                // Apply counter-only steady-foot Clock commits in parallel over
                // fixed-width slot buckets before the serial exception walk so
                // the main thread only visits deferred turns and exceptions.
                let binary_frame = self.session.binary_frame();
                let house_heal_due = super::techno_ai::house_heal_frame(binary_frame, rules);
                let phobos_rules = rules.phobos();
                if self.scan_batch.is_none() || self.map.resolved_terrain.is_none() {
                    self.substrate.entities.begin_pass();
                }
                let firestorm_active = rules.ares() && self.ares_firestorm.any_active();
                let track_clock_debits = binary_frame & 4 != 0;
                let mut parallel_clocks_rejected: Vec<usize> = Vec::new();
                if firestorm_active || (track_clock_debits && self.scan_batch.is_none()) {
                    pre_plans.collect_all_clocks_as_fallbacks(serial_clock_fallbacks);
                } else {
                    let slot_len = self.substrate.entities.slot_len();
                    pre_plans.collect_parallel_clocks(
                        initial_logic,
                        slot_len,
                        &self.bombs,
                        &self.unit_voice_visit_interest,
                        clock_buckets,
                        clock_candidates,
                        serial_clock_fallbacks,
                    );
                    let (steady_added, checks_added, rejected) = self
                        .substrate
                        .entities
                        .apply_parallel_clocks(clock_buckets, initial_logic, binary_frame as i32);
                    self.idle_sleep.steady += steady_added;
                    self.idle_sleep.steady_target_checks += checks_added;
                    if !rejected.is_empty() {
                        serial_clock_fallbacks.extend_from_slice(&rejected);
                        serial_clock_fallbacks.sort_unstable();
                        serial_clock_fallbacks.dedup();
                        parallel_clocks_rejected = rejected;
                    }
                    if track_clock_debits && !clock_candidates.is_empty() {
                        if clock_logic_idx_by_slot.len() < slot_len {
                            clock_logic_idx_by_slot.resize(slot_len, u32::MAX);
                        }
                        let mut rej_pos = 0usize;
                        for &(clk_idx, cand) in clock_candidates.iter() {
                            while rej_pos < parallel_clocks_rejected.len()
                                && parallel_clocks_rejected[rej_pos] < clk_idx as usize
                            {
                                rej_pos += 1;
                            }
                            if parallel_clocks_rejected.get(rej_pos).copied()
                                == Some(clk_idx as usize)
                            {
                                rej_pos += 1;
                                continue;
                            }
                            clock_logic_idx_by_slot[cand.slot.index()] = clk_idx;
                        }
                        if let Some(batch) = self.scan_batch.as_mut() {
                            let _ = batch.drain_debited_targets();
                        }
                    }
                }
                let mut deferred_turn = 0usize;
                // Only a world visit or a building commit can change these
                // dependencies. Local clocks and scan claims cannot.
                let mut changes = None;
                for (idx, visit) in pre_plans.serial_visits(serial_clock_fallbacks) {
                    while pending_clock_recovers
                        .last()
                        .is_some_and(|&(clk_idx, _)| clk_idx < idx)
                    {
                        let (clk_idx, tid) = pending_clock_recovers.pop().unwrap();
                        if (self.substrate.logic.removals() == logic_removals_before
                            || self.substrate.logic.survives_at(
                                clk_idx,
                                tid,
                                initial_appended_mark,
                            ))
                            && self
                                .substrate
                                .entities
                                .slot_of(tid)
                                .is_some_and(|slot| {
                                    self.substrate.entities.status_at(slot).is_object_alive()
                                })
                            && self
                                .substrate
                                .entities
                                .recover_estimated_health(tid, binary_frame)
                        {
                            self.idle_sleep.steady_recovers += 1;
                        }
                    }
                    use super::parallel_ai::{PreMovePlan, Visit};
                    let stable_id = initial_logic[idx];
                    if matches!(visit, Visit::Full(PreMovePlan::NonEntity)) {
                        continue;
                    }
                    if matches!(
                        visit,
                        Visit::Full(PreMovePlan::Deferred | PreMovePlan::DeferredFullAi)
                    ) {
                        // VERA-only (sim-scale, results unchanged): ask for
                        // the record of the deferred turn a few on, as
                        // `next_live_object` does.
                        if let Some(&ahead) = deferred_phase1.get(deferred_turn + WARM_AHEAD) {
                            self.substrate.entities.warm_with_slot_hint(
                                self.substrate.logic.hint_at(ahead, initial_logic[ahead]),
                                initial_logic[ahead],
                            );
                        }
                        deferred_turn += 1;
                    }
                    if self.substrate.logic.removals() != logic_removals_before
                        && !self
                            .substrate
                            .logic
                            .survives_at(idx, stable_id, initial_appended_mark)
                    {
                        continue;
                    }
                    let invalidation = *changes.get_or_insert_with(|| {
                        super::parallel_ai::Phase1WorldInvalidation {
                            radiation_changed: self.radiation.generation() != rad_gen_before,
                            ownership_changed: outcome.ownership_changed
                                || self.substrate.entities.owner_changes() != owner_changes_before,
                            bridge_state_changed: outcome.bridge_state_changed,
                            building_entries_changed: self.substrate.occupancy.building_entries()
                                != building_entries_before,
                            destroyed_structure: outcome.destroyed_structure,
                            zone_grid_changed: self
                                .map
                                .zone_grid
                                .as_ref()
                                .map(|z| z.hierarchy_generation())
                                != zone_gen_before,
                            house_heal_due,
                            firestorm_active: rules.ares() && self.ares_firestorm.any_active(),
                        }
                    });
                    if let Visit::Clock(clock) = visit
                        && let Some(candidate) = clock.apply(
                            &mut self.substrate.entities,
                            &self.bombs,
                            &self.unit_voice_visit_interest,
                            &mut self.idle_sleep,
                            binary_frame,
                            invalidation,
                            stable_id,
                        )
                    {
                        exception_candidates.push((idx as u32, candidate));
                        #[cfg(feature = "debug-tools")]
                        exception_debug_before.push(None);
                        continue;
                    }
                    let plan = visit.expand();
                    match plan {
                        PreMovePlan::NonEntity => continue,
                        PreMovePlan::Deferred | PreMovePlan::DeferredFullAi => {}
                        super::parallel_ai::PreMovePlan::SleepCounted {
                            slot,
                            wake_at,
                            note,
                            category,
                        } => {
                            if super::parallel_ai::try_commit_pure_sleeper(
                                &mut self.substrate.entities,
                                &self.bombs,
                                &self.power_states,
                                &self.unit_voice_visit_interest,
                                &mut self.idle_sleep,
                                binary_frame,
                                invalidation.radiation_changed,
                                phobos_rules,
                                invalidation.building_entries_changed,
                                stable_id,
                                slot,
                                wake_at,
                                note,
                                category,
                            ) {
                                if category == EntityCategory::Infantry {
                                    if let Some(candidate) =
                                        super::parallel_ai::counted_infantry_candidate(
                                            &mut self.substrate.entities,
                                            binary_frame,
                                            stable_id,
                                            slot,
                                        )
                                    {
                                        exception_candidates.push((idx as u32, candidate));
                                        #[cfg(feature = "debug-tools")]
                                        exception_debug_before.push(None);
                                    }
                                } else {
                                    // A building's visit is its whole turn, and
                                    // the turn ends with the world's work at its
                                    // slot: the sound delivered so far and the
                                    // commit that publishes pending overlay
                                    // Recalcs and smudge dirt, as a counted
                                    // visit in the serial walk does
                                    // (`Simulation::visit_sleeper`).
                                    object_ctx
                                        .effects
                                        .flush_sound(|| self.client_world(), rules);
                                    let receipt =
                                        self.commit_no_fire(rules, &mut object_ctx.effects);
                                    outcome.bridge_state_changed |= receipt.bridge_state_changed;
                                    outcome.destroyed_structure |= receipt.structure_destroyed;
                                    changes = None;
                                }
                                continue;
                            }
                        }
                        super::parallel_ai::PreMovePlan::SteadyFoot {
                            slot,
                            entered_quiet,
                            newly_steady: _,
                            newly_steady_summary: _,
                            advance_stage,
                            recover_health,
                            target_check_counted,
                            body_frame_before_process,
                            gattling,
                            due_handler,
                            plan_deps,
                            watch_target_id,
                            watch_target_slot,
                            passive_scan,
                            local_ticks,
                        } => {
                            // A planned due handler or passive scan draws for
                            // this object's turn.
                            #[cfg(any(test, feature = "test-support"))]
                            let _draw_context = crate::sim::rng::observe_logic_object(stable_id);
                            let env_check = (invalidation.radiation_changed
                                || invalidation.firestorm_active)
                                .then_some(super::parallel_ai::Phase1EnvCheck {
                                    occupancy: &self.substrate.occupancy,
                                    voxel_anims: &self.substrate.voxel_anims,
                                    interner: &self.interner,
                                    terrain_objects: &self.terrain_objects,
                                    receiver_fixture: &self.receiver_fixture,
                                    resolved_terrain: self.map.resolved_terrain.as_ref(),
                                    radiation: &self.radiation,
                                    ares_firestorm: &self.ares_firestorm,
                                    rules,
                                });
                            let has_turn_work =
                                !matches!(due_handler, super::techno_ai::SteadyHandler::None)
                                    || passive_scan.is_some()
                                    || local_ticks != 0;
                            let turn =
                                has_turn_work.then(|| super::parallel_ai::SteadyTurnCommit {
                                    scenario_rng: &mut self.scenario_rng,
                                    turn_streams: self.turn_streams,
                                    rules,
                                    interner: &self.interner,
                                    session: &self.session,
                                    houses: &self.houses,
                                    scan_batch: &mut self.scan_batch,
                                    due_handler,
                                    passive_scan,
                                    local_ticks,
                                });
                            if let Some(candidate) = super::parallel_ai::try_commit_pure_steady_foot(
                                &mut self.substrate.entities,
                                &self.bombs,
                                &self.unit_voice_visit_interest,
                                &mut self.idle_sleep,
                                binary_frame,
                                invalidation,
                                env_check.as_ref(),
                                stable_id,
                                slot,
                                entered_quiet,
                                advance_stage,
                                recover_health,
                                target_check_counted,
                                plan_deps,
                                watch_target_id,
                                watch_target_slot,
                                body_frame_before_process,
                                turn,
                            ) {
                                if gattling {
                                    super::steady_ai::steady_gattling_sound_at(
                                        self.client_world(),
                                        candidate.slot,
                                        stable_id,
                                        rules,
                                        &mut object_ctx.effects,
                                    );
                                }
                                exception_candidates.push((idx as u32, candidate));
                                #[cfg(feature = "debug-tools")]
                                exception_debug_before.push(None);
                                continue;
                            }
                        }
                    }
                    changes = None;
                    let skip_steady_recheck = matches!(plan, PreMovePlan::DeferredFullAi);
                    #[cfg(any(test, feature = "test-support"))]
                    let _draw_context = crate::sim::rng::observe_logic_object(stable_id);
                    enter_turn_stream(&mut self.scenario_rng, self.turn_streams, stable_id);
                    let visited = visit_live_object(
                        self,
                        stable_id,
                        VisitStage::PreMovement {
                            skip_steady_recheck,
                        },
                        rules,
                        &mut object_ctx,
                        &mut outcome,
                    );
                    leave_turn_stream(&mut self.scenario_rng, self.turn_streams, stable_id);
                    if track_clock_debits
                        && !clock_candidates.is_empty()
                        && self
                            .scan_batch
                            .as_ref()
                            .is_some_and(super::techno_ai::ScanBatch::has_debited_targets)
                        && let Some(batch) = self.scan_batch.as_mut()
                    {
                        for tid in batch.drain_debited_targets() {
                            if let Some(slot) = self.substrate.entities.slot_of(tid)
                                && let Some(entry) = clock_logic_idx_by_slot.get_mut(slot.index())
                            {
                                let clk_idx = *entry;
                                if clk_idx != u32::MAX && (clk_idx as usize) > idx {
                                    *entry = u32::MAX;
                                    let clk_usize = clk_idx as usize;
                                    let pos = pending_clock_recovers
                                        .partition_point(|&(c, _)| c > clk_usize);
                                    pending_clock_recovers.insert(pos, (clk_usize, tid));
                                }
                            }
                        }
                    }
                    match visited {
                        Ok(Some(suspended)) => {
                            exception_candidates.push((idx as u32, suspended.candidate));
                            #[cfg(feature = "debug-tools")]
                            exception_debug_before.push(suspended.debug_before);
                        }
                        Ok(None) => {}
                        Err(error) => {
                            walked = Err(error);
                            break;
                        }
                    }
                }
                if track_clock_debits && !clock_candidates.is_empty() {
                    for &(_, cand) in clock_candidates.iter() {
                        clock_logic_idx_by_slot[cand.slot.index()] = u32::MAX;
                    }
                }
                if walked.is_ok() {
                    while let Some((clk_idx, tid)) = pending_clock_recovers.pop() {
                        if (self.substrate.logic.removals() == logic_removals_before
                            || self.substrate.logic.survives_at(
                                clk_idx,
                                tid,
                                initial_appended_mark,
                            ))
                            && self
                                .substrate
                                .entities
                                .slot_of(tid)
                                .is_some_and(|slot| {
                                    self.substrate.entities.status_at(slot).is_object_alive()
                                })
                            && self
                                .substrate
                                .entities
                                .recover_estimated_health(tid, binary_frame)
                        {
                            self.idle_sleep.steady_recovers += 1;
                        }
                    }
                    if object_ctx.effects.has_sound_boundary() {
                        object_ctx
                            .effects
                            .flush_sound(|| self.client_world(), rules);
                    }
                    if super::damage_consequences::commit_work_pending(
                        self.map.overlay_grid.as_ref(),
                        self.map.smudge_grid.as_ref(),
                    ) {
                        let receipt = self.commit_no_fire(rules, &mut object_ctx.effects);
                        outcome.bridge_state_changed |= receipt.bridge_state_changed;
                        outcome.destroyed_structure |= receipt.structure_destroyed;
                    }
                    // Merge parallel Clock candidates and serial exception
                    // candidates back into ascending Logic index order,
                    // dropping any Clock candidate rejected pre-walk or removed
                    // from Logic during the walk.
                    let logic_removed = self.substrate.logic.removals() != logic_removals_before;
                    candidates.reserve(clock_candidates.len() + exception_candidates.len());
                    let mut ci = 0usize;
                    let mut ei = 0usize;
                    let mut rej_pos = 0usize;
                    while ci < clock_candidates.len() || ei < exception_candidates.len() {
                        let take_clock = match (
                            clock_candidates.get(ci),
                            exception_candidates.get(ei),
                        ) {
                            (Some(&(c_idx, _)), Some(&(e_idx, _))) => c_idx < e_idx,
                            (Some(_), None) => true,
                            (None, Some(_)) => false,
                            (None, None) => break,
                        };
                        if take_clock {
                            let (c_idx, cand) = clock_candidates[ci];
                            ci += 1;
                            let c_idx_usize = c_idx as usize;
                            while parallel_clocks_rejected
                                .get(rej_pos)
                                .is_some_and(|&r| r < c_idx_usize)
                            {
                                rej_pos += 1;
                            }
                            if parallel_clocks_rejected.get(rej_pos) == Some(&c_idx_usize) {
                                rej_pos += 1;
                                continue;
                            }
                            if logic_removed
                                && (!self.substrate.logic.survives_at(
                                    c_idx_usize,
                                    cand.id,
                                    initial_appended_mark,
                                ) || self
                                    .substrate
                                    .entities
                                    .resolve_slot(Some(cand.slot), cand.id)
                                    .is_none())
                            {
                                continue;
                            }
                            candidates.push(cand);
                            #[cfg(feature = "debug-tools")]
                            debug_before_list.push(None);
                        } else {
                            let (_, cand) = exception_candidates[ei];
                            candidates.push(cand);
                            #[cfg(feature = "debug-tools")]
                            debug_before_list.push(exception_debug_before[ei].take());
                            ei += 1;
                        }
                    }
                }
            }
            self.approach_batch.clear();

            // Phase 2: parallel movement compute + direct-slot pure commit +
            // deterministic deferred world commit; then fused Phase 2 post-move
            // & Phase 3 post-turn parallel compute + deterministic commits.
            if walked.is_ok() && !candidates.is_empty() {
                if let Some(terrain) = self.map.resolved_terrain.as_mut() {
                    terrain.refresh_hot_cells();
                }
                if let Err(error) = self.run_movement_phase(
                    candidates,
                    &mut scratch.movement,
                    &dummy,
                    rules,
                    &mut object_ctx,
                    &mut outcome,
                ) {
                    walked = Err(error);
                }

                // Flush pending overlay/smudge work before the fused post-move +
                // post-turn parallel pass (neither post-move nor move sounds
                // produce overlay/smudge dirt).
                if walked.is_ok()
                    && super::damage_consequences::commit_work_pending(
                        self.map.overlay_grid.as_ref(),
                        self.map.smudge_grid.as_ref(),
                    )
                {
                    let receipt = self.commit_no_fire(rules, &mut object_ctx.effects);
                    outcome.bridge_state_changed |= receipt.bridge_state_changed;
                    outcome.destroyed_structure |= receipt.structure_destroyed;
                }

                // Fused Phase 2 post-move & Phase 3 post-turn parallel compute,
                // followed by deterministic post-move commits, pure Phase 3
                // commits, Gattling tails, and serial deferred shooters.
                if walked.is_ok() {
                    if let Some(terrain) = self.map.resolved_terrain.as_mut() {
                        terrain.refresh_hot_cells();
                    }
                    self.prepare_combat_phase(
                        candidates,
                        &scratch.movement.admitted,
                        &scratch.movement.ended,
                        &mut scratch.fire,
                        &dummy,
                        rules,
                        &mut object_ctx,
                    );
                    let deferred_post = scratch.fire.deferred_mut();
                    let deferred_len = deferred_post.len();
                    for turn in 0..deferred_len {
                        let idx = deferred_post[turn].index;
                        let fire_answer = deferred_post[turn].answer;
                        let prepared_shot = deferred_post[turn].prepared.take();
                        let survived = deferred_post[turn].survived;
                        // VERA-only (sim-scale, results unchanged): ask for the
                        // record of the turn a few on.
                        if let Some(ahead) = deferred_post.get(turn + WARM_AHEAD) {
                            self.substrate.entities.warm_at_slot(candidates[ahead.index].slot);
                        }
                        let candidate = candidates[idx];
                        let stable_id = candidate.id;
                        #[cfg(feature = "debug-tools")]
                        let debug_before = debug_before_list[idx].take();
                        #[cfg(any(test, feature = "test-support"))]
                        let _draw_context = crate::sim::rng::observe_logic_object(stable_id);
                        self.substrate
                            .entities
                            .focus_slot(candidate.slot, stable_id);
                        enter_turn_stream_phase(
                            &mut self.scenario_rng,
                            self.turn_streams,
                            stable_id,
                            PHASE_POST_MOVE_RNG_SALT,
                        );
                        self.fire_answers.begin_visit();
                        let rem_before = self.substrate.logic.removals();
                        let owner_before = self.substrate.entities.owner_changes();
                        let ins_before = self.substrate.entities.insertions();
                        let occ_before = self.substrate.occupancy.generation();
                        let pre_flags = (
                            outcome.destroyed_structure,
                            outcome.bridge_state_changed,
                            outcome.ownership_changed,
                        );
                        let pre_slot_hint = self
                            .substrate
                            .entities
                            .resolve_slot(Some(candidate.slot), stable_id);
                        let pre_snapshot = pre_slot_hint.and_then(|slot| {
                            let cat = self.substrate.entities.category_at(slot);
                            if !matches!(cat, EntityCategory::Unit | EntityCategory::Infantry) {
                                return None;
                            }
                            let entity = self.substrate.entities.get_slot(slot)?;
                            if !phase3_entity_eligible_for_safe_target(entity) {
                                return None;
                            }
                            Some((
                                slot,
                                self.substrate.entities.status_at(slot),
                                self.substrate.entities.health_at(slot),
                                self.substrate.entities.body_facing_at(slot),
                                self.substrate.entities.mission_at(slot).current(),
                                (
                                    entity.position.rx(),
                                    entity.position.ry(),
                                    entity.position.z(),
                                    entity.position.exact_z_leptons(),
                                    entity.position.sub_x(),
                                    entity.position.sub_y(),
                                ),
                                entity.foot_speed.clone(),
                                entity.cloak().map(|c| c.state()),
                                entity.infantry.as_ref().is_some_and(|i| i.is_prone()),
                                entity.infantry_deploy_doing(),
                                entity.navigation.nav_com().is_some(),
                                crate::sim::movement::motion_query::is_moving(entity),
                                entity
                                    .locomotor
                                    .as_ref()
                                    .map(|l| (l.active_kind(), l.is_overridden())),
                                entity.chrono_warp_latch(),
                                entity
                                    .mission_leaf
                                    .as_unit()
                                    .map(|l| (l.deploy_begin_active(), l.deploy_reverse_active())),
                            ))
                        });
                        self.fire_answers.offer_phase3(
                            &self.substrate.entities,
                            stable_id,
                            fire_answer,
                            prepared_shot,
                        );
                        self.substrate
                            .entities
                            .begin_visit_write_guard(pre_slot_hint);
                        let visited = visit_live_object(
                            self,
                            stable_id,
                            VisitStage::PostMovement {
                                entered_quiet: candidate.entered_quiet,
                                survived,
                                #[cfg(feature = "debug-tools")]
                                debug_before,
                            },
                            rules,
                            &mut object_ctx,
                            &mut outcome,
                        );
                        let other_written = self.substrate.entities.end_visit_write_guard();
                        self.fire_answers.withdraw();
                        leave_turn_stream(&mut self.scenario_rng, self.turn_streams, stable_id);
                        if let Err(error) = visited {
                            walked = Err(error);
                            break;
                        }
                        let post_flags = (
                            outcome.destroyed_structure,
                            outcome.bridge_state_changed,
                            outcome.ownership_changed,
                        );
                        if other_written
                            || self.substrate.logic.removals() != rem_before
                            || self.substrate.entities.owner_changes() != owner_before
                            || self.substrate.entities.insertions() != ins_before
                            || self.substrate.occupancy.generation() != occ_before
                            || post_flags != pre_flags
                            || self.fire_answers.visit_had_cross_write()
                        {
                            self.fire_answers.mark_global_cross_write();
                        } else if let Some((
                            pre_slot,
                            pre_status,
                            pre_health,
                            pre_body_facing,
                            pre_mission,
                            pre_pos,
                            pre_speed,
                            pre_cloak,
                            pre_prone,
                            pre_deploy_doing,
                            pre_has_nav,
                            pre_is_moving,
                            pre_loco,
                            pre_chrono_latch,
                            pre_unit_deploy,
                        )) = pre_snapshot
                            && self
                                .substrate
                                .entities
                                .resolve_slot(Some(pre_slot), stable_id)
                                == Some(pre_slot)
                            && self.substrate.entities.status_at(pre_slot) == pre_status
                            && self.substrate.entities.health_at(pre_slot) == pre_health
                            && self.substrate.entities.body_facing_at(pre_slot) == pre_body_facing
                            && self.substrate.entities.mission_at(pre_slot).current() == pre_mission
                            && self
                                .substrate
                                .entities
                                .get_slot(pre_slot)
                                .is_some_and(|entity| {
                                    (
                                        entity.position.rx(),
                                        entity.position.ry(),
                                        entity.position.z(),
                                        entity.position.exact_z_leptons(),
                                        entity.position.sub_x(),
                                        entity.position.sub_y(),
                                    ) == pre_pos
                                        && entity.foot_speed == pre_speed
                                        && entity.cloak().map(|c| c.state()) == pre_cloak
                                        && entity.infantry.as_ref().is_some_and(|i| i.is_prone())
                                            == pre_prone
                                        && entity.infantry_deploy_doing() == pre_deploy_doing
                                        && entity.navigation.nav_com().is_some() == pre_has_nav
                                        && crate::sim::movement::motion_query::is_moving(entity)
                                            == pre_is_moving
                                        && entity
                                            .locomotor
                                            .as_ref()
                                            .map(|l| (l.active_kind(), l.is_overridden()))
                                            == pre_loco
                                        && entity.chrono_warp_latch() == pre_chrono_latch
                                        && entity.mission_leaf.as_unit().map(|l| {
                                            (l.deploy_begin_active(), l.deploy_reverse_active())
                                        }) == pre_unit_deploy
                                        && phase3_entity_eligible_for_safe_target(entity)
                                })
                        {
                            self.fire_answers.mark_slot_safe_target(pre_slot);
                        }
                    }
                }
            }

            // Phase 4: non-Entity LogicVector objects (parallel Bullet flight,
            // parallel pure Anim steps, serial Waves/VoxelAnims/Spotlights/
            // ParticleSystems/TerrainObjects) plus newly appended objects
            // spawned during Phases 1-4.
            if walked.is_ok() {
                let bullet_ids = &mut scratch.bullet_ids;
                let anim_ids = &mut scratch.anim_ids;
                let other_non_entities = &mut scratch.other_non_entities;
                for &idx in non_entities.iter() {
                    let stable_id = initial_logic[idx];
                    if self.substrate.logic.removals() != logic_removals_before
                        && !self
                            .substrate
                            .logic
                            .survives_at(idx, stable_id, initial_appended_mark)
                    {
                        continue;
                    }
                    use super::substrate::ObjectKind;
                    match self.substrate.logic.kind_at(idx, stable_id) {
                        Some(ObjectKind::Projectile) => bullet_ids.push(stable_id),
                        Some(ObjectKind::Anim) => anim_ids.push(stable_id),
                        None if self.projectiles.get(stable_id).is_some() => {
                            bullet_ids.push(stable_id)
                        }
                        None if self.substrate.anims.get(stable_id).is_some() => {
                            anim_ids.push(stable_id)
                        }
                        _ => other_non_entities.push(stable_id),
                    }
                }

                // Phase 4a: batch initial projectiles plus newly-appended
                // Phase 1-3 projectiles into one flight and read-only AoE pass,
                // commit pure flights, then deterministically commit prepared
                // detonations/expiries and deferred turns in active-object order.
                let stepped_appended_bullets = &mut scratch.stepped_appended_bullets;
                self.substrate.logic.collect_appended_projectiles(
                    initial_appended_mark,
                    initial_logic.len(),
                    |id| self.projectiles.get(id).is_some(),
                    bullet_ids,
                    stepped_appended_bullets,
                );
                let phase4_appended_mark = self.substrate.logic.append_watermark();
                let phase4_removals_before = self.substrate.logic.removals();
                if !bullet_ids.is_empty() {
                    let post_flight_bullets = {
                        let _area = crate::sim::frame_profile::area(
                            crate::sim::frame_profile::phase::BULLETS,
                        );
                        let truce_harvesters =
                            self.session.truce_harvester_types(rules, &self.interner);
                        let plans = {
                            let view = crate::sim::combat::parallel_bullets::ParallelBulletView {
                                projectiles: &self.projectiles,
                                entities: &self.substrate.entities,
                                occupancy: &self.substrate.occupancy,
                                terrain_objects: &self.terrain_objects,
                                interner: &self.interner,
                                alliances: &self.house_alliances,
                                terrain: self.map.resolved_terrain.as_ref(),
                                overlays: self.map.overlay_grid.as_ref(),
                                overlay_registry,
                                ares_firestorm: &self.ares_firestorm,
                                map_size: super::map_size_diamond(
                                    self.playfield_bounds(),
                                    self.playfield_size_height(),
                                ),
                                binary_frame: self.session.binary_frame(),
                                module_flight_active:
                                    crate::sim::ext_modules::projectiles::module_flight_active(
                                        &self.trigger_runtime,
                                        &self.ext_modules,
                                    ),
                                rule_handles: self.resolved_rule_handles(),
                                scenario_no_damage: self.session.no_damage(),
                                harvester_immune: self.session.harvester_immune(),
                                truce_harvesters: &truce_harvesters,
                                rules,
                                dummy: &dummy,
                            };
                            crate::sim::combat::parallel_bullets::compute_bullet_batch(
                                &view,
                                bullet_ids,
                            )
                        };
                        crate::sim::combat::parallel_bullets::apply_pure_bullet_batch(
                            &mut self.projectiles,
                            bullet_ids,
                            plans,
                        )
                    };
                    let mut phase4_bridge_changed = false;
                    let mut phase4_structure_destroyed = false;
                    let mut phase4_owner_changed = false;
                    let phase4_occ_gen_before = self.substrate.occupancy.generation();
                    let phase4_airborne_gen_before = self.substrate.entities.airborne_generation();
                    let phase4_entity_insertions_before = self.substrate.entities.insertions();
                    let phase4_entity_removals_before = self.substrate.entities.removals();
                    let phase4_owner_changes_before = self.substrate.entities.owner_changes();
                    let phase4_pending_delete_before = self.substrate.pending_delete.len();
                    let phase4_death_begins_before = self.substrate.entities.death_begins();
                    let phase4_terrain_objs_before = self.terrain_objects.objects().len();
                    let phase4_wall_epoch_before = self
                        .map
                        .overlay_grid
                        .as_ref()
                        .map(|grid| grid.blocker_plane_epoch());
                    let phase4_interner_len_before = self.interner.len();
                    for step in post_flight_bullets {
                        let stable_id = step.id();
                        if self.substrate.logic.removals() != phase4_removals_before
                            && !self
                                .substrate
                                .logic
                                .first_append_number(stable_id)
                                .is_some_and(|num| num < phase4_appended_mark)
                        {
                            continue;
                        }
                        let phase4_geometry_changed = phase4_bridge_changed
                            || phase4_structure_destroyed
                            || self.terrain_objects.objects().len() != phase4_terrain_objs_before
                            || self
                                .map
                                .overlay_grid
                                .as_ref()
                                .map(|grid| grid.blocker_plane_epoch())
                                != phase4_wall_epoch_before;
                        match step {
                            crate::sim::combat::parallel_bullets::BulletPostFlight::Prepared(
                                id,
                                mut prepared,
                            ) if !phase4_geometry_changed
                                && !self.substrate.entities.contains(id)
                                && self
                                    .projectiles
                                    .get(id)
                                    .is_some_and(|stored| prepared.matches_stored(stored)) =>
                            {
                                // Any ground/airborne occupancy, liveness, or ownership mutation
                                // (spawn, unlimbo, move, death, or limbo removal of a ground or
                                // airborne unit) invalidates cached PreparedArea snapshots.
                                let phase4_area_stale = self.substrate.occupancy.generation()
                                    != phase4_occ_gen_before
                                    || self.substrate.entities.airborne_generation()
                                        != phase4_airborne_gen_before
                                    || self.substrate.entities.insertions()
                                        != phase4_entity_insertions_before
                                    || self.substrate.entities.removals()
                                        != phase4_entity_removals_before
                                    || self.substrate.entities.owner_changes()
                                        != phase4_owner_changes_before
                                    || self.substrate.pending_delete.len()
                                        != phase4_pending_delete_before
                                    || self.substrate.entities.death_begins()
                                        != phase4_death_begins_before
                                    || phase4_owner_changed
                                    || (self.session.harvester_immune()
                                        && self.interner.len() != phase4_interner_len_before);
                                if phase4_area_stale {
                                    prepared.clear_prepared_areas();
                                }
                                #[cfg(any(test, feature = "test-support"))]
                                let _draw_context = crate::sim::rng::observe_logic_object(id);
                                enter_turn_stream(&mut self.scenario_rng, self.turn_streams, id);
                                let ai = self.commit_prepared_logic_bullet(
                                    id,
                                    *prepared,
                                    rules,
                                    &mut object_ctx,
                                );
                                if has_world_follow_ups(
                                    &self.substrate.anims,
                                    &self.substrate.discovery_follow_ups,
                                ) {
                                    self.apply_world_follow_ups(rules, &mut object_ctx.effects);
                                }
                                phase4_bridge_changed |= ai.bridge_state_changed;
                                phase4_structure_destroyed |= ai.destroyed_structure;
                                phase4_owner_changed |= ai.ownership_changed();
                                outcome.bridge_state_changed |= ai.bridge_state_changed;
                                outcome.destroyed_structure |= ai.destroyed_structure;
                                outcome.ownership_changed |= ai.ownership_changed();
                                leave_turn_stream(&mut self.scenario_rng, self.turn_streams, id);
                            }
                            crate::sim::combat::parallel_bullets::BulletPostFlight::Prepared(
                                id,
                                _,
                            )
                            | crate::sim::combat::parallel_bullets::BulletPostFlight::Deferred(
                                id,
                            ) => {
                                let saved_bridge = outcome.bridge_state_changed;
                                let saved_structure = outcome.destroyed_structure;
                                let saved_ownership = outcome.ownership_changed;
                                outcome.bridge_state_changed = false;
                                outcome.destroyed_structure = false;
                                outcome.ownership_changed = false;
                                let visit = visit_full_turn(
                                    self,
                                    id,
                                    rules,
                                    &mut object_ctx,
                                    &mut outcome,
                                );
                                phase4_bridge_changed |= outcome.bridge_state_changed;
                                phase4_structure_destroyed |= outcome.destroyed_structure;
                                phase4_owner_changed |= outcome.ownership_changed;
                                outcome.bridge_state_changed |= saved_bridge;
                                outcome.destroyed_structure |= saved_structure;
                                outcome.ownership_changed |= saved_ownership;
                                if let Err(error) = visit {
                                    walked = Err(error);
                                    break;
                                }
                            }
                        }
                    }
                }

                // Phase 4b: parallel pure Anim steps (after bullet detonations so
                // owner-attached anims observe any PointerExpired inactivation),
                // batching both initial anims and newly-spawned Phase 1-4a anims
                // (muzzle flashes, detonations, explosions) before deterministic
                // serial spawning/damaging/retiring anims.
                let stepped_appended_anims = &mut scratch.stepped_appended_anims;
                if walked.is_ok() {
                    if self.substrate.logic.removals() != logic_removals_before {
                        anim_ids.retain(|&id| {
                            self.substrate
                                .logic
                                .first_append_number(id)
                                .is_some_and(|num| num < initial_appended_mark)
                        });
                    }
                    let mut scan_mark = initial_appended_mark;
                    let mut scan_cursor = initial_logic.len();
                    while let Some((stable_id, append_num)) = self
                        .substrate
                        .logic
                        .next_appended_entry_at(&mut scan_mark, &mut scan_cursor)
                    {
                        if self.substrate.anims.get(stable_id).is_some()
                            && !self.substrate.entities.contains(stable_id)
                        {
                            anim_ids.push(stable_id);
                            stepped_appended_anims.push(append_num);
                        }
                    }
                }
                let phase4b_appended_mark = self.substrate.logic.append_watermark();
                let phase4b_removals_before = self.substrate.logic.removals();
                if walked.is_ok() && !anim_ids.is_empty() {
                    let deferred_anims = {
                        let _area = crate::sim::frame_profile::area(
                            crate::sim::frame_profile::phase::EFFECTS,
                        );
                        let plans = {
                            let view = crate::sim::anim_class::parallel_anim::ParallelAnimView {
                                anims: &self.substrate.anims,
                                pending_delete: &self.substrate.pending_delete,
                                interner: &self.interner,
                                rules,
                                binary_frame: self.session.binary_frame(),
                                has_overlay_registry: object_ctx.overlay_registry.is_some(),
                            };
                            crate::sim::anim_class::parallel_anim::compute_anim_batch(
                                &view, &anim_ids,
                            )
                        };
                        crate::sim::anim_class::parallel_anim::apply_pure_anim_batch(
                            &mut self.substrate.anims,
                            &anim_ids,
                            &plans,
                        )
                    };
                    let has_overlay_registry = object_ctx.overlay_registry.is_some();
                    for deferred in deferred_anims {
                        let stable_id = deferred.id;
                        if self.substrate.logic.removals() != phase4b_removals_before
                            && !self
                                .substrate
                                .logic
                                .first_append_number(stable_id)
                                .is_some_and(|num| num < phase4b_appended_mark)
                        {
                            continue;
                        }
                        // A plain completion read again at its turn (an
                        // earlier turn may have changed the anim) retires the
                        // anim as the full turn would: the same stream, visit
                        // writes, retirement and follow-ups, without the
                        // dispatch and the visit's gates, which all pass and
                        // write nothing for it. Under Ares the visit's light
                        // step returns at once for such an anim, which has no
                        // `AlphaImage=`. Any other anim takes the full turn.
                        let plain_runtime = if deferred.completes_plainly
                            && !self.substrate.entities.contains(stable_id)
                        {
                            crate::sim::anim_class::parallel_anim::ParallelAnimView {
                                anims: &self.substrate.anims,
                                pending_delete: &self.substrate.pending_delete,
                                interner: &self.interner,
                                rules,
                                binary_frame: self.session.binary_frame(),
                                has_overlay_registry,
                            }
                            .plain_completion_of(stable_id)
                        } else {
                            None
                        };
                        if let Some(runtime) = plain_runtime {
                            #[cfg(any(test, feature = "test-support"))]
                            let _draw_context = crate::sim::rng::observe_logic_object(stable_id);
                            enter_turn_stream(
                                &mut self.scenario_rng,
                                self.turn_streams,
                                stable_id,
                            );
                            {
                                let _area = crate::sim::frame_profile::area(
                                    crate::sim::frame_profile::phase::EFFECTS,
                                );
                                crate::sim::anim_class::parallel_anim::mark_plain_completion(
                                    &mut self.substrate.anims,
                                    stable_id,
                                    runtime,
                                );
                                crate::sim::anim_class::destroy_anim(
                                    self.object_placement_scope_depth(),
                                    &mut self.substrate,
                                    &mut self.interner,
                                    &self.building_upgrade_art_names,
                                    &mut self.terrain_objects,
                                    &self.ore_growth_config,
                                    &mut self.ore_growth_state,
                                    &self.session,
                                    &mut self.scenario_rng,
                                    &mut self.native_unique_ids,
                                    &mut self.fog,
                                    &mut self.lifecycle_test_events,
                                    &mut self.sound_events,
                                    &mut self.projectiles,
                                    &mut self.waves,
                                    &mut self.expiry_listeners,
                                    &mut self.map.resolved_terrain,
                                    &self.map.shared_cell_dummy,
                                    &mut self.map.overlay_grid,
                                    &mut self.map.smudge_grid,
                                    &mut self.dirty_cells,
                                    &self.power_states,
                                    &mut self.alpha_shapes,
                                    stable_id,
                                    rules,
                                );
                            }
                            if has_world_follow_ups(
                                &self.substrate.anims,
                                &self.substrate.discovery_follow_ups,
                            ) {
                                self.apply_world_follow_ups(rules, &mut object_ctx.effects);
                            }
                            leave_turn_stream(
                                &mut self.scenario_rng,
                                self.turn_streams,
                                stable_id,
                            );
                            continue;
                        }
                        if let Err(error) =
                            visit_full_turn(self, stable_id, rules, &mut object_ctx, &mut outcome)
                        {
                            walked = Err(error);
                            break;
                        }
                    }
                }

                // Phase 4c: remaining non-Entity objects (Waves, VoxelAnims,
                // Spotlights, ParticleSystems, TerrainObjects).
                if walked.is_ok() {
                    for &stable_id in other_non_entities.iter() {
                        if self.substrate.logic.removals() != logic_removals_before
                            && !self
                                .substrate
                                .logic
                                .first_append_number(stable_id)
                                .is_some_and(|num| num < initial_appended_mark)
                        {
                            continue;
                        }
                        if let Err(error) =
                            visit_full_turn(self, stable_id, rules, &mut object_ctx, &mut outcome)
                        {
                            walked = Err(error);
                            break;
                        }
                    }
                }
            }
            if walked.is_ok() {
                let stepped_appended_bullets = &scratch.stepped_appended_bullets;
                let stepped_appended_anims = &scratch.stepped_appended_anims;
                let mut cursor = initial_logic.len();
                let mut bullet_pos = 0usize;
                let mut anim_pos = 0usize;
                while let Some((stable_id, append_num)) = self
                    .substrate
                    .logic
                    .next_appended_entry_at(&mut appended_mark, &mut cursor)
                {
                    while stepped_appended_bullets
                        .get(bullet_pos)
                        .is_some_and(|&skipped| skipped < append_num)
                    {
                        bullet_pos += 1;
                    }
                    if stepped_appended_bullets.get(bullet_pos) == Some(&append_num) {
                        bullet_pos += 1;
                        continue;
                    }
                    while stepped_appended_anims
                        .get(anim_pos)
                        .is_some_and(|&skipped| skipped < append_num)
                    {
                        anim_pos += 1;
                    }
                    if stepped_appended_anims.get(anim_pos) == Some(&append_num) {
                        anim_pos += 1;
                        continue;
                    }
                    if let Err(error) =
                        visit_full_turn(self, stable_id, rules, &mut object_ctx, &mut outcome)
                    {
                        walked = Err(error);
                        break;
                    }
                }
            }
            self.substrate.logic.flush_deferred_removals();
            self.substrate.entities.set_defer_compaction(false);
        }
        scratch.clear();
        self.pass_scratch.0 = Some(scratch);
        if let Some(batch) = self.path_batch.as_mut() {
            use crate::sim::mission::{MissionId, MissionType};
            let now = self.session.binary_frame();
            let moves = batch.formation_moves(
                &self.substrate.entities,
                &self.substrate.occupancy,
                self.map.path_grid.as_deref(),
                &*self.team_script_vm,
                now,
                rules,
            );
            for (id, target) in moves {
                if self.set_unit_destination(id, target, rules, false, effects)
                    && let Some((_, mission)) = self.substrate.entities.get_mut_with_mission(id)
                    && mission.effective().known() == Some(MissionType::Guard)
                {
                    mission.assign_transition(MissionId::from_known(MissionType::Move), now);
                }
            }
        }
        self.fog.settle_plane_writes();
        self.reveal_viewers.end();
        // A module that claimed a house during the pass seats it now, with
        // its sight (`ext_modules::claims`).
        self.settle_module_seats(rules);
        self.civilian_house_memo.end();
        self.approach_threat_memos.clear();
        self.approach_batch.clear();
        {
            let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::COMBAT);
            let (kills, fallen) = self.kill_witnesses.take();
            crate::sim::commander_bridge::credit_witnessed_kills(
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                &self.session,
                &mut self.houses,
                self.map.resolved_terrain.as_ref(),
                &self.power_states,
                rules,
                &kills,
                &fallen,
            );
        }
        finish_batched_path_searches(&mut self.path_batch);
        finish_batched_scans(&mut self.scan_batch);
        end_turn_streams(&mut self.scenario_rng, self.turn_streams);
        walked?;
        mark_resting_after_pass(
            &self.substrate.logic,
            &self.substrate.hidden_occupation,
            &mut self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.substrate.slave_managers,
            &self.substrate.miners,
            &self.bombs,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.object_custom_sounds,
            &self.houses,
            &self.idle_sleep,
            self.map.resolved_terrain.as_ref(),
            rules,
        );
        Ok(outcome)
    }
}

/// Enter the registered object's stream once. Effect callbacks finish at
/// this boundary. Only an entity can sleep, suspend movement or switch to
/// a different stream for a later phase.
fn visit_full_turn(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut techno_ai::ObjectAiCtx<'_>,
    outcome: &mut LiveObjectPassOutcome,
) -> Result<(), super::FrameAdvanceError> {
    #[cfg(any(test, feature = "test-support"))]
    let _draw_context = crate::sim::rng::observe_logic_object(id);
    enter_turn_stream(&mut sim.scenario_rng, sim.turn_streams, id);
    let result = if sim.substrate.entities.contains(id) {
        visit_live_object(sim, id, VisitStage::Full, rules, ctx, outcome).map(|_| ())
    } else {
        let ai = sim.object_ai_visit_one_with_effects(id, rules, ctx);
        if let Some(error) = ai.frame_error {
            Err(error)
        } else {
            if has_world_follow_ups(&sim.substrate.anims, &sim.substrate.discovery_follow_ups) {
                sim.apply_world_follow_ups(rules, &mut ctx.effects);
            }
            outcome.bridge_state_changed |= ai.bridge_state_changed;
            outcome.destroyed_structure |= ai.destroyed_structure;
            outcome.ownership_changed |= ai.ownership_changed();
            Ok(())
        }
    };
    leave_turn_stream(&mut sim.scenario_rng, sim.turn_streams, id);
    result
}

/// One object's visit in [`Simulation::advance_live_object_pass`]: its sleep
/// check, its turn (or pre/post-movement stage) and the turn's marks on the
/// pass's `outcome`.
fn visit_live_object(
    sim: &mut Simulation,
    stable_id: u64,
    stage: VisitStage,
    rules: &RuleSet,
    object_ctx: &mut techno_ai::ObjectAiCtx<'_>,
    outcome: &mut LiveObjectPassOutcome,
) -> Result<Option<SuspendedFoot>, super::FrameAdvanceError> {
    let (check, turn, debug_before) = match stage {
        VisitStage::Full | VisitStage::PreMovement { .. } => {
            #[cfg(feature = "debug-tools")]
            let debug_before =
                sim.substrate
                    .entities
                    .get_in_hot_slot(stable_id)
                    .and_then(|(slot, entity)| {
                        crate::sim::debug_event_log::DebugObservation::capture(
                            entity,
                            sim.substrate.entities.mission_at(slot),
                            sim.substrate.miners.get(stable_id).is_some(),
                        )
                    });
            #[cfg(not(feature = "debug-tools"))]
            let debug_before = ();
            // A sleeping object's visit is counted, not run (`idle_sleep`),
            // where the visit is its whole turn. An infantryman's Phase 1
            // visit is not: his turn goes on in Phases 2 and 3, which a
            // count would skip, so he wakes and takes it
            // (`parallel_ai::counted_infantry_candidate`).
            if matches!(stage, VisitStage::PreMovement { .. })
                && sim.substrate.entities.category_of(stable_id) == Some(EntityCategory::Infantry)
                && sim.substrate.entities.sleeps_until(stable_id).is_some()
            {
                sim.substrate.entities.wake(stable_id);
            }
            let check = match sim.visit_sleeper(stable_id, rules, &mut object_ctx.effects) {
                super::idle_sleep::SleepVisit::Counted => return Ok(None),
                super::idle_sleep::SleepVisit::Awake => None,
                super::idle_sleep::SleepVisit::Check(check) => Some(check),
            };
            let turn_stage = match stage {
                VisitStage::PreMovement {
                    skip_steady_recheck,
                } => TurnStage::PreMovement {
                    skip_steady_recheck,
                },
                _ => TurnStage::Full,
            };
            let turn = sim.run_live_object_turn(stable_id, turn_stage, rules, object_ctx)?;
            (check, turn, debug_before)
        }
        VisitStage::PostMovement {
            entered_quiet,
            survived,
            #[cfg(feature = "debug-tools")]
            debug_before,
        } => {
            #[cfg(not(feature = "debug-tools"))]
            let debug_before = ();
            let turn = if survived {
                sim.run_live_object_turn(
                    stable_id,
                    TurnStage::PostMovement { entered_quiet },
                    rules,
                    object_ctx,
                )?
            } else {
                ObjectTurnOutcome::default()
            };
            (None, turn, debug_before)
        }
    };
    // What the turn's anims and discoveries left for the world lands at the
    // end of the turn (or before Phase 2 for a suspended Foot), before its
    // sleep is asked ([`Simulation::apply_world_follow_ups`]).
    if has_world_follow_ups(&sim.substrate.anims, &sim.substrate.discovery_follow_ups) {
        sim.apply_world_follow_ups(rules, &mut object_ctx.effects);
    }
    if turn.tube_turn {
        outcome.tube_turns.insert(stable_id);
    }
    outcome.destroyed_structure |= turn.destroyed_structure;
    outcome.bridge_state_changed |= turn.bridge_state_changed;
    outcome.ownership_changed |= turn.ownership_changed;
    if let Some(candidate) = turn.suspended {
        return Ok(Some(SuspendedFoot {
            candidate,
            #[cfg(feature = "debug-tools")]
            debug_before,
        }));
    }
    if let Some(check) = check {
        let hash_after = check.hashes().then(|| sim.state_hash_owners());
        super::idle_sleep::finish_sleep_check(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.scenario_rng,
            &sim.main_rng,
            stable_id,
            *check,
            hash_after,
        );
    }
    // Sleep is asked here, at the end of the object's own turn: its
    // owner note must be the power this turn ran under. The quiet
    // and steady marks are asked after the pass
    // (`mark_resting_after_pass`).
    sleep_after_turn(
        &sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.substrate.slave_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.object_custom_sounds,
        &*sim.team_script_vm,
        &sim.houses,
        &sim.idle_sleep,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.planning,
        &sim.trigger_runtime,
        &sim.ext_modules,
        stable_id,
        rules,
    );
    #[cfg(feature = "debug-tools")]
    {
        let has_miner = sim.substrate.miners.get(stable_id).is_some();
        if let Some(before) = debug_before
            && let Some((entity, mission)) = sim.substrate.entities.get_mut_with_mission(stable_id)
        {
            before.record(entity, *mission, sim.session.binary_frame(), has_miner);
        }
    }
    #[cfg(not(feature = "debug-tools"))]
    let _ = debug_before;
    Ok(None)
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn advance_live_object_turn(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        object_ctx: &mut techno_ai::ObjectAiCtx<'_>,
    ) -> Result<ObjectTurnOutcome, super::FrameAdvanceError> {
        self.run_live_object_turn(stable_id, TurnStage::Full, rules, object_ctx)
    }

    fn run_live_object_turn(
        &mut self,
        stable_id: u64,
        stage: TurnStage,
        rules: &RuleSet,
        object_ctx: &mut techno_ai::ObjectAiCtx<'_>,
    ) -> Result<ObjectTurnOutcome, super::FrameAdvanceError> {
        let sim = self;
        let overlay_registry = object_ctx.overlay_registry;
        let mut outcome = ObjectTurnOutcome::default();
        // The turn looks this object up by id about a hundred times; from
        // here the store answers for it without its id index (VERA-only,
        // every answer unchanged).
        sim.substrate.entities.focus(stable_id);
        let full_salted = matches!(stage, TurnStage::Full) && sim.turn_streams;
        let phase1_entry_rng = full_salted.then(|| sim.scenario_rng.clone());
        let mut full_drew_scenario_rng = false;
        let mut full_switched_phase = false;
        let entered_quiet = match stage {
            TurnStage::PostMovement { entered_quiet } => {
                let quiet = entered_quiet && sim.quiet(stable_id);
                if sim
                    .substrate
                    .entities
                    .get_with_status(stable_id)
                    .is_none_or(|(e, status)| {
                        status.is_dying()
                            || !status.is_object_alive()
                            || (!quiet && e.ai_frozen(status))
                    })
                {
                    return Ok(outcome);
                }
                entered_quiet
            }
            TurnStage::Full | TurnStage::PreMovement { .. } => {
                // UnitClass::AI / InfantryClass::AI give an active TubeMovement
                // object the whole live-object turn.  Capture before the leaf:
                // successful finalization clears the payload but must still skip
                // every ordinary locomotor tail and the second mission checkpoint.
                // A quiet unit holds no tube (`world::quiet_units`). The mark only
                // clears during a turn, so a turn that starts loud stays loud and
                // asks no more; one that starts quiet asks the live mark.
                let (tube_active_at_entry, was_structure, entered_quiet) = sim
                    .substrate
                    .entities
                    .get_in_hot_slot(stable_id)
                    .map_or((false, false, false), |(slot, entity)| {
                        let quiet = sim.substrate.entities.is_quiet_at(slot);
                        let status = sim.substrate.entities.status_at(slot);
                        (
                            !quiet && tube_active(entity, status),
                            entity.category() == EntityCategory::Structure,
                            quiet,
                        )
                    });
                let quiet = |sim: &Simulation| entered_quiet && sim.quiet(stable_id);
                #[cfg(debug_assertions)]
                if entered_quiet {
                    check_quiet(
                        &sim.substrate.entities,
                        &sim.substrate.spawn_managers,
                        &sim.substrate.slave_managers,
                        &sim.substrate.miners,
                        &sim.bombs,
                        &sim.interner,
                        &sim.houses,
                        sim.session.binary_frame(),
                        stable_id,
                        rules,
                    );
                }
                let _building_area = was_structure.then(|| {
                    crate::sim::frame_profile::area(crate::sim::frame_profile::phase::BUILDINGS)
                });
                // A steady object's visit may be counted (`world::steady_ai`),
                // unless Phase 1 parallel planning already proved it acts.
                let mut ai = if matches!(
                    stage,
                    TurnStage::PreMovement {
                        skip_steady_recheck: true
                    }
                ) && !sim.idle_sleep.check
                {
                    sim.object_ai_visit_one_with_effects(stable_id, rules, object_ctx)
                } else {
                    sim.steady_ai_visit(stable_id, rules, object_ctx)
                };
                if let Some(error) = ai.frame_error.take() {
                    return Err(error);
                }
                outcome.bridge_state_changed |= ai.bridge_state_changed;
                outcome.destroyed_structure |= ai.destroyed_structure;
                outcome.ownership_changed |= ai.ownership_changed();
                // One read serves the three gates after the AI visit.
                let Some((entity, status)) = sim.substrate.entities.get_with_status(stable_id)
                else {
                    outcome.destroyed_structure |= was_structure;
                    return Ok(outcome);
                };
                let dying = status.is_dying();
                let foot = matches!(
                    entity.category(),
                    EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
                );
                if was_structure && dying {
                    outcome.destroyed_structure = true;
                }
                if dying || (!tube_active_at_entry && foot && !status.is_object_alive()) {
                    // Foot4DA53E..548 reloads Object+90 after TechnoAI and returns
                    // before locomotor Process when false. Health and the Rust dying
                    // state are independent: even Process's slope prelude must wait
                    // until this live owner admission succeeds. Entry-active Tube AI
                    // bypasses Foot AI and therefore does not reach this predicate.
                    // Evidence: tools/spatial_oracle/foot_enter_idle, foot_ai_reset rows.
                    return Ok(outcome);
                }
                // A temporal-warped object's leaf AI returned before its locomotor
                // Process (Unit 0x007362B5..0x007362CB, Infantry and Aircraft alike;
                // `Simulation::temporal_ai_prologue`). A quiet unit is not warped.
                if !quiet(sim) && entity.ai_frozen(status) {
                    return Ok(outcome);
                }
                // BuildingClass::AI calls no FootClass::AI. Every step below returns
                // on a building's class, or on its missing locomotor, except three:
                // the sound steps (which also deliver the frame's sounds so far) and
                // the pending entry and parasite, which read state VERA keeps on
                // every object, and the fire visit, which commits even when it fires
                // nothing. A building without a locomotor takes those three, in
                // their order, and skips the rest (VERA-only, results unchanged).
                // One that is not alive took none: the tail returned on Object+90
                // after the Process, before the first of them.
                if !foot && entity.locomotor.is_none() {
                    if status.is_object_alive() {
                        // Only Units go quiet.
                        foot_edge_sounds(
                            &mut sim.substrate,
                            &sim.interner,
                            &sim.session,
                            &sim.fog,
                            &sim.house_alliances,
                            &mut sim.sound_events,
                            &sim.houses,
                            sim.map.resolved_terrain.as_ref(),
                            &sim.super_weapons,
                            stable_id,
                            false,
                            rules,
                            &mut object_ctx.effects,
                        );
                        sim.foot_pending_entry_and_parasite(
                            stable_id,
                            false,
                            rules,
                            overlay_registry,
                            &mut object_ctx.effects,
                        );
                        // A visit that fires nothing commits no consequences.
                        let receipt = sim.commit_no_fire(rules, &mut object_ctx.effects);
                        outcome.bridge_state_changed |= receipt.bridge_state_changed;
                        outcome.destroyed_structure |= receipt.structure_destroyed;
                    }
                    return Ok(outcome);
                }

                // Ares 3.0 10014BA0 (hook 0x4DA53E) burns a live Foot standing in
                // an active firestorm wall, then heals one in tiberium, right after
                // FootAI's TechnoAI call; the hook then replays 4DA53E..548's
                // Object+90 reload, so a burnt Foot returns here.
                if rules.ares()
                    && !tube_active_at_entry
                    && sim.substrate.entities.get(stable_id).is_some_and(|entity| {
                        matches!(
                            entity.category(),
                            EntityCategory::Unit
                                | EntityCategory::Infantry
                                | EntityCategory::Aircraft
                        )
                    })
                {
                    ares_foot_firestorm(
                        &sim.substrate.occupancy,
                        &sim.substrate.entities,
                        &mut sim.substrate.call_follow_ups,
                        &sim.interner,
                        &sim.map,
                        &sim.ares_firestorm,
                        stable_id,
                        rules,
                        overlay_registry.is_some(),
                    );
                    sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
                    ares_foot_tiberium_heal(
                        &mut sim.substrate.entities,
                        &sim.interner,
                        sim.map.resolved_terrain.as_ref(),
                        sim.map.overlay_grid.as_ref(),
                        sim.session.binary_frame(),
                        stable_id,
                        rules,
                    );
                    if !sim.substrate.entities.is_active(stable_id) {
                        return Ok(outcome);
                    }
                }
                // Foot4DA54E follows the post-TechnoAI Object+90 gate above.
                // An entry-active Tube bypasses FootAI; it must retain the byte.
                // A quiet unit's latch is clear (`world::quiet_units`).
                if !tube_active_at_entry
                    && !quiet(sim)
                    && let Some(entity) = sim.substrate.entities.get_mut_if(stable_id, |entity| {
                        matches!(
                            entity.category(),
                            EntityCategory::Unit
                                | EntityCategory::Infantry
                                | EntityCategory::Aircraft
                        ) && entity.mission_leaf.foot_idle_entry_latch() != 0
                    })
                {
                    entity.mission_leaf.set_foot_idle_entry_latch(0);
                }

                // Foot4DA554..629 runs before movement and before the class's fire
                // suffix. A field created by a later Logic slot cannot hit this Foot
                // retroactively. Complete its receiver/lifecycle callbacks now.
                if !tube_active_at_entry
                    && let Some(receipt) = crate::sim::combat::world_receiver::apply_foot_radiation(
                        sim,
                        rules,
                        stable_id,
                        overlay_registry,
                        &mut object_ctx.effects,
                    )
                {
                    outcome.destroyed_structure |= receipt.structure_destroyed;
                    outcome.bridge_state_changed |= receipt.bridge_state_changed;
                }
                // Foot4DA62F reloads Object+90 after the synchronous receiver.
                if !tube_active_at_entry
                    && sim
                        .substrate
                        .entities
                        .slot_of(stable_id)
                        .is_none_or(|slot| {
                            let status = sim.substrate.entities.status_at(slot);
                            status.is_dying()
                                || (!status.is_object_alive()
                                    && sim.substrate.entities.category_at(slot).is_foot())
                        })
                {
                    return Ok(outcome);
                }

                if !tube_active_at_entry {
                    // Foot4DA63B..670 precedes the high-flight sight block and
                    // Process. Cruise crossing itself has no PerCell promotion.
                    promote_balloon_playfield_membership_before_process(
                        sim.playfield_bounds(),
                        &mut sim.substrate.entities,
                        &sim.interner,
                        sim.map.resolved_terrain.as_ref(),
                        stable_id,
                        rules,
                    );
                    refresh_high_flying_sight_before_process(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        sim.object_placement_scope_depth(),
                        &sim.substrate.occupancy,
                        &mut sim.substrate.entities,
                        &mut sim.substrate.discovery_follow_ups,
                        &sim.interner,
                        &sim.session,
                        &mut sim.fog,
                        &sim.house_alliances,
                        &mut sim.houses,
                        &mut sim.reveal_viewers,
                        &sim.map.path_grid,
                        &sim.map.resolved_terrain,
                        &mut sim.dirty_cells,
                        &mut sim.power_states,
                        &sim.trigger_runtime,
                        stable_id,
                        rules,
                        &mut object_ctx.effects,
                    );
                    dispatch_airborne_cell_tag_event(
                        &sim.substrate.entities,
                        &mut sim.substrate.call_follow_ups,
                        &sim.interner,
                        sim.map.resolved_terrain.as_ref(),
                        &sim.trigger_runtime,
                        sim.session.binary_frame(),
                        stable_id,
                        super::UninitContext::new(rules).with_effects(&mut object_ctx.effects),
                    );
                    // Its raise runs before Process, as natively.
                    sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
                }

                // Foot4DA80C captures +538 before locomotor Process. The sound tail
                // compares this same counter after its canonical cadence owner runs.
                // Only that owner below writes it (`animation::tick_foot_body_frame_counter`),
                // so a quiet unit, which takes neither while it stays quiet
                // (`world::quiet_units`), reads it only once something writes it.
                let mut body_frame_before_process = if quiet(sim) {
                    None
                } else {
                    let Some(counter) = sim
                        .substrate
                        .entities
                        .body_frame_counter(stable_id)
                        .map(|counter| counter.get())
                    else {
                        return Ok(outcome);
                    };
                    Some(counter)
                };

                // In phased mode, non-tube Foots hand off to Phase 2 (parallel
                // movement + parallel body-frame/move-sound). Entry-active tubes
                // finish inline here because they bypass FootClass::AI.
                if matches!(stage, TurnStage::PreMovement { .. }) && !tube_active_at_entry {
                    if let Some(slot) = sim.substrate.entities.focused_slot(stable_id) {
                        outcome.suspended = Some(movement::parallel_pass::MoveCandidate {
                            id: stable_id,
                            slot,
                            entered_quiet,
                            body_frame_before_process,
                        });
                    }
                    return Ok(outcome);
                }

                // An entry-active TubeMovement leaf runs in place of the Foot AI and
                // its Process.
                let phase2_entry_rng = if full_salted && !tube_active_at_entry {
                    full_drew_scenario_rng |= phase1_entry_rng
                        .as_ref()
                        .is_none_or(|entry| !sim.scenario_rng.same_state_as(entry));
                    enter_turn_stream_phase(
                        &mut sim.scenario_rng,
                        sim.turn_streams,
                        stable_id,
                        PHASE_MOVEMENT_RNG_SALT,
                    );
                    full_switched_phase = true;
                    Some(sim.scenario_rng.clone())
                } else {
                    None
                };
                let process = if tube_active_at_entry {
                    outcome.tube_turn = true;
                    let tube = sim.tube_object_turn(
                        stable_id,
                        rules,
                        overlay_registry,
                        &mut object_ctx.effects,
                    )?;
                    LocomotorProcess {
                        movement: tube.movement,
                        bridge_state_changed: tube.bridge_state_changed,
                        per_cell_ran: tube.per_cell_ran,
                        ..LocomotorProcess::default()
                    }
                } else {
                    sim.process_active_locomotor(stable_id, rules, object_ctx)?
                };
                if let Some(before) = phase2_entry_rng {
                    full_drew_scenario_rng |= !sim.scenario_rng.same_state_as(&before);
                }
                outcome.movement.merge(process.movement);
                outcome.bridge_state_changed |= process.bridge_state_changed;
                // `0x004DA87A`: the Process may have converted or removed the owner.
                if process.ended || !sim.substrate.entities.is_active(stable_id) {
                    if full_switched_phase && !full_drew_scenario_rng {
                        enter_turn_stream(&mut sim.scenario_rng, sim.turn_streams, stable_id);
                    }
                    return Ok(outcome);
                }

                // FootClass advances its shared body counter immediately after
                // this object's locomotor Process, against the still-current
                // absolute binary frame, inside the Process admission
                // (`0x004DA81A` bypasses both). The global frame commits only after
                // the complete live-object pass.
                // Read now what the Process left unwritten if it made the unit loud.
                if body_frame_before_process.is_none() && !quiet(sim) {
                    body_frame_before_process = sim
                        .substrate
                        .entities
                        .body_frame_counter(stable_id)
                        .map(|counter| counter.get());
                }
                if process.admitted
                    && foot_body_counter_admitted(tube_active_at_entry)
                    && body_frame_before_process.is_some()
                {
                    let frame = sim.session.binary_frame();
                    let speed_rules =
                        crate::sim::movement::SpeedRules::new(rules, &sim.interner, &sim.houses);
                    let due = sim
                        .substrate
                        .entities
                        .get_in_hot_slot(stable_id)
                        .is_some_and(|(slot, entity)| {
                            if !entity.category().is_foot() {
                                return false;
                            }
                            let Some(object) = sim.interner.object_type(entity.type_ref(), rules)
                            else {
                                return false;
                            };
                            let air_rate = if rules.ares() {
                                object.techno_combat().movement().air_rate()
                            } else {
                                0
                            };
                            // The predicate is pure: it reads this entity, this frame and
                            // this state, and nothing changes between the admission and
                            // the counter it admits. Ask it once and advance on its
                            // answer, so a foot is asked one time per frame.
                            crate::sim::animation::foot_body_frame_due(
                                entity,
                                sim.substrate.entities.status_at(slot),
                                sim.substrate.entities.body_facing_at(slot),
                                sim.substrate.entities.attack_target_at(slot).target().is_some(),
                                speed_rules,
                                crate::sim::animation::FootBodyCadence {
                                    walk_rate: object.walk_rate,
                                    idle_rate: object.idle_rate,
                                },
                                object.hover_attack,
                                object.deploy_to_land,
                                air_rate,
                                sim.map.resolved_terrain.as_ref(),
                                frame,
                            )
                        });
                    // Only a due foot is handed out, so a foot that is not due
                    // stays out of the touch logs as before.
                    if due
                        && let Some(counter) =
                            sim.substrate.entities.body_frame_counter_mut(stable_id)
                    {
                        crate::sim::animation::tick_foot_body_frame_counter(counter, due);
                    }
                }

                // UnitClass::AI (`0x007363A4..0x007363C8`) and InfantryClass::AI
                // (`0x0051BAB8..0x0051BAD9`) return after an entry-active
                // TubeMovement. A tube the Process armed this turn ends nothing:
                // neither AI reads `+0x684` after its FootClass::AI call, so the
                // Foot and class tails run.
                if tube_active_at_entry {
                    return Ok(outcome);
                }

                // Foot4DAA01 MoveSound,4DABC7 sinking and4DACDD crash edges run
                // before Scatter/piggyback/pending-entry/Parasite callbacks. In
                // particular, a later Squid cull cannot run this visit's sound edge.
                if let Some(body_frame_before_process) = body_frame_before_process {
                    Self::tick_move_sound_after_process(
                        &sim.interner,
                        &sim.session,
                        &mut sim.main_rng,
                        &mut sim.substrate,
                        &mut sim.sound_events,
                        &sim.houses,
                        stable_id,
                        body_frame_before_process,
                        rules,
                    );
                }
                entered_quiet
            }
        };
        let phase3_entry_rng = if full_switched_phase {
            enter_turn_stream_phase(
                &mut sim.scenario_rng,
                sim.turn_streams,
                stable_id,
                PHASE_POST_MOVE_RNG_SALT,
            );
            Some(sim.scenario_rng.clone())
        } else {
            None
        };
        let quiet = |sim: &Simulation| entered_quiet && sim.quiet(stable_id);
        'post: {
            sim.foot_edge_sounds(stable_id, quiet(sim), rules, &mut object_ctx.effects);

            // FootClass::AI 0x004DADF5..0x004DAE59: the64-frame idle Scatter.
            foot_idle_scatter(
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                stable_id,
            );
            sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
            // FootClass::AI 0x004DAE5F..0x004DAEC3: the active IPiggyback ends
            // when its Is_Ok_To_End allows.
            try_end_piggyback(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                stable_id,
                rules,
            );
            // Foot4DAECA clears the transient draw lift after piggyback callbacks,
            // before the warp-in/pending-entry predicate and ParasiteAI.
            sim.substrate.entities.clear_ion_blast_lift(stable_id);
            sim.foot_pending_entry_and_parasite(
                stable_id,
                quiet(sim),
                rules,
                overlay_registry,
                &mut object_ctx.effects,
            );

            // Unit73649C follows the complete Foot tail. Its disguise pick must
            // follow Foot's own Scenario draws and precede Unit's firing suffix.
            update_unit_disguise(
                &mut sim.substrate,
                &mut sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                stable_id,
                rules,
            )
            .map_err(|cause| super::FrameAdvanceError {
                tick: sim.session.tick(),
                binary_frame: sim.session.binary_frame(),
                entity_id: stable_id,
                cause,
            })?;

            // FootClass::AI4DA806..4DAEF3 adds no PerCell for a bare coordinate
            // change. Keep sensors/uncloak/Temporal under actual class arrivals;
            // airborne Jumpjet54AEC0 can retain a sensor circle at its old cell.

            // Aircraft414DA8..414DB0 rereads Object+90 after the complete Foot
            // tail. A dead aircraft returns before descent, wake draws and the
            // remaining class suffix, regardless of which callback cleared Alive.
            let category = sim.substrate.entities.category_of(stable_id);
            if category == Some(EntityCategory::Aircraft)
                && !sim.substrate.entities.is_object_alive(stable_id)
            {
                break 'post;
            }
            if sim.tick_ship_sinking(stable_id, rules, overlay_registry, &mut object_ctx.effects) {
                break 'post;
            }
            // Aircraft414ED0..414F42 emits after sinking, before the off-map
            // removal below. Its independent child survives that removal.
            if category == Some(EntityCategory::Aircraft) {
                emit_aircraft_trailer(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    stable_id,
                    rules,
                )
                .map_err(|cause| super::FrameAdvanceError {
                    tick: sim.session.tick(),
                    binary_frame: sim.session.binary_frame(),
                    entity_id: stable_id,
                    cause,
                })?;
            }
            // Infantry51BDE7..51BF80 follows the Foot tail: rate-zero fire
            // cancellation, its second Ready/Commence, Fear, firing51BF59,
            // sequencer51BF6A and locomotion actions51BF7B. Inline FireAt
            // consequences join the dynamic Logic suffix before its next slot.
            let infantry = category == Some(EntityCategory::Infantry);
            if infantry {
                // Installed Ares InfantryClass_Update_Reload10047980 replaces
                // gamemd51BCB2: out of limbo, Reload(+424) before idle Scatter.
                // The shared Techno owner supplies count/clock semantics; the
                // Unit-only MobileFire pause is deliberately not used here.
                if rules.ares()
                    && let Some((entity, _)) = sim
                        .substrate
                        .entities
                        .get_mut_if_with_status(stable_id, |_, status| {
                            status.is_object_alive() && !status.in_limbo()
                        })
                    && let Some(obj) = sim.interner.object_type(entity.type_ref(), rules)
                {
                    entity.reload_techno_ammo(obj, sim.session.binary_frame() as i32, rules.ares());
                }
                //51BCA4..51BDCF follows the entire FootAI, including Process and
                // its tails. A successful Scatter invokes Process a second time
                // synchronously, before the Infantry Ready/Commence/fire suffix.
                scatter_idle_infantry_from_building(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.substrate.slave_managers,
                    &mut sim.substrate.call_follow_ups,
                    &sim.interner,
                    sim.map.resolved_terrain.as_ref(),
                    &sim.ares_firestorm,
                    stable_id,
                    rules,
                )
                .map_err(|cause| super::FrameAdvanceError {
                    tick: sim.session.tick(),
                    binary_frame: sim.session.binary_frame(),
                    entity_id: stable_id,
                    cause,
                })?;
                sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
                let receipt = sim
                    .infantry_action_turn(
                        stable_id,
                        rules,
                        overlay_registry,
                        &mut object_ctx.effects,
                    )
                    .map_err(|cause| super::FrameAdvanceError {
                        tick: sim.session.tick(),
                        binary_frame: sim.session.binary_frame(),
                        entity_id: stable_id,
                        cause,
                    })?;
                outcome.bridge_state_changed |= receipt.bridge_state_changed;
                outcome.destroyed_structure |= receipt.structure_destroyed;
                if !sim.substrate.entities.is_ai_alive(stable_id) {
                    break 'post;
                }
            }
            // AircraftClass::AI after FootClass::AI: past the map's edge the
            // aircraft may be removed (`0x00414F47..0x00414FDE`), ending its AI.
            if category == Some(EntityCategory::Aircraft) {
                if remove_aircraft_off_map(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &*sim.team_script_vm,
                    sim.map.resolved_terrain.as_ref(),
                    stable_id,
                    rules,
                ) {
                    sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
                    break 'post;
                }
                // Aircraft414FDF..415046 follows removal, before its Ready/Commence.
                sim.cleanup_aircraft_dummy_cells(stable_id, rules, &mut object_ctx.effects);
            }
            // UnitClass::AI after FootClass::AI, before its second Ready/Commence.
            // Phobos' 0x00736480 hook runs UpdateKeepTargetOnMove here.
            let action = super::keep_target_on_move::update_keep_target_on_move(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.substrate.occupancy,
                &sim.house_alliances,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                stable_id,
                rules,
            );
            match action {
                super::keep_target_on_move::KeepTargetAction::Keep => {}
                super::keep_target_on_move::KeepTargetAction::ClearLatch => {
                    super::keep_target_on_move::set_keep_target_on_move(
                        &mut sim.substrate.entities,
                        stable_id,
                        false,
                    );
                }
                super::keep_target_on_move::KeepTargetAction::DropTarget => {
                    let _ = sim.assign_target_represented(
                        stable_id,
                        None,
                        rules,
                        &mut object_ctx.effects,
                    );
                    super::keep_target_on_move::set_keep_target_on_move(
                        &mut sim.substrate.entities,
                        stable_id,
                        false,
                    );
                }
                super::keep_target_on_move::KeepTargetAction::QueueAttack => {
                    queue_mission(
                        &mut sim.substrate.entities,
                        stable_id,
                        crate::sim::mission::MissionType::Attack,
                    );
                    super::keep_target_on_move::set_keep_target_on_move(
                        &mut sim.substrate.entities,
                        stable_id,
                        false,
                    );
                }
            }
            crate::sim::miner::miner_system::unit_ai_clear_harvesting(
                &mut sim.substrate,
                stable_id,
            );
            // Unit7365E1 Fire_At_Target then7365E8 Facing_Update precede
            // its second Ready/Commence. FireAt appends into the live Logic walk.
            if !infantry {
                // A quiet unit's fire visit fires nothing and changes nothing
                // (`world::quiet_units`); its commit remains.
                let receipt = if quiet(sim) {
                    sim.commit_no_fire(rules, &mut object_ctx.effects)
                } else {
                    sim.commit_fire_visit(
                        crate::sim::combat::world_fire::FireVisit::UnitTarget(stable_id),
                        rules,
                        overlay_registry,
                        &mut object_ctx.effects,
                    )
                };
                outcome.bridge_state_changed |= receipt.bridge_state_changed;
                outcome.destroyed_structure |= receipt.structure_destroyed;
                // Unit73666B..736685: a visceroid's UpdateVisceroid737180.
                unit_update_visceroid(
                    sim.playfield_bounds(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.slave_managers,
                    &mut sim.substrate.call_follow_ups,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.object_placement_scope,
                    &mut sim.scenario_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &*sim.team_script_vm,
                    &sim.houses,
                    &sim.map,
                    &sim.ares_firestorm,
                    stable_id,
                    rules,
                );
                sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
                // Firestorm 2.0 follows it with the Limpet Drone's Stage wrap.
                wrap_drone_stage(&mut sim.substrate.entities, &sim.interner, stable_id, rules);
                // UnitAI736689 Reload+424 follows FireAtTarget/Facing and
                // precedes the second Ready/Commence. Aircraft/Infantry have
                // no corresponding ordinary Reload dispatch here. The native
                // post-Foot alive gate precedes firing; no second gate is added.
                let now = sim.session.binary_frame() as i32;
                if let Some(entity) = sim.substrate.entities.get_mut_if(stable_id, |entity| {
                    entity.category() == EntityCategory::Unit
                        && sim
                            .interner
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|obj| entity.reload_unit_ammo_writes(obj, now))
                }) && let Some(obj) = sim.interner.object_type(entity.type_ref(), rules)
                {
                    entity
                        .reload_unit_ammo(obj, sim.session.binary_frame() as i32, rules.ares())
                        .map_err(|cause| super::FrameAdvanceError {
                            tick: sim.session.tick(),
                            binary_frame: sim.session.binary_frame(),
                            entity_id: stable_id,
                            cause,
                        })?;
                }
                object_ai_post_movement_promote_one(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    stable_id,
                    rules,
                );
                // Unit73671F..736817 follows that Commence (the CTF flag block
                // between them is unreachable).
                unit_ai_seek_repair(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.house_alliances,
                    &mut sim.lifecycle_test_events,
                    &sim.houses,
                    &sim.map,
                    &sim.ares_tunnels,
                    &sim.ext_modules,
                    stable_id,
                    rules,
                );
                sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
                // Unit73681D..73697B, the last block of UnitClass::AI.
                crate::sim::miner::miner_system::unit_ai_nudge_off_refinery_pad(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.house_alliances,
                    &mut sim.lifecycle_test_events,
                    &sim.houses,
                    &sim.map,
                    &sim.ares_tunnels,
                    stable_id,
                    rules,
                );
                sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
            }
            if category == Some(EntityCategory::Aircraft) {
                aircraft_crash_smoke(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.houses,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    stable_id,
                    rules,
                );
                // Aircraft415136..415184, the last block of AircraftClass::AI.
                carryall_carry_cargo(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.session,
                    &sim.fog,
                    &mut sim.lifecycle_test_events,
                    &mut sim.houses,
                    &mut sim.map.zone_grid,
                    &mut sim.map.path_grid,
                    &sim.map.structure_navigation_cells,
                    &mut sim.map.resolved_terrain,
                    &mut sim.map.overlay_grid,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    stable_id,
                    rules,
                    overlay_registry,
                );
            }
        }
        if let Some(before) = phase3_entry_rng {
            full_drew_scenario_rng |= !sim.scenario_rng.same_state_as(&before);
            if !full_drew_scenario_rng {
                enter_turn_stream(&mut sim.scenario_rng, sim.turn_streams, stable_id);
            }
        }
        Ok(outcome)
    }
}

/// Whether a Unit or Infantry entity has no rare/attachment state (pending
/// entry, disguise, crashing, active Phobos attach effects, parasite eater, or
/// sinking) that would make Phase 3 safe-target reuse unsafe.
#[inline]
pub(crate) fn phase3_entity_eligible_for_safe_target(
    entity: &crate::sim::game_entity::GameEntity,
) -> bool {
    !(entity.pending_entry().is_some()
        || entity
            .seldom
            .disguise
            .as_ref()
            .is_some_and(|d| d.is_disguised() || d.type_id().is_some() || d.house().is_some())
        || entity.crash.is_crashing()
        || !entity.phobos_attach_effects().is_empty()
        || (entity.has_attachments()
            && (entity.parasite().eater().is_some() || entity.sinking().is_active())))
}
