//! `FlyLocomotionClass::Process @ 0x004CCB40`, the Fly locomotor's frame for
//! the object it flies, with the functions only it calls:
//! UpdateFlightMotion (`0x004CD600`), Horizontal_Step (`0x004CEFB0`) and the
//! playfield latch (`0x004CD510`). The vertical step, the target speed and
//! its ramp keep their owners (`movement::fly_height`,
//! `movement::air_movement`), as do the phase transitions
//! (`Simulation::complete_fly_phase`) and the dead fall
//! ([`fly_crash_fall`]).
//!
//! Evidence: tools/spatial_oracle/fly_process.py runs Process frame by frame
//! for 25 living aircraft (cruise, turns, slowdown and landing at a ground
//! cell, armed circling, strafe, the release latch, HunterSeeker, FlyBy,
//! Guard to Move, Commence, the flight level's restore and selection, the
//! climb, the landing drift, IsDropship, a dock in radio contact, the attack
//! cell of a dock out of contact, the AirportBound refusal);
//! `fly_process_tests` replays every frame through [`Simulation::fly_process`].
//! tools/spatial_oracle/fly_map_edge.py runs the map-edge admission, which
//! [`fly_map_edge`] replays; aircraft_crash.py the dead fall.
//!
//! The spin step (`0x004CE5A0`, [`Simulation::fly_spin_step`]) turns a Fly
//! that Power_Off (`0x004CFD20`, [`crate::sim::world::fly_orders::fly_power_off`]) set spinning.
//! Stock play powers off no aircraft: EMPulseClass's constructor
//! (`0x004C52B0`) has no caller or pointer in the executable (rulesmd's
//! `[EMPuls]` says it is disabled in code). Ares EMP's Deactivate powers
//! off one at height 0.
//!
//! Horizontal_Step ends by deselecting another house's object over the
//! player's shroud ([`Simulation::deselect_over_player_shroud`]).

use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::air_movement::{self, AirMovementTickStats};
use crate::sim::movement::fly_height::{ARRIVAL_STOP, ARRIVAL_THREE_QUARTERS};
// The cell of a coordinate as `0x0041BEA0` (vt+0x1B8) and the Fly's cell
// tests form it.
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::aircraft::aircraft_may_leave_map;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::hunter_seeker::ares_hunter_seeker_detonate;
use crate::sim::hunter_seeker::ares_hunter_seeker_height;
use crate::sim::hunter_seeker::ares_hunter_seeker_update_target;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::movement::coord_cell;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::ground_pose;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::aircraft_move::aircraft_find_attack_cell;
use crate::sim::world::crash::fly_crash_fall;
use crate::sim::world::fly_landing::fly_building_at;
use crate::sim::world::fly_orders::begin_fly_landing;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::fuel::FlightStep;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::planning::PlanningState;
use crate::sim::world::shroud_refresh::deselect_over_player_shroud;
use crate::sim::world::sim_map_services::map_rect;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::sim::world::world_orders::house_is_human_player;
use crate::sim::world::world_spawn::is_evacuation_civilian;
use crate::util::native_x87::NativeF64Bits;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "fly_process_tests.rs"]
mod tests;

/// `CoordStruct` empty (`0x008B3C78`), Fly's "no destination".
const NULL_COORD: DriveCoord = DriveCoord { x: 0, y: 0, z: 0 };

/// Horizontal_Step's Secondary turns to land or to the Target within this
/// distance (`0x004CF29A`).
const ARRIVAL_FACING_DISTANCE: i32 = 0x100;

/// A strafer this close to its destination (`0x004CF20F`) keeps its heading
/// unless it is within this angle of the destination's (`0x004CF21A`).
const STRAFE_HOLD_DISTANCE: i32 = 0x300;
const STRAFE_HOLD_ANGLE: i32 = 0x2000;

/// The landing drift's step toward the destination cell's centre
/// (`0x007E3568`, 5.0).
const LANDING_DRIFT_STEP: i32 = 5;

/// `Unsorted::AdjacentCoord @ 0x0089F6D8`: the eight adjacent-cell offsets in
/// leptons, indexed by an eight-way facing (`[0]` north, `[2]` east). Phobos'
/// rear approach reads them (`Ext/Aircraft/Hooks.cpp:631-643`).
const ADJACENT_COORD: [[i32; 2]; 8] = [
    [0, -256],
    [181, -181],
    [256, 0],
    [181, 181],
    [0, 256],
    [-181, 181],
    [-256, 0],
    [-181, -181],
];

/// Phobos `FlyLocomotionClass_StateUpdate_SpecialLanding`'s destination
/// offset (`Ext/Aircraft/Hooks.cpp:600-646`): the last arc approaches a point
/// shifted sideways from the pad, scaled by the turning radius and the
/// aircraft's horizontal distance.
fn rear_approach_destination(
    destination: DriveCoord,
    owner: DriveCoord,
    landing_dir: u16,
    slowdown_distance: i32,
    speed: i32,
    rot_per_frame: i16,
) -> DriveCoord {
    let rot = f64::from(rot_per_frame) * std::f64::consts::TAU / 65536.0;
    let turning_radius = if rot.abs() > 1e-10 {
        f64::from(speed) / rot.abs()
    } else {
        0.0
    };
    // `diameter = 2 * radius`.
    let cells = (slowdown_distance / 256).max(turning_radius as i32 / 128);
    let current = crate::util::direction_tables::facing16_between(
        [owner.x, owner.y],
        [destination.x, destination.y],
    );
    let difference = current.wrapping_sub(landing_dir) as i16;
    // `landingDir.GetFacing<8>(4)` (`DirStruct::GetValue<3>(4)`).
    let landing_face = (((landing_dir >> 12) + 1) >> 1).wrapping_add(4) & 7;
    let adjacent = |face: u16| ADJACENT_COORD[usize::from(face & 7)];
    let offset = if i32::from(difference).abs() >= 12288 {
        let side = if difference > 0 {
            landing_face + 2
        } else {
            landing_face + 6
        };
        let [ax, ay] = adjacent(landing_face);
        let [bx, by] = adjacent(side);
        [(ax + bx) * cells, (ay + by) * cells]
    } else {
        let step = if landing_face & 1 != 0 { 724 } else { 512 };
        let horizontal = crate::sim::cell_kernel::native_xy_distance(
            owner.x.wrapping_sub(destination.x),
            owner.y.wrapping_sub(destination.y),
        );
        let scale = cells.min(horizontal / step);
        let [ax, ay] = adjacent(landing_face);
        [ax * scale, ay * scale]
    };
    DriveCoord {
        x: destination.x.wrapping_add(offset[0]),
        y: destination.y.wrapping_add(offset[1]),
        z: destination.z,
    }
}

/// The map-edge push back toward the map (`0x004CDB8F`) and the scatter's
/// radius (`0x004CDC99`).
const MAP_EDGE_PUSH: i32 = 0x80;
const MAP_EDGE_SCATTER: i32 = 0x40;

/// What the map-edge admission reads of the map.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FlyMapEdge {
    /// `MapClass+0xF4`, `+0xF8`: the `Size=` diamond `In_Bounds` tests.
    width: i32,
    height: i32,
    /// The LocalSize `0x00565660` measures from.
    bounds: crate::sim::cell_rect::PlayfieldBounds,
    /// `MapClass+0x12C`, MapRect's width: `Resize @ 0x00565C10` writes
    /// `Size.W + Size.H - 1`.
    span: i32,
}

/// The map-edge admission of Fly's paid step (`0x004CDB4C..0x004CDD07`): a
/// candidate whose cell is in the `Size=` diamond (`MapClass::In_Bounds @
/// 0x00568300`) is placed. Outside it, it is placed as it is when the owner
/// may not leave the map (vt+0x4DC, `may_leave`; native asks it only here,
/// VERA's answer has no side effects) or is a FlyBy Aircraft (AircraftType `+0xE0B`). Otherwise its X moves 0x80 toward
/// the map's middle column (the cell's LocalSize X, `0x00565660`, against
/// half of `MapClass+0x12C`) and that is placed when in the diamond; else a
/// scatter of 0x40 (`0x0049F420`, one Scenario draw) is placed when in the
/// diamond, and nothing when not. Answers the last candidate and whether
/// SetLocation takes it.
pub(crate) fn fly_map_edge(
    candidate: DriveCoord,
    edge: &FlyMapEdge,
    may_leave: bool,
    fly_by_aircraft: bool,
    rng: &mut SimRng,
) -> (DriveCoord, bool) {
    let in_bounds = |coord: DriveCoord| {
        crate::map::playfield::size_diamond_contains(edge.width, edge.height, coord_cell(coord))
    };
    if in_bounds(candidate) || !may_leave || fly_by_aircraft {
        return (candidate, true);
    }
    let (local_x, _) =
        crate::map::playfield::cell_to_local_packed(edge.bounds, coord_cell(candidate));
    let pushed = DriveCoord {
        x: if i32::from(local_x) >= edge.span / 2 {
            candidate.x.wrapping_sub(MAP_EDGE_PUSH)
        } else {
            candidate.x.wrapping_add(MAP_EDGE_PUSH)
        },
        ..candidate
    };
    if in_bounds(pushed) {
        return (pushed, true);
    }
    let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
        crate::map::cell_index::CellGrid::for_map_size(edge.width, edge.height),
        rng,
        pushed.x,
        pushed.y,
        MAP_EDGE_SCATTER,
        crate::sim::combat::inviso_scatter::RandomDirectionSnap::Preserve,
    );
    let scattered = DriveCoord { x, y, ..pushed };
    (scattered, in_bounds(scattered))
}

/// The type's FlightLevel of live object `id`
/// ([`air_movement::type_flight_level`]).
fn fly_type_flight_level(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let entity = entities.get(id).expect("Fly owner");
    air_movement::type_flight_level(entity, Some((rules, interner)))
}

impl Simulation {
    /// One Process visit of a Fly object on the map:
    /// - the type's FlightLevel restored (`0x004CCB47..0x004CCB81`,
    ///   `FlyRuntime::restore_flight_level`);
    /// - the queued mission commenced when ready, unless it lands or takes
    ///   off (`0x004CCB84..0x004CCBAD`: vt+0x200, vt+0x1EC);
    /// - the spin step (`0x004CCBB8`, [`Self::fly_spin_step`]);
    /// - UpdateFlightMotion ([`fly_update_flight_motion`]), whose dead
    ///   fall may end in the impact the object turn commits;
    /// - nothing more unpowered or no longer alive (`0x004CCBC4..0x004CCBE6`);
    /// - Horizontal_Step toward the destination while it lives, holds a
    ///   destination, neither lands nor takes off and is above the ground
    ///   (`0x004CCBE9..0x004CCC49`);
    /// - the phase transitions while it lives (`0x004CD2A0`,
    ///   [`Self::complete_fly_phase`]);
    /// - the playfield latch ([`fly_playfield_latch`]).
    ///
    /// Native answers Is_Moving; no caller reads it.
    pub(super) fn fly_process(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> AirMovementTickStats {
        let mut stats = AirMovementTickStats::default();
        let flight_level =
            fly_type_flight_level(&self.substrate.entities, &self.interner, id, rules);
        let Some((entity, hot)) = self.substrate.entities.hot_slot_mut(id) else {
            return stats;
        };
        entity.ensure_fly_secondary_facing(hot.body_facing());
        let living = hot.is_alive();
        let Some(state) = entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.fly_runtime_mut())
        else {
            return stats;
        };
        state.restore_flight_level(flight_level);
        let in_phase = state.has_phase_callback();
        // Ares 3.0 FlyLocomotionClass_ILocomotion_Process_HunterSeeker
        // (1004D7A0, hook 0x4CCB84) runs first; a reacquired hunter stops
        // landing.
        let in_phase = if rules.ares() && self.ares_hunter_seeker_process(id, rules, frame_effects)
        {
            self.substrate
                .entities
                .get(id)
                .and_then(|entity| entity.locomotor.as_ref())
                .and_then(|locomotor| locomotor.fly_runtime())
                .is_some_and(|state| state.has_phase_callback())
        } else {
            in_phase
        };
        if living
            && !in_phase
            && mission_ready_to_commence(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.miners,
                &self.interner,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                id,
                rules,
            )
        {
            let _ = self
                .substrate
                .mission_commence_exact(id, self.session.binary_frame());
        }
        fly_spin_step(
            &mut self.substrate.entities,
            self.session.binary_frame(),
            id,
        );
        let flight = if self.ext_modules.is_empty() {
            FlightStep::default()
        } else {
            super::fuel::flight_controls(
                &mut self.substrate.entities,
                &self.interner,
                &mut self.ext_modules,
                &mut self.trigger_runtime,
                &self.session,
                &self.houses,
                &*self.team_script_vm,
                self.map.resolved_terrain.as_ref(),
                &self.terrain_objects,
                id,
                rules,
                flight_level,
            )
            .unwrap_or_default()
        };
        if fly_update_flight_motion(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &mut self.lifecycle_test_events,
            &*self.team_script_vm,
            &mut self.houses,
            &mut self.map,
            &mut self.power_states,
            &mut self.planning,
            &self.trigger_runtime,
            id,
            rules,
            registry,
            frame_effects,
            flight,
        ) {
            stats.impact = true;
            return stats;
        }
        // A landing's idle entry, then the rest of the step.
        self.apply_call_follow_ups(rules, frame_effects);
        let Some((entity, core)) = self.substrate.entities.get_with_core(id) else {
            return stats;
        };
        let status = core.status();
        let Some(state) = entity
            .locomotor
            .as_ref()
            .filter(|locomotor| locomotor.is_powered())
            .and_then(|locomotor| locomotor.fly_runtime())
        else {
            return stats;
        };
        if !status.is_object_alive() {
            return stats;
        }
        let destination = state.destination();
        if core.is_alive()
            && destination != NULL_COORD
            && !state.has_phase_callback()
            && air_movement::current_fly_height(
                entity,
                status.on_bridge(),
                self.map.resolved_terrain.as_ref(),
            ) > 0
        {
            fly_horizontal_step(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &mut self.substrate.entities,
                &self.substrate.spawn_managers,
                &self.substrate.miners,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &self.fog,
                &mut self.lifecycle_outputs,
                &*self.team_script_vm,
                &self.houses,
                &self.map,
                &mut self.planning,
                id,
                destination,
                true,
                rules,
                flight.course,
            );
            // A Hunter Seeker's detonation lands before its Health is read.
            self.apply_call_follow_ups(rules, frame_effects);
        }
        if self.substrate.entities.is_alive(id) {
            self.complete_fly_phase(id, rules, registry, frame_effects);
        }
        fly_playfield_latch(
            self.playfield_bounds(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            self.map.resolved_terrain.as_ref(),
            id,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        stats
    }
}

/// The spin step (`0x004CE5A0`): a spinning Fly whose owner's Health is
/// above 0 turns, while unpowered (Is_Powered `0x004CFD90`, the base
/// flag), the owner's PrimaryFacing by SpinRate (FacingClass Current
/// `0x004C93D0`, Set_Current `0x004C9300`), or stops spinning once power
/// is back ([`FlyRuntime::spin_step`]). The ActivateVeins that ends the
/// spin (`0x00486920` on the owner's cell) acts only on the veins overlay
/// (index 0x7E) that retail maps never place: dormant, not run.
///
/// [`FlyRuntime::spin_step`]: crate::sim::movement::fly_height::FlyRuntime::spin_step
fn fly_spin_step(entities: &mut EntityStore, binary_frame: u32, id: u64) {
    let frame = binary_frame;
    if !entities.is_alive(id) {
        return;
    }
    let Some((entity, body_facing)) = entities.get_mut_with_body_facing(id) else {
        return;
    };
    let Some(turn) = entity.locomotor.as_mut().and_then(|locomotor| {
        let powered = locomotor.is_powered();
        locomotor
            .fly_runtime_mut()
            .and_then(|state| state.spin_step(powered))
    }) else {
        return;
    };
    let current = body_facing.current(frame);
    body_facing.snap(current.wrapping_add(turn), frame);
}

/// A stationary airborne Fly's turn frame: no flight step, a destination far
/// enough that `Horizontal_Step` only turns both facings, no active phase
/// callback, and a flight level already at the type's FlightLevel. The
/// optional spin stop and playfield registration are committed too. Every
/// other frame stays on the serial wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FlyCruiseStepPlan {
    pub(crate) facing: u16,
    pub(crate) clear_spin: bool,
    pub(crate) enter_playfield: bool,
}

pub(crate) fn plan_fly_cruise_step(
    view: &crate::sim::movement::parallel_pass::ParallelMoveView<'_>,
    id: u64,
    slot: crate::sim::entity_store::EntitySlot,
    entity: &crate::sim::game_entity::GameEntity,
    status: &crate::sim::entity_store::HotStatus,
    loco: &crate::sim::movement::locomotor::LocomotorState,
) -> Option<FlyCruiseStepPlan> {
    if !loco.is_powered() {
        return None;
    }
    let state = loco.fly_runtime()?;
    let entry = view.entry;
    let rules = entry.rules;
    let entities = entry.entities;
    if entity.category() != EntityCategory::Aircraft
        || entity.barrel_facing.is_none()
        || !status.is_object_alive()
        || entities.core_at(slot).health().current() <= 0
        || state.has_phase_callback()
        || state.moving()
        || entity.flight_attitude().blocks_landing()
    {
        return None;
    }
    let object = entry.interner.object_type(entity.type_ref(), rules)?;
    let extended = object.extended_aircraft_missions(rules.general.extended_aircraft_missions);
    if object.fly_by
        || object.is_dropship
        || object.hunter_seeker
        || object.extended_aircraft_rear_approach(extended)
        || object.extended_aircraft_early_descend(extended)
    {
        return None;
    }
    let mission = entities.mission_at(slot);
    let effective = mission.effective();
    if effective == MissionId::from_known(MissionType::Enter) {
        return None;
    }
    let destination = state.destination();
    if destination == NULL_COORD {
        return None;
    }
    if air_movement::current_fly_height(entity, status.on_bridge(), entry.terrain) <= 0 {
        return None;
    }
    if fly_building_at(entry.occupancy, entry.terrain, destination).is_some() {
        return None;
    }
    let owner = ground_pose::object_location(entity, status.on_bridge(), entry.terrain);
    let distance = crate::sim::cell_kernel::native_xy_distance(
        owner.x.wrapping_sub(destination.x),
        owner.y.wrapping_sub(destination.y),
    );
    let queued = mission.queued();
    let action_latch = entity
        .mission_leaf
        .as_aircraft()
        .map(|leaf| leaf.action_latch())
        .unwrap_or(0);
    // Beyond SlowdownDistance's three-quarter arrival gate and the strafing
    // hold band: both facings aim at the destination and slow_for_arrival
    // leaves the target speed alone.
    if distance <= ARRIVAL_THREE_QUARTERS
        || entities.attack_target_of(id).is_some()
        || action_latch != 0
    {
        return None;
    }
    let flight_level = fly_type_flight_level(entities, entry.interner, id, rules);
    if state.restore_flight_level_changes(flight_level) || state.flight_level() != flight_level {
        return None;
    }
    // complete_fly_phase forces a non-Landable Aircraft to cruise mode at its
    // type FlightLevel; pure frames skip that phase, so accept only states the
    // force pass would leave unchanged.
    if !object.landable && (!state.cruise_mode() || state.landing() || state.taking_off()) {
        return None;
    }
    let cell = coord_cell(owner);
    if cell != entity.air_tracker_cell() && state.is_moving_now() {
        return None;
    }
    // A ready latch alone is harmless (landed aircraft carry one at spawn);
    // only a queued mission or firing latch would make the serial frame commit
    // a mission instead of just turning.
    if mission_ready_to_commence(
        entry.occupancy,
        entities,
        view.miners,
        entry.interner,
        entry.houses,
        entry.terrain,
        entry.session.binary_frame(),
        id,
        rules,
    ) && (queued != MissionId::NONE || action_latch != 0)
    {
        return None;
    }
    if effective == MissionId::from_known(MissionType::Guard)
        && entities.is_alive(id)
        && entity.navigation.nav_com().is_some()
        && queued == MissionId::NONE
        && !state.airport_bound()
    {
        return None;
    }
    if entities.is_selected(id) {
        return None;
    }
    let mut enter_playfield = false;
    if let Some(bounds) = entry.playfield_bounds {
        if crate::sim::cell_rect::cell_is_in_playfield_leptons(
            (owner.x, owner.y, owner.z),
            Some(bounds),
            entry.terrain,
        ) {
            enter_playfield = !status.in_playfield();
        } else if effective == MissionId::from_known(MissionType::Retreat) {
            return None;
        }
    }
    Some(FlyCruiseStepPlan {
        facing: crate::util::direction_tables::facing16_between(
            [owner.x, owner.y],
            [destination.x, destination.y],
        ),
        clear_spin: state.spin().is_some(),
        enter_playfield,
    })
}

/// `0x004CD600`, the flight itself:
/// - the AircraftTracker follows a cell change while the current speed is
///   not zero (`0x004CD60E..0x004CD65F`: vt+0x1B8 against `+0x560`,
///   Is_Moving_Now, `0x004138C0`);
/// - Enter drops cruise mode (`0x004CD664..0x004CD67B`);
/// - a dead Fly above the ground falls ([`fly_crash_fall`]); its impact
///   returns true;
/// - a living one guarding with a NavCom and nothing queued, not
///   AirportBound (Fly `+0x18`), queues Move (`0x004CD9C8..0x004CDA02`);
/// - past Is_Moving (`0x004CDA08`, `0x004CCA90`) the step
///   ([`fly_flight_step`]).
fn fly_update_flight_motion(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    map: &mut WorldMap,
    power_states: &mut PowerStates,
    planning: &mut crate::sim::world::PlanningState,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    flight: FlightStep,
) -> bool {
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return false;
    };
    let cell = coord_cell(ground_pose::object_location(
        entity,
        status.on_bridge(),
        map.resolved_terrain.as_ref(),
    ));
    let moving_now = entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.fly_runtime())
        .is_some_and(crate::sim::movement::fly_height::FlyRuntime::is_moving_now);
    if cell != entity.air_tracker_cell() && moving_now {
        crate::sim::world::Simulation::aircraft_tracker_update_cell(session, substrate, id, cell);
    }
    let (entity, mission) = substrate.entities.get_mut_with_mission(id).unwrap();
    let mission = mission.effective();
    if let Some(state) = entity
        .locomotor
        .as_mut()
        .and_then(|locomotor| locomotor.fly_runtime_mut())
    {
        state.prepare_process(mission);
    }
    if fly_crash_fall(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        session,
        object_placement_scope,
        fog,
        lifecycle_test_events,
        houses,
        map,
        power_states,
        triggers,
        id,
        rules,
        frame_effects,
    ) {
        return true;
    }
    // Ares 3.0 FlyLocomotionClass_sub_4CD600_HunterSeeker_UpdateTarget
    // (1004DA90, hook 0x4CD9C8).
    if rules.ares() {
        ares_hunter_seeker_update_target(
            &mut substrate.entities,
            &substrate.voxel_anims,
            interner,
            terrain_objects,
            map.resolved_terrain.as_ref(),
            &map.shared_cell_dummy,
            session.binary_frame(),
            id,
            rules,
        );
    }
    substrate.fly_guard_to_move(id);
    let Some(entity) = substrate.entities.get(id) else {
        return false;
    };
    if crate::sim::movement::motion_query::is_moving(entity) != Some(true) {
        return false;
    }
    fly_flight_step(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        session,
        object_placement_scope,
        rng,
        fog,
        lifecycle_test_events,
        teams,
        houses,
        map,
        power_states,
        planning,
        triggers,
        id,
        rules,
        registry,
        flight,
    );
    // A landing's idle entry and the rest of the step wait for `fly_process`.
    false
}

/// UpdateFlightMotion past its Is_Moving gate (`0x004CDA16..0x004CE4A2`),
/// between the owner's Mark(UP) (`0x004CDA36`) and Mark(DOWN)
/// (`0x004CE49C`):
/// - the paid step: the type's Speed times the current speed along
///   Primary.Current from the Location (`0x004CDA3C..0x004CDB47`,
///   interface `+0x84` = `0x004CFE20`), through the map-edge admission
///   ([`fly_map_edge`]) to `FootClass::SetLocation` (vt+0x1B4);
/// - the distance to the destination from the placed Location
///   (`0x004CDD75..0x004CDDD3`);
/// - the height step (`FlyRuntime::step_height`) and, after a descent,
///   the landing drift ([`Simulation::fly_landing_drift`]);
/// - the target speed (`FlyRuntime::write_target_speed`), the
///   IsDropship approach attitude (`0x004CE2E5..0x004CE3BA`), the landing
///   trigger ([`fly_landing_trigger`]) and the speed ramp
///   (`0x004CE441..0x004CE495`) with Mark(DOWN)
///   ([`fly_flight_step_tail`]). A landing that left its idle entry
///   for the caller leaves the tail after it
///   ([`CallFollowUp::FlyStepTail`]): the idle entry may crash the
///   aircraft, which skips the ramp.
///
/// [`CallFollowUp::FlyStepTail`]: super::CallFollowUp::FlyStepTail
fn fly_flight_step(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    map: &mut WorldMap,
    power_states: &mut PowerStates,
    planning: &mut PlanningState,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    flight: FlightStep,
) {
    let frame = session.binary_frame();
    foot_mark_remove(
        playfield_bounds,
        &mut *substrate,
        interner,
        &mut *lifecycle_test_events,
        &mut map.zone_grid,
        &mut map.path_grid,
        &map.structure_navigation_cells,
        &mut map.resolved_terrain,
        &mut map.overlay_grid,
        id,
        rules,
        registry,
    );
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    let object = interner.object_type(entity.type_ref(), rules);
    let dropship = object.is_some_and(|object| object.is_dropship);
    let location =
        ground_pose::object_location(entity, status.on_bridge(), map.resolved_terrain.as_ref());
    let speed = air_movement::current_fly_speed(
        object.map_or(0, |object| {
            crate::util::fixed_math::ra2_speed_to_leptons_per_frame(object.speed)
        }),
        entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.fly_runtime())
            .map_or(NativeF64Bits::POSITIVE_ZERO, |state| state.current_speed()),
    );
    // VERA: a Wasm module `SpeedMultiplier` scales the paid speed
    // (`ext_modules::modifiers`); none leaves the native value.
    let speed = entity.module_scaled_speed(speed);
    let mut candidate = location;
    if speed > 0 {
        let [x, y] = crate::util::native_trig::facing_step_world_xy(
            [location.x, location.y],
            substrate
                .entities
                .body_facing_current(id, frame)
                .unwrap_or(0),
            speed,
        );
        candidate = DriveCoord { x, y, ..location };
    }
    if let Some(coord) = fly_map_edge_admission(
        playfield_bounds,
        playfield_size_height,
        &substrate.entities,
        terrain_objects,
        session,
        &mut *rng,
        teams,
        map.resolved_terrain.as_ref(),
        id,
        candidate,
        object,
    ) {
        ground_pose::foot_set_location(&mut substrate.entities, id, coord, rules, interner);
    }
    let terrain = map.resolved_terrain.as_ref();
    let (entity, mut hot) = substrate.entities.hot_slot_mut(id).unwrap();
    let placed = ground_pose::object_location(entity, hot.status().on_bridge(), terrain);
    let destination = entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.fly_runtime())
        .map_or(NULL_COORD, |state| state.destination());
    let distance = crate::sim::cell_kernel::native_xy_distance(
        destination.x.wrapping_sub(placed.x),
        destination.y.wrapping_sub(placed.y),
    );
    let entity_health = hot.health();
    let height = air_movement::update_fly_height(
        entity,
        hot.status_mut(),
        entity_health,
        terrain,
        Some((rules, interner)),
        flight.climb,
    );
    if height.descended() {
        crate::sim::world::Simulation::fly_landing_drift(
            interner,
            &mut *substrate,
            &map.resolved_terrain,
            id,
            rules,
        );
    }
    let terrain = map.resolved_terrain.as_ref();
    let rules_context = Some((rules, interner));
    let has_target = substrate.entities.attack_target_of(id).is_some();
    let (entity, hot) = substrate.entities.hot_slot_mut(id).unwrap();
    let facts = air_movement::fly_speed_facts(
        entity,
        hot.health(),
        hot.status().on_bridge(),
        has_target,
        distance,
        terrain,
        rules_context,
    );
    if let Some(state) = entity
        .locomotor
        .as_mut()
        .and_then(|locomotor| locomotor.fly_runtime_mut())
    {
        // Bank and pitch affect the course and altitude only. The normal
        // flight rules own cruise speed, acceleration and landing.
        state.write_target_speed(&facts);
    }
    if let Some(object) = object.filter(|_| dropship)
        && hot.is_alive()
        && entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.fly_runtime())
            .is_some_and(|state| state.current_speed_is_positive() && !state.taking_off())
        // The pitch changes only inside the slowdown distance.
        && distance < object.slowdown_distance
    {
        entity.flight_attitude_mut().approach(
            distance,
            object.slowdown_distance,
            object.pitch_angle,
        );
    }
    if fly_landing_trigger(
        &substrate.entities,
        interner,
        map.resolved_terrain.as_ref(),
        id,
        rules,
    ) && begin_fly_landing(
        &substrate.occupancy,
        &mut substrate.entities,
        &substrate.miners,
        &mut substrate.call_follow_ups,
        interner,
        session,
        &*houses,
        &*map,
        planning,
        id,
        rules,
    ) {
        substrate
            .call_follow_ups
            .push(super::CallFollowUp::FlyStepTail {
                id,
                registry: registry.is_some(),
            });
        return;
    }
    fly_flight_step_tail(
        playfield_bounds,
        substrate,
        interner,
        session,
        object_placement_scope,
        fog,
        lifecycle_test_events,
        houses,
        map,
        power_states,
        triggers,
        id,
        rules,
        registry,
    );
}

/// The end of UpdateFlightMotion's step: the speed ramp
/// (`0x004CE441..0x004CE495`) while Health is above 0, then Mark(DOWN)
/// (`0x004CE49C`) unless the object died or is in Limbo.
pub(super) fn fly_flight_step_tail(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    map: &mut WorldMap,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    if substrate.entities.is_alive(id)
        && let Some(entity) = substrate.entities.get_mut(id)
        && let Some(state) = entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.fly_runtime_mut())
    {
        state.ramp_speed();
    }
    // Mark refuses an object in Limbo (`0x005F5854`).
    if substrate
        .entities
        .status(id)
        .is_some_and(|status| status.is_object_alive() && !status.in_limbo())
    {
        foot_mark_put(
            playfield_bounds,
            object_placement_scope.depth(),
            &mut *substrate,
            interner,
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
            rules,
            registry,
        );
    }
}

/// [`fly_map_edge`] for the owner: its map (`MapClass+0x12C` is
/// [`map_rect`]'s width), vt+0x4DC ([`aircraft_may_leave_map`]),
/// its FlyBy type and the Scenario RNG; the coordinate SetLocation takes.
/// Without MapClass authority (headless fixtures) the candidate is placed
/// as it is.
///
/// RESIDUAL: a Fly owner that is not an Aircraft asks its own vt+0x4DC;
/// VERA reads it as false (no retail type has one).
fn fly_map_edge_admission(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    teams: &dyn TeamRoster,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    candidate: DriveCoord,
    object: Option<&ObjectType>,
) -> Option<DriveCoord> {
    let (Some((width, height)), Some(bounds), Some([_, _, span, _])) = (
        map_size_diamond(playfield_bounds, playfield_size_height),
        playfield_bounds,
        map_rect(playfield_bounds, playfield_size_height),
    ) else {
        return Some(candidate);
    };
    let aircraft = entities
        .get(id)
        .is_some_and(|entity| entity.category() == EntityCategory::Aircraft);
    let edge = FlyMapEdge {
        width,
        height,
        bounds,
        span,
    };
    let may_leave = aircraft
        && aircraft_may_leave_map(
            playfield_bounds,
            entities,
            terrain_objects,
            session,
            teams,
            terrain,
            id,
        );
    let (coord, placed) = fly_map_edge(
        candidate,
        &edge,
        may_leave,
        aircraft && object.is_some_and(|object| object.fly_by),
        &mut *rng,
    );
    placed.then_some(coord)
}

impl Simulation {
    /// The landing drift (`0x004CDFBC..0x004CE13D`), after a descent's
    /// SetHeight: a living Fly holding a destination steps 5 leptons from its
    /// Location toward the centre of the destination's cell (facing
    /// `0x004CAE30`, step as the paid step's) through `FootClass::SetLocation`,
    /// unless it enters (vt+0x184 Enter) a Helipad building its NavCom names.
    fn fly_landing_drift(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
            return;
        };
        let status = hot.status();
        let destination = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.fly_runtime())
            .map_or(NULL_COORD, |state| state.destination());
        if !hot.is_alive() || destination == NULL_COORD {
            return;
        }
        let entering_helipad = hot.mission().effective()
            == MissionId::from_known(MissionType::Enter)
            && entity
                .navigation
                .nav_com()
                .and_then(|nav_com| match nav_com {
                    NavTargetRef::Cell { .. } => None,
                    NavTargetRef::Object { id } => substrate.entities.get(id),
                })
                .filter(|building| building.category() == EntityCategory::Structure)
                .and_then(|building| interner.object_type(building.type_ref(), rules))
                .is_some_and(|object| object.helipad);
        if entering_helipad {
            return;
        }
        let location =
            ground_pose::object_location(entity, status.on_bridge(), resolved_terrain.as_ref());
        let (cell_x, cell_y) = coord_cell(destination);
        let centre = [
            i32::from(cell_x).wrapping_mul(256).wrapping_add(0x80),
            i32::from(cell_y).wrapping_mul(256).wrapping_add(0x80),
        ];
        let facing =
            crate::util::direction_tables::facing16_between([location.x, location.y], centre);
        let [x, y] = crate::util::native_trig::facing_step_world_xy(
            [location.x, location.y],
            facing,
            LANDING_DRIFT_STEP,
        );
        ground_pose::foot_set_location(
            &mut substrate.entities,
            id,
            DriveCoord { x, y, ..location },
            rules,
            interner,
        );
    }
}

/// The landing trigger (`0x004CE3C0..0x004CE43C`): Begin_Landing for a
/// living Fly out of cruise mode, neither landing nor taking off, over its
/// destination's cell with a zero target speed and no Target or no Ammo.
/// Phobos `0x4CE42A` (`FlyLocomotionClass_StateUpdate_NoLanding`) suppresses
/// this for an extended mission aircraft except Mission_Enter, so cyclic
/// Guard/AreaGuard over a building cannot hover-land there.
fn fly_landing_trigger(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some((entity, core, mission)) = entities.get_with_core_and_mission(id) else {
        return false;
    };
    let status = core.status();
    let extended = entity.category() == EntityCategory::Aircraft
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                object.extended_aircraft_missions(rules.general.extended_aircraft_missions)
            });
    if extended
        && !entity.seldom.airstrike.is_linked()
        && !entity.is_mission_only()
        && mission.current().known() != Some(MissionType::Enter)
    {
        return false;
    }
    let Some(state) = entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.fly_runtime())
    else {
        return false;
    };
    let location = ground_pose::object_location(entity, status.on_bridge(), terrain);
    !state.cruise_mode()
        && core.is_alive()
        && !state.has_phase_callback()
        && coord_cell(state.destination()) == coord_cell(location)
        && state.target_speed_is_zero()
        && (entities.attack_target_of(id).is_none()
            || entity.ammo().map_or(-1, |ammo| ammo.current()) == 0)
}

/// `FlyLocomotionClass::Horizontal_Step @ 0x004CEFB0` toward `coord` (the
/// destination, from Process): the heading, the Secondary facing, the
/// height target and the arrival. Answers the distance it measured.
///
/// The distance is to `coord` unless a building stands in its cell
/// (`0x0047C520`) and the owner is not HunterSeeker: then to the
/// building's dock coordinate (vt+0xA8, `0x00447B20`) when the building
/// is in the owner's radio contact, else for an Aircraft to the cell
/// Find_Attack_Cell (`0x00418E20`) picks around it, or the empty
/// coordinate when that has none. Headings aim at `coord` itself.
///
/// `may_slow` (Process passes 1) is dropped for an Aircraft with a
/// Target, Ammo and a strafing weapon (IFlyControl `+0x18`) and for a
/// FlyBy Aircraft.
/// - Primary (`0x004CF186..0x004CF28F`): toward `coord` (`0x004265B0`)
///   unless the Aircraft's release latch holds (IFlyControl `+0x20`); a
///   strafer within 0x300 of `coord` keeps its heading unless already
///   within 0x2000 of it (`0x004D03D0`).
/// - Secondary (`0x004CF29A..0x004CF3CB`): within 0x100 with `may_slow`
///   and not HunterSeeker, toward the Target (DirectionToTarget
///   `0x005F3DB0`) when it has one and Ammo and does not strafe, else to
///   the landing direction (stock IFlyControl `+0x10` shifted by 13, or the
///   Phobos `LandingDir`/`AircraftDockingDir` 256-way heading, 0 for a
///   non-Aircraft); farther, toward `coord`. A latched Aircraft keeps it.
/// - The height target (`0x004CF3D0..0x004CF4CF`): in cruise mode within
///   0x300, the destination's height above its ground; for IsDropship
///   within SlowdownDistance, a third of FlightLevel (the original's
///   blend takes an integer ratio, always 0 there); else FlightLevel.
/// - The arrival (`0x004CF4D2..0x004CF55D`), for a non-HunterSeeker that
///   `0x004D0180` lets slow: within 0x80 a zero target speed (with
///   `may_slow`) and, out of cruise mode under 0.05 current speed,
///   Begin_Landing; within 0x200 half speed, within 0x300 three quarters
///   (with `may_slow`).
fn fly_horizontal_step(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    scenario_session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    planning: &mut PlanningState,
    id: u64,
    coord: DriveCoord,
    may_slow: bool,
    rules: &RuleSet,
    course: Option<(u16, u16)>,
) -> i32 {
    let frame = scenario_session.binary_frame();
    let Some(entity) = entities.get(id) else {
        return 0;
    };
    let object = interner.object_type(entity.type_ref(), rules);
    let aircraft = entity.category() == EntityCategory::Aircraft;
    let strafe = aircraft
        && object.is_some_and(|object| {
            crate::sim::combat::combat_weapon::aircraft_strafes(rules, object, entity)
        });
    let locked = aircraft
        && entity
            .mission_leaf
            .as_aircraft()
            .is_some_and(|leaf| leaf.action_latch() != 0);
    let target = entities.attack_target_of(id);
    let ammo = entity.ammo().map_or(-1, |ammo| ammo.current());
    let hunter_seeker = object.is_some_and(|object| object.hunter_seeker);
    let armed = target.is_some() && ammo != 0;
    let may_slow = may_slow
        && !(aircraft && armed && strafe)
        && !(aircraft && object.is_some_and(|object| object.fly_by));

    let mut aim = coord;
    if !hunter_seeker
        && let Some(building) = fly_building_at(occupancy, map.resolved_terrain.as_ref(), coord)
    {
        if entity.seldom.radio_contacts.contains(building) {
            if let Some(dock) = crate::sim::movement::building_dock_coordinate(
                &*entities,
                building,
                Some(id),
                map.resolved_terrain.as_ref(),
                rules,
                &*interner,
            ) {
                aim = dock;
            }
        } else if aircraft {
            aim = aircraft_find_attack_cell(
                playfield_bounds,
                occupancy,
                raw_occupation,
                &*entities,
                spawn_managers,
                voxel_anims,
                &*interner,
                terrain_objects,
                scenario_session,
                object_placement_scope.depth(),
                &mut *rng,
                teams,
                map.zone_grid.as_ref(),
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
                id,
                Some(NavTargetRef::object(building)),
                rules,
            )
            .and_then(|cell| {
                let cells = map
                    .resolved_terrain
                    .as_ref()
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                ground_pose::target_get_coords(
                    TargetKind::from(cell),
                    &*entities,
                    voxel_anims,
                    terrain_objects,
                    cells.as_ref(),
                )
            })
            .unwrap_or(NULL_COORD);
        }
    }
    let (entity, status) = entities.get_with_status(id).unwrap();
    let terrain = map.resolved_terrain.as_ref();
    let owner = ground_pose::object_get_coords(entity, status.on_bridge(), terrain);
    let distance = crate::sim::cell_kernel::native_xy_distance(
        owner.x.wrapping_sub(aim.x),
        owner.y.wrapping_sub(aim.y),
    );

    let toward =
        crate::util::direction_tables::facing16_between([owner.x, owner.y], [coord.x, coord.y]);
    let primary = (!locked
        && !(strafe
            && crate::sim::cell_kernel::native_xy_distance(
                owner.x.wrapping_sub(coord.x),
                owner.y.wrapping_sub(coord.y),
            ) <= STRAFE_HOLD_DISTANCE
            && i32::from(
                toward.wrapping_sub(entities.body_facing_current(id, frame).unwrap_or(0)) as i16,
            )
            .abs()
                > STRAFE_HOLD_ANGLE))
        .then_some(toward);

    let secondary = if distance < ARRIVAL_FACING_DISTANCE && may_slow && !hunter_seeker {
        match target.filter(|_| armed && !(aircraft && strafe)) {
            Some(target) => (!locked).then(|| {
                let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                let at = ground_pose::target_get_coords(
                    target,
                    &*entities,
                    voxel_anims,
                    terrain_objects,
                    cells.as_ref(),
                )
                .unwrap_or(owner);
                crate::util::direction_tables::facing16_between([owner.x, owner.y], [at.x, at.y])
            }),
            None => {
                let direction = if aircraft {
                    crate::sim::aircraft::landing_base::landing_direction(
                        entity,
                        &*entities,
                        frame,
                        rules.general.pose_dir,
                        rules,
                        &*interner,
                    )
                } else {
                    0
                };
                (!locked).then_some(direction)
            }
        }
    } else {
        (!locked).then_some(toward)
    };

    // Ares 3.0 FlyLocomotionClass_sub_4CEFB0_HunterSeeker (1004DC30,
    // hook 0x4CF3D0) takes the height block of a hunter with a Target.
    // Its detonation leaves the step (0x4CF5F2) with the facings the
    // two blocks above have already set.
    let ares_level = if rules.ares() {
        match ares_hunter_seeker_height(
            playfield_bounds,
            playfield_size_height,
            &*entities,
            voxel_anims,
            &*interner,
            terrain_objects,
            map.resolved_terrain.as_ref(),
            &map.shared_cell_dummy,
            scenario_session.binary_frame(),
            id,
            rules,
        ) {
            crate::sim::hunter_seeker::HunterSeekerHeight::Stock => None,
            crate::sim::hunter_seeker::HunterSeekerHeight::Level(level) => Some(level),
            crate::sim::hunter_seeker::HunterSeekerHeight::Detonate => {
                let (entity, body_facing) = entities.get_mut_with_body_facing(id).unwrap();
                if let Some(primary) = primary {
                    body_facing.set(primary, frame);
                }
                if let Some(secondary) = secondary {
                    entity.ensure_fly_secondary_facing(*body_facing);
                    if let Some(facing) = entity.barrel_facing.as_mut() {
                        facing.set(secondary, frame);
                    }
                }
                ares_hunter_seeker_detonate(
                    &*entities,
                    &mut *call_follow_ups,
                    &mut *interner,
                    map.resolved_terrain.as_ref(),
                    id,
                    rules,
                );
                return 0;
            }
        }
    } else {
        None
    };
    let flight_level = fly_type_flight_level(&*entities, &*interner, id, rules);
    let (entity, core) = entities.get_with_core(id).unwrap();
    let state = entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.fly_runtime())
        .expect("Horizontal_Step owner flies");
    let returning_to_dock = entity
        .navigation
        .nav_com()
        .and_then(|nav| nav.object_id())
        .is_some_and(|destination| {
            entity.ammo().and_then(|ammo| ammo.dock()) == Some(destination)
                || entity.seldom.spawn_owner_id.owner() == Some(destination)
        });
    let rear_approach = object.is_some_and(|object| {
        object.extended_aircraft_rear_approach(
            object.extended_aircraft_missions(rules.general.extended_aircraft_missions),
        )
    });
    let early_descend = object.is_some_and(|object| {
        object.extended_aircraft_early_descend(
            object.extended_aircraft_missions(rules.general.extended_aircraft_missions),
        )
    });
    let landing_dir = crate::sim::aircraft::landing_base::landing_direction(
        entity,
        &*entities,
        frame,
        rules.general.pose_dir,
        rules,
        &*interner,
    );
    let landing_aligned =
        i32::from(landing_dir.wrapping_sub(core.body_facing().current(frame)) as i16).abs() < 16384;
    // Phobos `FlyLocomotionClass_StateUpdate_SpecialLanding` (`0x4CF190`):
    // a RearApproach aircraft returning to its dock flies the last arc to a
    // destination offset sideways from the pad, then faces that point, instead
    // of turning straight onto the landing direction.
    let rear_destination = if aircraft && rear_approach && returning_to_dock && !locked {
        object.and_then(|object| {
            Some(rear_approach_destination(
                state.destination(),
                owner,
                landing_dir,
                object.slowdown_distance,
                object.speed,
                core.body_facing().rot_per_frame() as i16,
            ))
        })
    } else {
        None
    };
    let primary = if let Some(rear) = rear_destination {
        if owner.y != rear.y || owner.x != rear.x {
            Some(crate::util::direction_tables::facing16_between(
                [owner.x, owner.y],
                [rear.x, rear.y],
            ))
        } else {
            Some(landing_dir)
        }
    } else {
        primary
    };
    let cruise = state.cruise_mode();
    let level = if early_descend
        && returning_to_dock
        && distance < object.map_or(0, |object| object.slowdown_distance)
        && (!rear_approach || landing_aligned)
    {
        // Slow descent: the destination's height above its floor, blended
        // from FlightLevel over the last SlowdownDistance.
        let destination = state.destination();
        let ground = ground_pose::ground_surface_z_at(
            [destination.x, destination.y],
            false,
            map.resolved_terrain.as_ref(),
            None,
        )
        .unwrap_or(0);
        let destination_height = destination.z.wrapping_sub(ground).wrapping_add(1);
        let slowdown = object.map_or(0, |object| object.slowdown_distance).max(1) as f64;
        (((flight_level - destination_height) as f64) * (distance as f64 / slowdown)) as i32
            + destination_height
    } else if cruise && distance < ARRIVAL_THREE_QUARTERS {
        let destination = state.destination();
        let ground = ground_pose::ground_surface_z_at(
            [destination.x, destination.y],
            false,
            map.resolved_terrain.as_ref(),
            None,
        )
        .unwrap_or(0);
        destination.z.wrapping_sub(ground)
    } else if object.is_some_and(|object| object.is_dropship && distance < object.slowdown_distance)
    {
        // `0x004CF432..0x004CF4B6`: f32(FL / 3) * (1 - q) + FL * q with
        // the integer quotient q = distance / SlowdownDistance, 0 here.
        // The f32 store is exact below 3 * 2^24.
        flight_level / 3
    } else {
        flight_level
    };
    let level = ares_level.unwrap_or(level);
    let slow = air_movement::fly_speed_facts(
        entity,
        core.health(),
        core.status().on_bridge(),
        core.attack_target().target().is_some(),
        distance,
        map.resolved_terrain.as_ref(),
        Some((rules, &*interner)),
    )
    .slow;
    let arrival = !hunter_seeker && air_movement::fly_may_slow(state.landing(), cruise, &slow);
    let land = arrival
        && distance < ARRIVAL_STOP
        && !cruise
        && state.current_speed_below_landing_threshold();

    let (entity, body_facing) = entities.get_mut_with_body_facing(id).unwrap();
    if let Some((heading, nose)) = course {
        // The fuselage leads the ground track through a banked turn.
        body_facing.hold(heading, frame);
        entity.ensure_fly_secondary_facing(*body_facing);
        if let Some(facing) = entity.barrel_facing.as_mut() {
            facing.hold(nose, frame);
        }
    } else {
        if let Some(primary) = primary {
            body_facing.set(primary, frame);
        }
        if let Some(secondary) = secondary {
            entity.ensure_fly_secondary_facing(*body_facing);
            if let Some(facing) = entity.barrel_facing.as_mut() {
                facing.set(secondary, frame);
            }
        }
    }
    let state = entity
        .locomotor
        .as_mut()
        .and_then(|locomotor| locomotor.fly_runtime_mut())
        .unwrap();
    state.set_flight_level(level);
    if arrival && may_slow {
        state.slow_for_arrival(distance);
    }
    if land {
        // Its idle entry waits for the caller's drain.
        let _ = begin_fly_landing(
            occupancy,
            entities,
            miners,
            call_follow_ups,
            &*interner,
            scenario_session,
            houses,
            map,
            planning,
            id,
            rules,
        );
    }
    // 0x004CF55D..0x004CF5EC: the owner test is 0x0050B6F0.
    deselect_over_player_shroud(
        &mut *entities,
        scenario_session,
        fog,
        &mut *lifecycle_outputs,
        map.resolved_terrain.as_ref(),
        id,
        |_, session, _, _, _, owner| house_is_human_player(session, houses, owner),
    );
    distance
}

/// `0x004CD510`, after the phase transitions: a Location in the playfield
/// (`MapClass::IsCoordInPlayfield @ 0x005785F0`) sets `+0x3D5`. Outside
/// it, a retreating owner (vt+0x184 Retreat) leaves the map
/// ([`Simulation::fly_retreat_teardown`]), which is left for the world caller
/// ([`Teardown::FlyRetreat`](crate::sim::world::Teardown::FlyRetreat)); Process
/// returns right after this. Without MapClass authority (headless
/// fixtures) nothing happens.
fn fly_playfield_latch(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) {
    let Some(bounds) = playfield_bounds else {
        return;
    };
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return;
    };
    let location = ground_pose::object_location(entity, hot.status().on_bridge(), terrain);
    let retreat = hot.mission().effective() == MissionId::from_known(MissionType::Retreat);
    if crate::sim::cell_rect::cell_is_in_playfield_leptons(
        (location.x, location.y, location.z),
        Some(bounds),
        terrain,
    ) {
        // `0x004CD5F0`.
        entities.status_mut(id).unwrap().in_playfield_mut().enter();
        return;
    }
    if retreat {
        call_follow_ups.push(super::CallFollowUp::Teardown(super::Teardown::FlyRetreat {
            id,
        }));
    }
}

impl Simulation {
    /// A retreating Fly object past the playfield's edge leaves the map
    /// (`0x004CD580..0x004CD5E8`): each passenger, taken from the head
    /// (`CargoClass::RemoveFirstPassenger @ 0x00473430`), marks its team
    /// leaving the map (`+0x82`) and is deleted (vt+0x20); the owner's team
    /// is marked too, then Stun (vt+0x3A0, `FootClass::Stun @ 0x004D5660`)
    /// and UnInit (vt+0xF8).
    ///
    /// Before Team/teardown, a qualifying Civilian passenger sets its own
    /// House's CiviliansEvacuated byte (4CD580..4CD58F), later read by
    /// event18. Source: original gamemd.exe instructions.
    ///
    /// RESIDUAL: each passenger is deleted at once (`0x004CD5AE`); VERA
    /// UnInits it, which announces the same expiry but removes the object at
    /// the frame's end. Trigger: the same retreat with passengers. Effect:
    /// none observed, as nothing reads a cargo passenger in between.
    pub(crate) fn fly_retreat_teardown(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut context = super::UninitContext::new(rules).with_effects(frame_effects);
        while let Some((passenger, _)) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|owner| owner.passenger_role_mut().cargo_mut())
            .and_then(|cargo| cargo.unload_first())
        {
            if is_evacuation_civilian(&self.substrate.entities, &self.interner, passenger, rules) {
                let owner = self.substrate.entities.get(passenger).unwrap().owner();
                if let Some(house) = self.houses.get_mut(&owner) {
                    house.mark_civilians_evacuated();
                }
            }
            self.team_script_vm.mark_member_team_leaving_map(passenger);
            // RemoveFirstPassenger leaves the passenger's own hold for its
            // teardown.
            if let Some(passenger) = self.substrate.entities.get_mut(passenger) {
                passenger.passenger_role_mut().clear_carrier_relation();
            }
            self.uninit_with_context(passenger, context.reborrow());
        }
        self.team_script_vm.mark_member_team_leaving_map(id);
        self.stun(id, context.reborrow());
        self.uninit_with_context(id, context);
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// `0x004CD9C8..0x004CDA02`: `Queue_Mission(Move, 0)` (vt+0x1E8) for a
    /// living owner with a NavCom (`+0x5A4`) whose mission (vt+0x184) is
    /// Guard with nothing queued (`+0xB4`), unless the Fly is AirportBound.
    fn fly_guard_to_move(&mut self, id: u64) {
        if !self.entities.is_alive(id) {
            return;
        }
        let Some((entity, mission)) = self.entities.get_mut_with_mission(id) else {
            return;
        };
        let airport_bound = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.fly_runtime())
            .is_none_or(|state| state.airport_bound());
        if entity.navigation.nav_com().is_none()
            || mission.effective() != MissionId::from_known(MissionType::Guard)
            || mission.queued() != MissionId::NONE
            || airport_bound
        {
            return;
        }
        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            mission,
            MissionId::from_known(MissionType::Move),
        );
    }
}
