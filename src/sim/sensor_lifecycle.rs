//! Active Techno sensor-count deposit lifecycle.
//!
//! FootClass add/remove/move/owner writers are at 0x004D7318, 0x004DB376,
//! 0x004D8611/0x004D8621, and 0x004DBEFB/0x004DBF81. Building sensor arrays
//! use 0x00455820/0x004556D0 and deliberately add with `SensorsSight=` but
//! remove with the signed-byte `CloakRadiusInCells=` value. The building add
//! is gated on Is_Operational and the remove is not, so a building whose
//! opening stamped nothing still debits its owner when it leaves the map.

use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::Simulation;
use crate::sim::world::building_operational_state;
use crate::sim::world::entity_object_type;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::lifecycle::object_placement_scope_active;

/// Ares BuildingExt+4C SensorArrayActiveCounter: Activate (10016D60) counts
/// every call and adds the sensors only from zero; Deactivate (10016DB0)
/// removes them only while the count is positive, then clears it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub(crate) struct SensorArrayCounter(i32);

impl SensorArrayCounter {
    /// Counts one activation; true when it was the first, so the sensors go up.
    fn activate(&mut self) -> bool {
        let was = self.0;
        self.0 = was.wrapping_add(1);
        was == 0
    }

    /// True when the count was positive, so the sensors come down; the count
    /// is then cleared. A zero or wrapped negative count is kept.
    fn deactivate(&mut self) -> bool {
        if self.0 <= 0 {
            return false;
        }
        self.0 = 0;
        true
    }

    pub(crate) fn is_active(self) -> bool {
        self.0 > 0
    }

    pub(crate) fn is_zero(self) -> bool {
        self.0 == 0
    }

    #[cfg(test)]
    fn count(self) -> i32 {
        self.0
    }
}

#[cfg(test)]
thread_local! {
    /// The residents called back so far, in dispatch order, which tests
    /// read through [`resident_callbacks`].
    static RESIDENT_CALLBACKS: std::cell::RefCell<Vec<u64>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The residents `run` calls back, in dispatch order.
#[cfg(test)]
fn resident_callbacks(run: impl FnOnce()) -> Vec<u64> {
    RESIDENT_CALLBACKS.take();
    run();
    RESIDENT_CALLBACKS.take()
}

fn unit_sensor_radius(entity_category: EntityCategory, object: &ObjectType) -> Option<u16> {
    if object.sensors_sight == 0
        || !matches!(
            entity_category,
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        )
    {
        return None;
    }
    Some(u16::from(object.sensors_sight))
}

fn unit_sensor_parameters(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<(InternedId, (u16, u16), u16)> {
    let entity = entities.get(id)?;
    let object = entity_object_type(interner, entity, rules)?;
    Some((
        entity.owner(),
        (entity.position.rx(), entity.position.ry()),
        unit_sensor_radius(entity.category(), object)?,
    ))
}

/// FootClass::RemoveSensorsAt @ 0x004DE940 reads the live type and
/// owner. The null cell, `None` or (0,0) (`0x008B3D88`, compared at
/// `0x004DE975..0x004DE98A`), resolves current GetCoords
/// (`0x004DE98C..0x004DE9C5`). PerCell supplies +55C, the constructor's
/// (0,0) until `sim::cell_neighbors` stores a cell there, or for a Jumpjet
/// unit the cell where VERA recorded the circle
/// ([`unit_sensor_deposit_cell`]). No deposit-presence check here may
/// suppress the native counter operation.
fn remove_unit_sensors_at(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    id: u64,
    cell: Option<(i16, i16)>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some((owner, current, radius)) = unit_sensor_parameters(&*entities, interner, id, rules)
    else {
        return;
    };
    let center = match cell {
        Some((x, y)) if (x, y) != (0, 0) => (x as u16, y as u16),
        _ => current,
    };
    apply_unit_sensor_remove(
        occupancy,
        entities,
        call_follow_ups,
        session,
        fog,
        lifecycle_outputs,
        houses,
        owner,
        center,
        radius,
        registry,
    );
}

/// FootClass::AddSensorsAt @ 0x004DE7B0 adds at the freshly sampled
/// current cell. It neither removes an earlier add nor changes +55C.
/// A non-Foot object or a type without a sensor radius makes no deposit.
/// `FootClass::Unlimbo @ 0x004D7170` calls it last (`0x004D7318`), from
/// the shared reveal tail.
pub(crate) fn add_unit_sensors_at_current(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some((owner, center, radius)) = unit_sensor_parameters(&*entities, interner, id, rules)
    else {
        fog.clear_unit_sensor_center(id);
        return;
    };
    apply_sensor_add(
        occupancy,
        entities,
        call_follow_ups,
        session,
        fog,
        lifecycle_outputs,
        houses,
        owner,
        center,
        radius,
        registry,
    );
    fog.set_unit_sensor_center(id, center);
}

/// Foot Limbo4DB376 and ChangeOwner4DBEFB remove at current coordinates,
/// even when the circle was last added elsewhere (a unit between cells,
/// a Magnetron-lifted ship). An airborne Jumpjet unit has its circle
/// here: VERA moves it in flight
/// ([`Simulation::refresh_airborne_sensor_at_cell_change`]), where gamemd leaves
/// it behind.
pub(crate) fn remove_unit_sensors_at_current(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    remove_unit_sensors_at(
        occupancy,
        entities,
        call_follow_ups,
        interner,
        session,
        fog,
        lifecycle_outputs,
        houses,
        id,
        None,
        rules,
        registry,
    );
    fog.clear_unit_sensor_center(id);
}

/// Calls back the cell's residents: Add/RemoveSensorsAt @
/// 0x004DE7B0/0x004DE940 and the BuildingClass variants walk
/// CellClass::FirstObject head-to-tail after mutating this exact cell.
/// OccupancyGrid's ground list is that authoritative order. A callback
/// changes the world, so the list is copied into `residents` first; the
/// caller passes one buffer for every cell of its circle.
fn sensor_reevaluate_residents(
    occupancy_grid: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    cell: (u16, u16),
    residents: &mut Vec<u64>,
    registry: Option<&OverlayTypeRegistry>,
) {
    residents.clear();
    if let Some(occupancy) = occupancy_grid.get(cell.0, cell.1) {
        residents.extend(
            occupancy
                .iter_layer(MovementLayer::Ground)
                .map(|occupant| occupant.entity_id)
                .filter(|&id| {
                    entities.get(id).is_some_and(|entity| {
                        matches!(
                            entity.category(),
                            EntityCategory::Unit
                                | EntityCategory::Infantry
                                | EntityCategory::Aircraft
                        )
                    })
                }),
        );
    }
    for &stable_id in residents.iter() {
        #[cfg(test)]
        RESIDENT_CALLBACKS.with_borrow_mut(|called| called.push(stable_id));
        crate::sim::world::techno_ai_cloak::sensor_reevaluate_stock_cloak(
            entities,
            call_follow_ups,
            session,
            fog,
            lifecycle_outputs,
            houses,
            stable_id,
            registry,
        );
    }
}

fn apply_sensor_add(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    owner: InternedId,
    center: (u16, u16),
    radius: u16,
    registry: Option<&OverlayTypeRegistry>,
) {
    let mut residents = Vec::new();
    for cell in fog.sensor_circle_cells(center, radius) {
        fog.increment_sensor_at(owner, cell.0, cell.1);
        sensor_reevaluate_residents(
            occupancy,
            entities,
            call_follow_ups,
            session,
            &*fog,
            lifecycle_outputs,
            houses,
            cell,
            &mut residents,
            registry,
        );
    }
}

fn apply_unit_sensor_remove(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    owner: InternedId,
    center: (u16, u16),
    radius: u16,
    registry: Option<&OverlayTypeRegistry>,
) {
    let mut residents = Vec::new();
    for cell in fog.sensor_circle_cells(center, radius) {
        // RemoveSensorsAt @ 0x004DE940 skips both mutation and callbacks
        // when the signed pre-count is not positive.
        if fog.decrement_sensor_at_if_positive(owner, cell.0, cell.1) {
            sensor_reevaluate_residents(
                occupancy,
                entities,
                call_follow_ups,
                session,
                &*fog,
                lifecycle_outputs,
                houses,
                cell,
                &mut residents,
                registry,
            );
        }
    }
}

fn apply_building_sensor_remove(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    owner: InternedId,
    center: (u16, u16),
    radius: u16,
    registry: Option<&OverlayTypeRegistry>,
) {
    let mut residents = Vec::new();
    for cell in fog.sensor_circle_cells(center, radius) {
        fog.decrement_sensor_at_unconditional(owner, cell.0, cell.1);
        sensor_reevaluate_residents(
            occupancy,
            entities,
            call_follow_ups,
            session,
            &*fog,
            lifecycle_outputs,
            houses,
            cell,
            &mut residents,
            registry,
        );
    }
}

/// `BuildingClass::Place @ 0x00445F80`'s sensor arm, inside its first-opening
/// block (`0x00445FD0` skips it for a placed building, so a capture's
/// `Place(1)` stamps nothing): `SensorArray=` (`Type+0x16C8`, `0x0044678B`)
/// dispatches vt+0x4F4 `AddSensorArrayAt @ 0x00455820` at `0x004467A1`, then
/// `DetectDisguise=` (`+0xD31`, `0x004467AD`) vt+0x4FC
/// `AddDetectDisguiseAt @ 0x00455A80` at `0x004467C3`. These are the only
/// dispatches of either slot. Place passes the empty cell (`0x0089C818`),
/// so both centre on vt+0x48 `BuildingClass::GetCoords @ 0x00447AC0`, the
/// foundation centre (`0x0045587F`, `0x00455ADF`).
///
/// Both adds open with vt+0x350 `Is_Operational_For_Output @ 0x004555D0`
/// (`0x0045582A`, `0x00455A8A`) and stamp nothing when it refuses, so any
/// first opening that passes Is_Operational stamps. It refuses an effective
/// Construction mission, which is current when Mission_Construction opens a
/// built building (`0x00449AD4`), so a built one never stamps. Unlimbo's
/// CellPUT `DiscoveredBy(PlayerPtr)` runs before Added_To_Game
/// (`0x006F6D8F`) and Enter_Idle_Mode (`0x006F6E2A`), so a human-owned
/// SpawnBuilding or a human map building read before any other draining
/// building of its house can pass too. The resident `+0x420` callbacks of
/// the sensor add cannot change the building's own operational facts, so
/// one sample serves both adds.
///
/// Stock authors: NAPSIS is the only building that stamps a disguise-detect
/// circle, because `DetectDisguiseRange=` defaults to zero
/// (`TechnoTypeClass::Constructor @ 0x0071100E`) and YAPSYT / NAPSYB carry
/// `DetectDisguise=yes` without a range.
pub(crate) fn add_building_sensor_circles_at_opening(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    power_states: &PowerStates,
    stable_id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some((owner, center, sight, detect_radius)) = entities.get(stable_id).and_then(|entity| {
        let object = interner.object_type(entity.type_ref(), rules)?;
        if entity.category() != EntityCategory::Structure
            || object.category != ObjectCategory::Building
        {
            return None;
        }
        Some((
            entity.owner(),
            crate::sim::world::object_get_coords_cell(entity)?,
            object
                .sensor_array
                .then_some(u16::from(object.sensors_sight)),
            object
                .detect_disguise
                .then_some(u16::from(object.detect_disguise_range)),
        ))
    }) else {
        return;
    };
    // Ares SensorArrayActivate10016D60 (hook455828) replaces the array's
    // Is_Operational gate with its own, counted one.
    let sight = if rules.ares_form() {
        if sight.is_some() {
            ares_sensor_array_activate(
                occupancy,
                entities,
                call_follow_ups,
                interner,
                session,
                fog,
                lifecycle_outputs,
                houses,
                power_states,
                stable_id,
                rules,
                registry,
            );
        }
        None
    } else {
        sight
    };
    if (sight.is_none() && detect_radius.is_none())
        || building_operational_state(
            &*entities,
            interner,
            power_states,
            session.binary_frame(),
            stable_id,
            rules,
        ) != Some(true)
    {
        return;
    }
    if let Some(sight) = sight {
        apply_sensor_add(
            occupancy,
            entities,
            call_follow_ups,
            session,
            fog,
            lifecycle_outputs,
            houses,
            owner,
            center,
            sight,
            registry,
        );
    }
    if let Some(radius) = detect_radius {
        // The disguise-detect walk issues no resident `+0x420` callback —
        // it only increments `CellClass+0xAC[house]`.
        fog.disguise_detect_add_at(owner, center, radius);
    }
}

/// `BuildingClass::Limbo @ 0x00445880`'s sensor removals, reached only for a
/// building not already in limbo (`0x004458C6` reads `+0x81`) and outside
/// the placement scope (`0x00445A2A` tests `0xA8E7AC`): `SensorArray=`
/// dispatches vt+0x4F8 `RemoveSensorArrayAt @ 0x004556D0` at `0x00445A4C`,
/// then `DetectDisguise=` vt+0x500 `RemoveDetectDisguiseAt @ 0x00455980` at
/// `0x00445A6C`, both centred on GetCoords like the adds (`0x0045571C`,
/// `0x004559CB`). Neither has the add's Is_Operational gate or any record of
/// a stamp, and both decrement with a bare signed-word `DEC` (`0x00487160`,
/// `0x00487180`) — no clamp. A building that stamped nothing (any built
/// one) therefore leaves its owner at -1 over `CloakRadiusInCells=` (signed
/// byte `Type+0x1707`, read live) and over `DetectDisguiseRange=`.
///
/// Every remove takes its house from `this->Owner->ArrayIndex` at removal
/// time (`0x004556DA`, `0x0045598A`). BuildingChangeOwner448260 and
/// Techno7014A0 dispatch no sensor slot, so after a capture the first owner
/// keeps its circles and Limbo debits the captor. Preserve that native
/// counter asymmetry.
pub(crate) fn remove_building_sensor_before_limbo(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    stable_id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    if object_placement_scope_active(object_placement_scope_depth) {
        return;
    }
    let Some((owner, center, cloak_radius, detect_radius)) =
        entities.get(stable_id).and_then(|entity| {
            if entity.category() != EntityCategory::Structure || entity.lifecycle.in_limbo() {
                return None;
            }
            let object = interner.object_type(entity.type_ref(), rules)?;
            Some((
                entity.owner(),
                crate::sim::world::object_get_coords_cell(entity)?,
                object.sensor_array.then_some(object.cloak_radius_in_cells),
                object
                    .detect_disguise
                    .then_some(u16::from(object.detect_disguise_range)),
            ))
        })
    else {
        return;
    };
    // Ares SensorArrayDeactivate10016DB0 (hook4556E1) removes only an
    // active array, with the SensorsSight its add used.
    let cloak_radius = if rules.ares_form() {
        if cloak_radius.is_some() {
            ares_sensor_array_deactivate(
                occupancy,
                entities,
                call_follow_ups,
                interner,
                session,
                fog,
                lifecycle_outputs,
                houses,
                stable_id,
                rules,
                registry,
            );
        }
        None
    } else {
        cloak_radius
    };
    if let Some(radius) = cloak_radius {
        apply_building_sensor_remove(
            occupancy,
            entities,
            call_follow_ups,
            session,
            fog,
            lifecycle_outputs,
            houses,
            owner,
            center,
            radius.max(0) as u16,
            registry,
        );
    }
    if let Some(radius) = detect_radius {
        // No resident callback, as for the add.
        fog.disguise_detect_remove_at(owner, center, radius);
    }
}

/// Ares BuildingClass_SensorArrayActivate10016D60 (hook455828), the body
/// of AddSensorArrayAt455820: an online (vt+0x350, the shared4555D0
/// adapter), not Deactivated building counts the call in BuildingExt+4C
/// and adds its SensorsSight circle only when the count was zero.
pub(crate) fn ares_sensor_array_activate(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    power_states: &PowerStates,
    stable_id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    if building_operational_state(
        &*entities,
        interner,
        power_states,
        session.binary_frame(),
        stable_id,
        rules,
    ) != Some(true)
    {
        return;
    }
    let Some(entity) = entities.get_mut(stable_id) else {
        return;
    };
    if entity.deactivated.is_offline() {
        return;
    }
    if !entity.seldom.ares.sensor_array_counter.activate() {
        return;
    }
    let Some((owner, center, sight)) = entities.get(stable_id).and_then(|entity| {
        Some((
            entity.owner(),
            crate::sim::world::object_get_coords_cell(entity)?,
            interner
                .object_type(entity.type_ref(), rules)?
                .sensors_sight,
        ))
    }) else {
        return;
    };
    apply_sensor_add(
        occupancy,
        entities,
        call_follow_ups,
        session,
        fog,
        lifecycle_outputs,
        houses,
        owner,
        center,
        u16::from(sight),
        registry,
    );
}

/// Ares BuildingClass_SensorArrayDeactivate10016DB0 (hook4556E1), the
/// body of RemoveSensorArrayAt4556D0: only a positive count removes, with
/// SensorsSight rather than CloakRadiusInCells, and clears the count.
pub(crate) fn ares_sensor_array_deactivate(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    stable_id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(entity) = entities.get_mut(stable_id) else {
        return;
    };
    if !entity.seldom.ares.sensor_array_counter.deactivate() {
        return;
    }
    let Some((owner, center, sight)) = entities.get(stable_id).and_then(|entity| {
        Some((
            entity.owner(),
            crate::sim::world::object_get_coords_cell(entity)?,
            interner
                .object_type(entity.type_ref(), rules)?
                .sensors_sight,
        ))
    }) else {
        return;
    };
    apply_building_sensor_remove(
        occupancy,
        entities,
        call_follow_ups,
        session,
        fog,
        lifecycle_outputs,
        houses,
        owner,
        center,
        u16::from(sight),
        registry,
    );
}

/// Ares BuildingExt::UpdateSensorArray, reached for `SensorArray=` types
/// from Building Update (hook43FE69), both operational edges (hooks4549F8
/// and454B5F, 10016E30) and DisableStuff (hook4524A3, 10016D00): an
/// online, not Deactivated array is active; a change activates or
/// deactivates it.
pub(crate) fn update_ares_sensor_array(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    power_states: &PowerStates,
    stable_id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(entity) = entities.get(stable_id) else {
        return;
    };
    if entity.category() != EntityCategory::Structure
        || !interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.sensor_array)
    {
        return;
    }
    let was_active = entity.seldom.ares.sensor_array_counter.is_active();
    let active = !entity.deactivated.is_offline()
        && building_operational_state(
            &*entities,
            interner,
            power_states,
            session.binary_frame(),
            stable_id,
            rules,
        ) == Some(true);
    if active == was_active {
        return;
    }
    if active {
        ares_sensor_array_activate(
            occupancy,
            entities,
            call_follow_ups,
            interner,
            session,
            fog,
            lifecycle_outputs,
            houses,
            power_states,
            stable_id,
            rules,
            registry,
        );
    } else {
        ares_sensor_array_deactivate(
            occupancy,
            entities,
            call_follow_ups,
            interner,
            session,
            fog,
            lifecycle_outputs,
            houses,
            stable_id,
            rules,
            registry,
        );
    }
}

/// Ares ChangeOwnership_SensorArrayA/Destroy_SensorArray10016CA0 and
/// ChangeOwnership_SensorArrayB10016CD0: a `SensorArray=` building
/// dispatches RemoveSensorArrayAt (vt+0x4F8) or AddSensorArrayAt
/// (vt+0x4F4) with the empty cell.
pub(crate) fn ares_sensor_array_dispatch(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    power_states: &PowerStates,
    stable_id: u64,
    activate: bool,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    if !entities
        .get(stable_id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .is_some_and(|object| object.sensor_array)
    {
        return;
    }
    if activate {
        ares_sensor_array_activate(
            occupancy,
            entities,
            call_follow_ups,
            interner,
            session,
            fog,
            lifecycle_outputs,
            houses,
            power_states,
            stable_id,
            rules,
            registry,
        );
    } else {
        ares_sensor_array_deactivate(
            occupancy,
            entities,
            call_follow_ups,
            interner,
            session,
            fog,
            lifecycle_outputs,
            houses,
            stable_id,
            rules,
            registry,
        );
    }
}

/// Where `id`'s sensor circle sits: the cell its last add recorded, or in
/// a save written before that record, the last Unlimbo/PerCell cell
/// (+55C), where gamemd's own adds leave it.
fn unit_sensor_deposit_cell(entities: &EntityStore, fog: &FogState, id: u64) -> Option<(i16, i16)> {
    match fog.unit_sensor_center(id) {
        Some((x, y)) => Some((x as i16, y as i16)),
        None => entities
            .get(id)
            .map(|entity| entity.navigation.neighbor_state().cell()),
    }
}

/// Whether `entity` is a Jumpjet unit: the locomotor its type's `Locomotor=`
/// built, at the bottom of any piggyback chain, is a Jumpjet. VERA moves such
/// a unit's `SensorsSight=` circle in flight. Every other Foot keeps gamemd's
/// circle, a Magnetron's target included: the lift flies it on a Jumpjet
/// installed over its own locomotor (`TechnoClass::ImbueLocomotor @
/// 0x00710000`). This asks what the unit is, not what drives it now, so a
/// piggyback never switches a unit between the two.
fn is_jumpjet_unit(entity: &GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|locomotor| locomotor.effective_kind() == LocomotorKind::Jumpjet)
}

impl Simulation {
    /// `JumpjetLocomotionClass` runs PerCell(2) only at touchdown
    /// (`tools/spatial_oracle/jumpjet_states.md`), so in gamemd a flying
    /// Jumpjet's `SensorsSight=` circle stays where it last unlimboed or
    /// landed; one that stays airborne (`BalloonHover=yes`) keeps it at its
    /// unlimbo cell, and a Limbo or ChangeOwner in flight then removes at the
    /// wrong cell and leaves it behind for good. A deliberate difference from
    /// gamemd for a Jumpjet unit ([`is_jumpjet_unit`]): VERA moves its circle
    /// on every airborne cell change, from the cell it recorded (high flight
    /// leaves +55C alone). A Magnetron-lifted ship keeps gamemd's circle
    /// where it was. Everything else about PerCell (sight, threat, crush,
    /// crates) stays native.
    pub(crate) fn refresh_airborne_sensor_at_cell_change(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        if !self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| !entity.lifecycle.in_limbo() && is_jumpjet_unit(entity))
        {
            return;
        }
        let Some((_, current, _)) =
            unit_sensor_parameters(&self.substrate.entities, &self.interner, stable_id, rules)
        else {
            return;
        };
        let Some(old) = unit_sensor_deposit_cell(&self.substrate.entities, &self.fog, stable_id)
        else {
            return;
        };
        if old == (current.0 as i16, current.1 as i16) {
            return;
        }
        remove_unit_sensors_at(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.lifecycle_outputs,
            &self.houses,
            stable_id,
            Some(old),
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        add_unit_sensors_at_current(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.lifecycle_outputs,
            &self.houses,
            stable_id,
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
    }

    /// Foot4D8611/4D8621 executes both receivers for PerCellProcess(2),
    /// including a terminal or chain callback in the same cell. gamemd
    /// removes at +55C, even where a ChangeOwner in high flight added the
    /// circle elsewhere (it keeps +55C, `0x004DBF37..0x004DBF53`), whose add
    /// then stays with the new owner. A Jumpjet unit ([`is_jumpjet_unit`])
    /// has its circle where VERA recorded it, which
    /// [`Self::refresh_airborne_sensor_at_cell_change`] moves in flight: VERA
    /// removes it there and leaves one already in the current cell alone, so
    /// it is not credited twice.
    pub fn refresh_unit_sensor_at_per_cell(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return;
        };
        let old = if is_jumpjet_unit(entity) {
            let current = (entity.position.rx() as i16, entity.position.ry() as i16);
            match unit_sensor_deposit_cell(&self.substrate.entities, &self.fog, stable_id) {
                Some(old) if old != current => old,
                _ => return,
            }
        } else {
            entity.navigation.neighbor_state().cell()
        };
        remove_unit_sensors_at(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.lifecycle_outputs,
            &self.houses,
            stable_id,
            Some(old),
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        add_unit_sensors_at_current(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.lifecycle_outputs,
            &self.houses,
            stable_id,
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::map::entities::{EntityCategory, MapEntity};
    use crate::map::playfield::PlayfieldBounds;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::components::BuildingUp;

    fn rules() -> RuleSet {
        RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[General]\nCloakingStages=9\nCloakDelay=.02\n\
             [AudioVisual]\nCloakSound=NavalUnitEmerge\n\
             [VehicleTypes]\n0=DEST\n1=SUB\n2=SQD\n3=TGT\n4=JJSENSOR\n\
             [BuildingTypes]\n0=NAPSIS\n1=NAPOWR\n\
             [DEST]\nStrength=600\nSpeed=6\nSensorsSight=8\n\
             [JJSENSOR]\nStrength=600\nSpeed=6\nSensorsSight=8\n\
             Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
             [SUB]\nStrength=600\nSpeed=4\nCloakable=yes\nCloakingSpeed=1\nSensorsSight=7\n\
             [SQD]\nStrength=600\nSpeed=4\nCloakable=yes\nCloakingSpeed=5\nSensorsSight=8\n\
             [TGT]\nStrength=600\nSpeed=4\nCloakable=yes\nCloakingSpeed=1\n\
             [NAPSIS]\nStrength=750\nSensorArray=yes\nSensorsSight=15\nPower=-100\nPowered=yes\n\
             DetectDisguise=yes\nDetectDisguiseRange=15\nCapturable=true\n\
             [NAPOWR]\nStrength=750\nPower=200\n",
            ),
            // Retail ARTMD.INI's NAPSIS foundation.
            &IniFile::from_str("[NAPSIS]\nFoundation=2x2\n"),
        )
        .expect("cloak/sensor rules")
    }

    fn sim_with_map_authority() -> Simulation {
        let mut sim = Simulation::with_seed(0x5E45_0A00);
        sim.fog.set_width_for_test(64);
        sim.fog.set_height_for_test(64);
        sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_normalized_local_size(
            64, 2, 2, 56, 52,
        )));
        sim
    }

    #[test]
    fn unit_sensor_unlimbo_move_owner_limbo_and_overlap_use_native_callbacks() {
        let rules = rules();
        let mut sim = sim_with_map_authority();
        let first = sim
            .spawn_object_at_height("DEST", "Americans", 40, 30, 0, 0, &rules)
            .unwrap();
        let second = sim
            .spawn_object_at_height("DEST", "Americans", 40, 30, 0, 0, &rules)
            .unwrap();
        let americans = sim.substrate.entities.get(first).unwrap().owner();
        let soviet = sim.interner.intern("Soviet");
        assert!(sim.fog.has_sensor_for_house(americans, 33, 30));
        assert!(!sim.fog.has_sensor_for_house(americans, 48, 30));

        sim.techno_limbo_with_rules(first, &rules);
        assert!(
            sim.fog.has_sensor_for_house(americans, 33, 30),
            "the overlapping second deposit remains positive"
        );
        let counters = sim.fog.sensors_by_house().clone();
        sim.techno_limbo_with_rules(first, &rules);
        assert_eq!(
            sim.fog.sensors_by_house(),
            &counters,
            "repeated Limbo must not debit the second unit's positive coverage"
        );

        sim.substrate
            .entities
            .get_mut(second)
            .unwrap()
            .position
            .set_rx_for_test(50);
        sim.refresh_unit_sensor_at_per_cell(second, &rules, None);
        assert!(!sim.fog.has_sensor_for_house(americans, 33, 30));
        assert!(sim.fog.has_sensor_for_house(americans, 57, 30));

        sim.change_owner_with_rules(
            second,
            soviet,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(!sim.fog.has_sensor_for_house(americans, 57, 30));
        assert!(sim.fog.has_sensor_for_house(soviet, 57, 30));

        // FootLimbo4DB376 removes the live owner's current-coordinate circle.
        sim.techno_limbo_with_rules(second, &rules);
        assert!(!sim.fog.has_sensor_for_house(soviet, 57, 30));
    }

    /// A `BalloonHover=yes` Jumpjet's PerCell runs only at touchdown, so
    /// without the airborne re-stamp its `SensorsSight=` circle stays at the
    /// factory forever and enemy cloaked units are never sensed. Crossing
    /// cells must move the deposit, keep exactly one credit per cell, and
    /// leave touchdown idempotent.
    #[test]
    fn airborne_sensor_circle_follows_cell_changes_without_double_credit() {
        let rules = rules();
        let mut sim = sim_with_map_authority();
        let id = sim
            .spawn_object_at_height("JJSENSOR", "Americans", 20, 30, 0, 0, &rules)
            .unwrap();
        let owner = sim.substrate.entities.get(id).unwrap().owner();
        let index = |sim: &Simulation, x: u16| {
            (30 * usize::from(sim.fog.width()) + usize::from(x)) as usize
        };
        assert!(sim.fog.has_sensor_for_house(owner, 20, 30));
        assert!(sim.fog.has_sensor_for_house(owner, 13, 30));
        assert!(!sim.fog.has_sensor_for_house(owner, 40, 30));

        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .position
            .set_rx_for_test(40);
        sim.refresh_airborne_sensor_at_cell_change(id, &rules, None);
        assert!(
            !sim.fog.has_sensor_for_house(owner, 13, 30),
            "the unlimbo cell's circle must be removed"
        );
        assert!(
            sim.fog.has_sensor_for_house(owner, 40, 30),
            "the circle follows the flying unit"
        );
        assert_eq!(sim.fog.sensors_by_house()[&owner][index(&sim, 40)], 1);

        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .position
            .set_rx_for_test(50);
        sim.refresh_airborne_sensor_at_cell_change(id, &rules, None);
        // A repeated call in the same cell is a no-op, not another credit.
        sim.refresh_airborne_sensor_at_cell_change(id, &rules, None);
        assert_eq!(sim.fog.sensors_by_house()[&owner][index(&sim, 50)], 1);
        assert!(!sim.fog.has_sensor_for_house(owner, 13, 30));

        // A later touchdown's PerCell(2) must not add a second circle.
        sim.refresh_unit_sensor_at_per_cell(id, &rules, None);
        assert_eq!(sim.fog.sensors_by_house()[&owner][index(&sim, 50)], 1);

        // Limbo still removes the circle at the cell it now occupies.
        sim.techno_limbo_with_rules(id, &rules);
        assert!(!sim.fog.has_sensor_for_house(owner, 50, 30));
    }

    /// A unit flying on an installed Jumpjet, as a Magnetron lifts a
    /// Destroyer in the retail tests (`locomotor_lift_tests`), keeps gamemd's
    /// circle: a cell change in flight leaves it where it was, and the next
    /// PerCell(2) removes at +55C (`0x004D8611`), not where a ChangeOwner in
    /// high flight re-added it, so the new owner keeps that add beside the
    /// new cell's.
    #[test]
    fn a_lifted_unit_keeps_gamemds_sensor_circle() {
        let rules = rules();
        let mut sim = sim_with_map_authority();
        let ship = sim
            .spawn_object_at_height("DEST", "Americans", 20, 40, 0, 0, &rules)
            .unwrap();
        let entity = sim.substrate.entities.get_mut(ship).unwrap();
        let locomotor = entity.locomotor.as_mut().unwrap();
        assert!(locomotor.begin_piggyback(LocomotorKind::Jumpjet, 0));
        let americans = sim.substrate.entities.get(ship).unwrap().owner();
        let soviet = sim.interner.intern("Soviet");
        let move_to = |sim: &mut Simulation, x| {
            let entity = sim.substrate.entities.get_mut(ship).unwrap();
            entity.position.set_rx_for_test(x);
        };
        move_to(&mut sim, 23);
        sim.refresh_airborne_sensor_at_cell_change(ship, &rules, None);
        assert!(
            sim.fog.has_sensor_for_house(americans, 13, 40),
            "the circle stays around the spawn cell"
        );

        // In high flight, ChangeOwner keeps +55C at the spawn cell
        // (`0x004DBF37..0x004DBF53`) and re-adds the circle at the current one.
        let high = Some(4 * crate::util::lepton::LEPTONS_PER_LEVEL as i32);
        let entity = sim.substrate.entities.get_mut(ship).unwrap();
        entity.position.set_exact_z_leptons_for_test(high);
        sim.change_owner_with_rules(
            ship,
            soviet,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        move_to(&mut sim, 26);
        sim.refresh_unit_sensor_at_per_cell(ship, &rules, None);
        // (30,40) lies in the circles around x 23 and 26, not around +55C's 20.
        let index = 40 * usize::from(sim.fog.width()) + 30;
        assert_eq!(sim.fog.sensors_by_house()[&soviet][index], 2);
    }

    /// `RemoveSensorsAt @ 0x004DE940` takes the null cell (0,0) for the
    /// current one (`0x004DE975..0x004DE9C5`), so a PerCell(2) whose +55C
    /// still holds the constructor's (0,0) removes around where the unit now
    /// is, not around map cell (0,0).
    #[test]
    fn per_cell_from_the_null_cell_removes_at_the_current_cell() {
        let rules = rules();
        let mut sim = sim_with_map_authority();
        let ship = sim
            .spawn_object_at_height("DEST", "Americans", 20, 40, 0, 0, &rules)
            .unwrap();
        let entity = sim.substrate.entities.get_mut(ship).unwrap();
        *entity.navigation.neighbor_state_mut() = Default::default();
        entity.position.set_rx_for_test(23);
        let owner = entity.owner();
        sim.refresh_unit_sensor_at_per_cell(ship, &rules, None);
        // (20,40) lies in the circles around x 20 and 23: the remove around
        // 23 takes back the Unlimbo's add there before the PerCell add.
        let index = 40 * usize::from(sim.fog.width()) + 20;
        assert_eq!(sim.fog.sensors_by_house()[&owner][index], 1);
    }

    /// `FootClass::Unlimbo @ 0x004D7170` stamps the circle itself
    /// (`0x004D7300..0x004D7318`), so a unit put back on the map by any
    /// caller (a transport unload, a Squid letting go) senses at once, and a
    /// spawn stamps once, not twice.
    #[test]
    fn every_foot_unlimbo_stamps_its_sensor_circle_exactly_once() {
        let rules = rules();
        let mut sim = sim_with_map_authority();
        let id = sim
            .spawn_object_at_height("DEST", "Americans", 40, 30, 0, 0, &rules)
            .unwrap();
        let owner = sim.substrate.entities.get(id).unwrap().owner();
        let index = 30 * usize::from(sim.fog.width()) + 40;
        assert_eq!(sim.fog.sensors_by_house()[&owner][index], 1);
        sim.techno_limbo_with_rules(id, &rules);
        assert_eq!(sim.fog.sensors_by_house()[&owner][index], 0);

        let position = sim.substrate.entities.get(id).unwrap().position;
        let outcome = sim.try_reveal_entity_with_context(
            id,
            crate::sim::world::RevealRequest {
                position,
                placement: crate::sim::world::PlacementEvidence::EvaluateMark,
                logic_eligible: true,
            },
            crate::sim::world::UninitContext::new(&rules),
        );
        assert!(matches!(
            outcome,
            crate::sim::world::RevealOutcome::Revealed { .. }
        ));
        assert_eq!(sim.fog.sensors_by_house()[&owner][index], 1);
        assert!(sim.fog.has_sensor_for_house(owner, 33, 30));
    }

    /// A computer house's 2x2 NAPSIS read from a map's `[Structures]` at
    /// (40, 40), so its GetCoords cell is (41, 41), with its house's power
    /// already assessed full. Its Unlimbo under the placement scope queues
    /// Guard (`0x0044D6DC..0x0044D6F1`), so the owner's discovery opening
    /// (`0x00440E76` -> `0x0044D68A`) passes Is_Operational. A retail scenario
    /// read has no such assessment: the building's own drain joins its house at
    /// `0x00502B4A` while PowerOutput stays 0 until House Update, so a Powered
    /// sensor building stamps only if its first opening passes Is_Operational
    /// anyway, as a human one discovered by CellPUT before its own
    /// Added_To_Game does while its house has no other drain.
    fn map_placed_napsis(sim: &mut Simulation, rules: &RuleSet) -> u64 {
        for name in ["Soviet", "Americans"] {
            let house = sim.interner.intern(name);
            sim.register_house(crate::sim::house_state::HouseState::new(
                house, 0, None, false, 0, 10,
            ));
        }
        sim.spawn_object_at_height("NAPOWR", "Soviet", 30, 40, 0, 0, rules)
            .unwrap();
        crate::sim::world::assess_power_for_test(
            &mut sim.substrate.entities,
            &sim.interner,
            &mut sim.power_states,
            sim.session.binary_frame(),
            rules,
        );
        let napsis = MapEntity {
            owner: "Soviet".into(),
            type_id: "NAPSIS".into(),
            health: 256,
            cell_x: 40,
            cell_y: 40,
            facing: 0,
            category: EntityCategory::Structure,
            sub_cell: 0,
            veterancy: None,
            high: false,
            mission: None,
            recruitable_a: true,
            recruitable_b: true,
            group: -1,
            follows: None,
            structure_columns: Default::default(),
            structure_ai_sellable: false,
            structure_ai_repairable: false,
            structure_online: true,
            trigger_tag: None,
        };
        assert_eq!(sim.spawn_from_map(&[napsis], Some(rules)), 1);
        sim.entities()
            .values()
            .find(|entity| sim.interner.resolve(entity.type_ref()) == "NAPSIS")
            .unwrap()
            .stable_id()
    }

    /// `AddSensorArrayAt @ 0x00455820` and `AddDetectDisguiseAt @ 0x00455A80`
    /// refuse while Is_Operational (`0x004555D0`) sees Construction, which is
    /// the current mission when Mission_Construction opens the building
    /// (`0x00449AD4`). Limbo's removals (`0x004556D0`, `0x00455980`) read the
    /// type, not the add, and decrement without a clamp around the foundation
    /// centre (41, 41).
    // Ares hooks455828/4556E1/43FE69 replace these stock counter skews
    // (`ares_sensor_array_follows_power_and_removes_what_it_added`).
    #[test]
    fn napsis_construction_stamps_nothing_yet_limbo_still_debits_both_circles() {
        let rules = rules();
        let mut sim = sim_with_map_authority();
        sim.spawn_object_at_height("NAPOWR", "Soviet", 30, 40, 0, 0, &rules)
            .unwrap();
        let id = sim
            .spawn_object_limbo_at_height("NAPSIS", "Soviet", 40, 40, 0, 0, &rules)
            .unwrap();
        let owner = sim.substrate.entities.get(id).unwrap().owner();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .install_building_up(BuildingUp::completing_in_ticks(1, 0), 0);
        assert!(
            sim.reveal_constructed_object_at_height(
                id,
                40,
                40,
                0,
                0,
                crate::sim::world::PlacementEvidence::EvaluateMark,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .is_some()
        );
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        assert!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .building_art
                .actually_placed()
        );
        assert!(!sim.fog.has_sensor_for_house(owner, 41, 41));
        assert!(!sim.fog.detects_disguise_for_house(owner, 41, 41));

        sim.techno_limbo_with_rules(id, &rules);
        let row = 41 * usize::from(sim.fog.width());
        // `CloakRadiusInCells=` defaults to 20; `DetectDisguiseRange=15`.
        assert_eq!(sim.fog.sensors_by_house()[&owner][row + 60], -1);
        assert_eq!(sim.fog.sensors_by_house()[&owner][row + 61], 0);
        assert_eq!(sim.fog.disguise_detect_by_house()[&owner][row + 55], -1);
        assert_eq!(sim.fog.disguise_detect_by_house()[&owner][row + 56], 0);
    }

    /// ReadScenarioBuildings (`0x0044F820`) adds no circle of its own; the map
    /// building's one stamp is its discovery opening's, centred on GetCoords
    /// (`0x00447AC0`): the 2x2 foundation's centre cell (41, 41), not its
    /// north-west cell.
    /// Ares BuildingExt::UpdateSensorArray through the actual Building
    /// AI (hook43FE69) and Limbo: the array follows its power, removes the
    /// SensorsSight circle it added (hook4556E1), and an inactive array's
    /// Limbo debits nothing.
    #[test]
    fn ares_sensor_array_follows_power_and_removes_what_it_added() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = rules();
        let mut sim = sim_with_map_authority();
        let id = map_placed_napsis(&mut sim, &rules);
        let owner = sim.substrate.entities.get(id).unwrap().owner();
        let row = 41 * usize::from(sim.fog.width());
        let sensor = |sim: &Simulation, x: usize| {
            sim.fog
                .sensors_by_house()
                .get(&owner)
                .map_or(0, |cells| cells[row + x])
        };
        let counter = |sim: &Simulation| {
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .ares
                .sensor_array_counter
                .count()
        };
        assert_eq!((counter(&sim), sensor(&sim, 27)), (1, 1));
        let visit = |sim: &mut Simulation| {
            sim.object_ai_visit_one(
                id,
                Some(&rules),
                &mut crate::sim::world::ObjectAiCtx::default(),
            );
        };
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_building_online_for_test(false);
        visit(&mut sim);
        assert_eq!((counter(&sim), sensor(&sim, 27)), (0, 0));
        assert_eq!(sensor(&sim, 60), 0, "SensorsSight, not CloakRadiusInCells");
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_building_online_for_test(true);
        visit(&mut sim);
        assert_eq!((counter(&sim), sensor(&sim, 27)), (1, 1));
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_building_online_for_test(false);
        visit(&mut sim);
        sim.techno_limbo_with_rules(id, &rules);
        assert_eq!((sensor(&sim, 27), sensor(&sim, 60)), (0, 0));
    }

    #[test]
    fn map_placed_napsis_stamps_both_circles_once_around_its_foundation_centre() {
        let rules = rules();
        let mut sim = sim_with_map_authority();
        let id = map_placed_napsis(&mut sim, &rules);
        let owner = sim.substrate.entities.get(id).unwrap().owner();
        let width = usize::from(sim.fog.width());
        let row = 41 * width;
        let sensors = &sim.fog.sensors_by_house()[&owner];
        // `SensorsSight=15` spans x 27..=55 on the centre row.
        assert_eq!(sensors[row + 26], 0);
        assert_eq!(sensors[row + 27], 1);
        assert_eq!(sensors[row + 55], 1);
        assert_eq!(sensors[row + 56], 0);
        assert_eq!(sensors[55 * width + 41], 1);
        assert_eq!(sensors[56 * width + 41], 0);
        let disguise = &sim.fog.disguise_detect_by_house()[&owner];
        assert_eq!(disguise[row + 27], 1);
        assert_eq!(disguise[row + 55], 1);
        assert_eq!(disguise[row + 56], 0);
    }

    /// Capture, then sell, end to end — the permanent counter skew gamemd
    /// leaves behind, on BOTH planes.
    ///
    /// Adds credit `*(int *)(param_1[0x87] + 0x30)` at add time
    /// (`BuildingClass::AddSensorArrayAt @ 0x00455820`,
    /// `AddDetectDisguiseAt @ 0x00455A80`); `BuildingClass::ChangeOwner @
    /// 0x00448260` and the `TechnoClass::ChangeOwner @ 0x007014A0` it calls
    /// dispatch no sensor slot, and its `Place(captured)` at `0x00448CEF`
    /// skips the sensor arm (`0x00445FD0`), but `0x007014A0` does overwrite
    /// `+0x21C`; and Limbo's removes (`0x004556D0`, `0x00455980`) re-read
    /// `+0x21C` live. Net: the first owner keeps `SensorsSight=15` and
    /// `DetectDisguiseRange=15`, the captor takes `-1` over the
    /// `CloakRadiusInCells=20` sensor circle and over the 15-cell disguise
    /// circle.
    // Ares hooks455828/4556E1/43FE69 replace these stock counter skews
    // (`ares_sensor_array_follows_power_and_removes_what_it_added`).
    #[test]
    fn selling_a_captured_psychic_sensor_debits_the_captor_and_leaves_the_first_owner_detecting() {
        let rules = rules();
        let mut sim = sim_with_map_authority();
        let id = map_placed_napsis(&mut sim, &rules);
        let soviet = sim.substrate.entities.get(id).unwrap().owner();

        let americans = sim.interner.intern("Americans");
        sim.change_owner_with_rules(
            id,
            americans,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            sim.fog.has_sensor_for_house(soviet, 55, 41)
                && sim.fog.detects_disguise_for_house(soviet, 55, 41),
            "the capture moves neither circle off the first owner"
        );
        assert!(
            !sim.fog.has_sensor_for_house(americans, 55, 41)
                && !sim.fog.detects_disguise_for_house(americans, 55, 41),
            "nor grants the captor one"
        );
        sim.techno_limbo_with_rules(id, &rules);

        let row = 41 * usize::from(sim.fog.width());
        let inside = row + 55; // inside both the 15-cell add and the 20-cell remove
        let fringe = row + 56; // outside the add, inside the sensor remove only

        assert_eq!(
            sim.fog.sensors_by_house()[&soviet][inside],
            1,
            "the first owner's SensorsSight credit is never returned"
        );
        assert_eq!(
            sim.fog.sensors_by_house()[&americans][inside],
            -1,
            "0x004556D0 debits the live owner over CloakRadiusInCells"
        );
        assert_eq!(sim.fog.sensors_by_house()[&soviet][fringe], 0);
        assert_eq!(
            sim.fog.sensors_by_house()[&americans][fringe],
            -1,
            "the asymmetric remove radius reaches past the add circle too"
        );
        assert!(
            sim.fog.has_sensor_for_house(soviet, 55, 41),
            "the first owner keeps submarine detection over ground it no longer owns"
        );
        assert!(!sim.fog.has_sensor_for_house(americans, 55, 41));

        assert_eq!(sim.fog.disguise_detect_by_house()[&soviet][inside], 1);
        assert_eq!(
            sim.fog.disguise_detect_by_house()[&americans][inside],
            -1,
            "the disguise circle is symmetric in radius but not in house"
        );
        assert!(sim.fog.detects_disguise_for_house(soviet, 55, 41));
        assert!(
            !sim.fog.detects_disguise_for_house(americans, 55, 41),
            "a later NAPSIS the captor owns here needs two increments to see again"
        );
    }

    #[test]
    fn sensor_callbacks_use_firstobject_order_and_unit_vs_building_remove_gates() {
        let rules = rules();
        let mut sim = sim_with_map_authority();
        let older = sim
            .spawn_object_at_height("TGT", "Soviet", 40, 30, 0, 0, &rules)
            .unwrap();
        let newer = sim
            .spawn_object_at_height("TGT", "Soviet", 40, 30, 0, 0, &rules)
            .unwrap();
        let soviet = sim.substrate.entities.get(older).unwrap().owner();
        let detector = sim.interner.intern("Americans");
        // CORRECTION: this used to reveal the residents' own cell to their own
        // house, on the reading that `CellClass::IsVisibleToHouse @ 0x004870B0`
        // meant cell visibility. It is the `CloakedByHouses` bit, whose only
        // writers sit in `BuildingClass::UpdateGapGenerator_Tick` behind
        // `CloakGenerator=`, so the vt+0x420 cloak arm is dormant in stock YR.
        // The FirstObject dispatch ORDER is what this test owns, and it is
        // observable from the resident callbacks alone.
        sim.fog.mark_visible_for_owner(soviet, 40, 30);
        for id in [older, newer] {
            sim.substrate
                .update_cloak(id, |cloak| cloak.set_state_for_test(0));
        }

        let added = resident_callbacks(|| {
            apply_sensor_add(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.session,
                &mut sim.fog,
                &mut sim.lifecycle_outputs,
                &sim.houses,
                detector,
                (40, 30),
                1,
                None,
            )
        });
        assert_eq!(
            added,
            vec![newer, older],
            "non-Buildings prepend to FirstObject"
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(newer)
                .unwrap()
                .cloak()
                .unwrap()
                .state(),
            0,
            "no CloakGenerator field means the vt+0x420 cloak arm never fires"
        );
        assert!(
            sim.sound_events.is_empty(),
            "a dormant cloak arm emits no CloakSound"
        );

        for id in [older, newer] {
            sim.substrate
                .update_cloak(id, |cloak| cloak.set_state_for_test(0));
        }
        let removed = resident_callbacks(|| {
            apply_unit_sensor_remove(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.session,
                &mut sim.fog,
                &mut sim.lifecycle_outputs,
                &sim.houses,
                detector,
                (40, 30),
                1,
                None,
            )
        });
        assert_eq!(removed, vec![newer, older]);
        assert!(sim.sound_events.is_empty());
        assert!(
            resident_callbacks(|| {
                apply_unit_sensor_remove(
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &sim.session,
                    &mut sim.fog,
                    &mut sim.lifecycle_outputs,
                    &sim.houses,
                    detector,
                    (40, 30),
                    1,
                    None,
                )
            })
            .is_empty(),
            "unit RemoveSensorsAt skips decrement and callbacks at nonpositive pre-count"
        );
        assert!(sim.sound_events.is_empty());

        let building_removed = resident_callbacks(|| {
            apply_building_sensor_remove(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.session,
                &mut sim.fog,
                &mut sim.lifecycle_outputs,
                &sim.houses,
                detector,
                (40, 30),
                1,
                None,
            )
        });
        assert_eq!(building_removed, vec![newer, older]);
        let index = 30 * usize::from(sim.fog.width()) + 40;
        assert_eq!(
            sim.fog.sensors_by_house()[&detector][index],
            -1,
            "BuildingClass removal is unconditional and signed"
        );
    }

    #[test]
    fn authored_and_runtime_units_outside_the_playfield_place_without_membership() {
        let rules = rules();
        let mut sim = sim_with_map_authority();
        let bounds = sim.playfield_bounds().unwrap();
        let inside = (0u16..64)
            .flat_map(|ry| (0u16..64).map(move |rx| (rx, ry)))
            .find(|&(rx, ry)| bounds.contains_height_aware_packed(rx.into(), ry.into(), 0, 0))
            .expect("mode-one inside cell");
        let outside = (0u16..64)
            .flat_map(|ry| (0u16..64).map(move |rx| (rx, ry)))
            .find(|&(rx, ry)| !bounds.contains_height_aware_packed(rx.into(), ry.into(), 0, 0))
            .expect("mode-one outside cell");
        sim.spawn_from_map(
            &[
                MapEntity {
                    owner: "Soviet".into(),
                    type_id: "SUB".into(),
                    health: 256,
                    cell_x: inside.0,
                    cell_y: inside.1,
                    facing: 0,
                    category: EntityCategory::Unit,
                    sub_cell: 0,
                    veterancy: Some(0),
                    high: false,
                    mission: None,
                    recruitable_a: true,
                    recruitable_b: true,
                    group: -1,
                    follows: None,
                    structure_columns: Default::default(),
                    structure_ai_sellable: false,
                    structure_ai_repairable: false,
                    structure_online: true,
                    trigger_tag: None,
                },
                MapEntity {
                    owner: "Soviet".into(),
                    type_id: "SUB".into(),
                    health: 256,
                    cell_x: outside.0,
                    cell_y: outside.1,
                    facing: 0,
                    category: EntityCategory::Unit,
                    sub_cell: 0,
                    veterancy: Some(0),
                    high: false,
                    mission: None,
                    recruitable_a: true,
                    recruitable_b: true,
                    group: -1,
                    follows: None,
                    structure_columns: Default::default(),
                    structure_ai_sellable: false,
                    structure_ai_repairable: false,
                    structure_online: true,
                    trigger_tag: None,
                },
            ],
            Some(&rules),
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .cloak()
                .unwrap()
                .state(),
            0
        );
        // ReadScenario/FullInit keep A8E7AC nonzero through authored
        // readers, so Object5F4F1B skips the ordinary class gate. The
        // successful Techno6F6CFE tail still establishes mode-one membership.
        let authored_outside = sim.substrate.entities.get(2).unwrap();
        assert!(!authored_outside.in_playfield());
        assert!(!authored_outside.lifecycle.in_limbo());
        assert!(authored_outside.lifecycle.cell_marked());

        let inside = sim
            .spawn_object_at_height("SUB", "Soviet", inside.0, inside.1, 0, 0, &rules)
            .unwrap();
        let outside =
            sim.spawn_object_at_height("SUB", "Soviet", outside.0, outside.1, 0, 0, &rules);
        assert_eq!(
            sim.substrate
                .entities
                .get(inside)
                .unwrap()
                .cloak()
                .unwrap()
                .state(),
            0
        );
        // No Unlimbo layer refuses on the playfield (Techno `0x006F6CA0`,
        // Object `0x005F4EC0`), so the runtime Unit places outside it like
        // the authored one. This map-less fixture skips class admission; with
        // terrain, a Unit whose +3D5 is clear also passes its Can_Enter_Cell
        // boundary test (`0x0073F37B`).
        let outside = sim.substrate.entities.get(outside.unwrap()).unwrap();
        assert!(!outside.in_playfield());
        assert!(outside.lifecycle.cell_marked());
    }
}
