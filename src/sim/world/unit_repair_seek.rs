//! `UnitClass::AI @ 0x007360C0`'s repair seek (`0x0073671F..0x00736817`):
//! on every 16th frame a computer house's damaged vehicle standing guard
//! drives to the nearest of its House's UnitRepair stations that answers its
//! CAN_LOAD, after archiving its own Cell as the post to return to.
//!
//! The station search is `0x00455DD0`. It admits any nonzero CAN_LOAD
//! answer, not only ROGER: a Naval Yard answers a land vehicle NEGATORY
//! (`0x0043C3F3`), so a damaged computer tank near its own Naval Yard takes
//! that yard as its station. Ares 3.0 (`1005CB50`, hook `0x455E4C`) asks only
//! a bay of the unit's own Naval kind that is no aircraft pad, and takes only
//! ROGER; Fix Original Gameplay Bugs plays the ROGER half only.
//!
//! The separate `UnitClass::Mission_Repair @ 0x00740EF0` handler, also
//! accepted by the map placement reader, uses the retained `[General]
//! `RepairBay=` list. It establishes contact before handing off to Enter;
//! the existing docking service owns movement, payment, healing and release.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::object_location;
#[cfg(all(test, tests_sim_world_t_z))]
use crate::sim::radio::transmit;
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
use crate::util::native_x87::{X87Chop53, distance_3d_leptons, sqrt_approx_f32};

#[cfg(all(test, tests_sim_world_t_z))]
use super::Simulation;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::ext_modules::module_claims;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_base::house_unit_repair_stations;
use std::ops::ControlFlow;

/// The rest of `UnitClass::Mission_Repair @ 0x00740EF0` with no accepted
/// HELLO, after its world caller applied the idle entry the handler left
/// ([`unit_mission_repair`]): the current mission's unjittered
/// rate.
pub(crate) fn unit_mission_repair_rate(entities: &EntityStore, id: u64, rules: &RuleSet) -> i32 {
    let mission = entities
        .mission(id)
        .and_then(|mission| mission.current().known());
    rules
        .mission_control
        .rate_frames(mission.unwrap_or(MissionType::Repair))
}

/// `0x00455DD0`'s reach, `ftol(CellDiagonal * 20.0)`
/// (`0x00455E03..0x00455E1C`). CellDiagonal is Sqrt_Approx of `2 * 256²`
/// (static initializer `0x0043AF40`, stored as a double), and 20.0 is the
/// double at `0x007E44C8`.
fn unit_repair_reach() -> i32 {
    let diagonal = sqrt_approx_f32(X87Chop53::load_i32(2 * 256 * 256))
        .and_then(X87Chop53::load_f32)
        .expect("Sqrt_Approx of a finite square is finite");
    X87Chop53::ftol_i32_low_masked(X87Chop53::mul(diagonal, X87Chop53::load_i32(20)))
}

/// `UnitClass::Mission_Repair @ 0x00740EF0`: find a free RepairBay,
/// introduce the Unit by HELLO, then queue Enter without commencing it.
/// An accepted HELLO answers one frame (`Break`). Otherwise the handler
/// goes on in its world caller (`Continue`): a bay found only by the wide
/// scan leaves Enter_Idle_Mode(0,1) for it
/// ([`CallFollowUp::Idle`](crate::sim::world::CallFollowUp::Idle)), which
/// it applies before it takes the current mission's unjittered rate
/// ([`unit_mission_repair_rate`]). The existing Enter and depot
/// service owners drive, repair and release the Unit after this handoff.
/// This handler never assigns a destination: a map-authored Repair with
/// none waits in Enter after establishing contact, as the native radio
/// and Enter bodies do. A destination-bearing order supplies that leg.
pub(crate) fn unit_mission_repair(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    id: u64,
    rules: &RuleSet,
) -> ControlFlow<i32> {
    use crate::sim::miner::miner_system::find_docking_bay;

    let bay = find_docking_bay(
        playfield_bounds,
        playfield_size_height,
        &mut *substrate,
        interner,
        production,
        terrain_objects,
        session,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        zone_grid,
        terrain,
        ares_tunnels,
        rules,
        id,
        &rules.repair_bay_types,
        false,
        false,
    );
    crate::sim::miner::miner_system::unit_ai_clear_harvesting(&mut *substrate, id);
    if let Some(bay) = bay {
        if crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            bay,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
        ) == RadioResponse::Roger
        {
            let _ = mission_queue_exact(
                &substrate.occupancy,
                &mut substrate.entities,
                &mut substrate.miners,
                interner,
                houses,
                terrain,
                session.binary_frame(),
                id,
                MissionId::from_known(MissionType::Enter),
                0,
                session.binary_frame(),
                &LiveReadyInputProvider { rules },
            );
            return ControlFlow::Break(1);
        }
    } else if find_docking_bay(
        playfield_bounds,
        playfield_size_height,
        &mut *substrate,
        interner,
        production,
        terrain_objects,
        session,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        zone_grid,
        terrain,
        ares_tunnels,
        rules,
        id,
        &rules.repair_bay_types,
        true,
        false,
    )
    .is_some()
    {
        substrate.call_follow_ups.idle(id);
    }
    ControlFlow::Continue(())
}

/// `UnitClass::AI`'s repair seek (`0x0073671F..0x00736817`), right after
/// its second Ready/Commence. On a frame whose counter is a multiple of
/// 16, a Unit on Guard (5) or AreaGuard (0xB) with nothing queued, whose
/// House no human controls (`0x0050B730`), below its type's Strength,
/// with no ArchiveTarget unless on AreaGuard, and neither `Harvester=`
/// (`+0xE0E`) nor `Weeder=` (`+0xE0F`), looks for a station
/// ([`Self::nearest_unit_repair_station`]). With one, it archives its
/// own Cell when it has no ArchiveTarget (`0x0070C610`), queues Enter
/// without commencing (vt+0x1E8(7, 0)), drops its Target (vt+0x3C8) and
/// takes the station as its destination (vt+0x480(station, 1)).
pub(crate) fn unit_ai_seek_repair(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    map: &WorldMap,
    ares_tunnels: &AresTunnels,
    ext_modules: &ExtModules,
    id: u64,
    rules: &RuleSet,
) {
    if session.binary_frame() & 0xF != 0 {
        return;
    }
    let Some((slot, unit)) = substrate.entities.get_in_hot_slot(id) else {
        return;
    };
    let mission = substrate.entities.mission_at(slot);
    let current = mission.current();
    let area_guard = current == MissionId::from_known(MissionType::AreaGuard);
    if unit.category() != EntityCategory::Unit
        || !(area_guard || current == MissionId::from_known(MissionType::Guard))
        || houses
            .get(&unit.owner())
            .is_none_or(|house| {
                house.is_controlled_by_human(session.rule_policy())
                    // The commander assigns the bay, mechanic and waiting
                    // position. A second seek every 16 frames sends everyone
                    // back to a busy depot, even after explicit withdrawal.
                    || (house.commander_controls_units(rules)
                        && house.ai_rules(rules).vera_brain_tuning()
                            .is_some_and(|tuning| tuning.next_gen))
            })
        // A house whose `Forces` a Wasm module claims (RFC 0001 6i).
        || module_claims(houses, ext_modules, unit.owner(), vera20k_wasm_ext_abi::DOMAIN_FORCES)
        || mission.queued() != MissionId::NONE
    {
        return;
    }
    let Some(object) = interner.object_type(unit.type_ref(), rules) else {
        return;
    };
    if substrate.entities.health_at(slot).current() >= object.strength
        || (unit.archive_target().is_some() && !area_guard)
        || object.harvester
        || object.weeder
    {
        return;
    }
    let Some(station) = nearest_unit_repair_station(
        &mut *substrate,
        interner,
        terrain_objects,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        map.resolved_terrain.as_ref(),
        ares_tunnels,
        session.binary_frame(),
        id,
        rules,
    ) else {
        return;
    };
    let Some(unit) = substrate.entities.get_mut(id) else {
        return;
    };
    if unit.archive_target().is_none() {
        let post = TargetKind::Cell(unit.position.rx(), unit.position.ry());
        unit.set_archive_target(Some(post));
    }
    let now = session.binary_frame();
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.miners,
        interner,
        houses,
        map.resolved_terrain.as_ref(),
        session.binary_frame(),
        id,
        MissionId::from_known(MissionType::Enter),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
    let _ = crate::sim::mission::authority::leave_target_represented(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        None,
        rules,
        false,
    );
    let _ = crate::sim::mission::authority::leave_destination_represented(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        Some(NavTargetRef::object(station)),
        rules,
        false,
    );
}

/// `0x00455DD0`: of the House's UnitRepair stations
/// ([`Self::house_unit_repair_stations`]), in list order, the first
/// strictly nearest one that answers the Unit's CAN_LOAD (vt+0x278(0x0F))
/// with anything but silence and lies nearer than [`unit_repair_reach`].
/// The distance is between the two Locations (`+0x9C`), `(dx²+dz²)+dy²`
/// through Sqrt_Approx and ftol (`0x00455E5D..0x00455EBF`).
fn nearest_unit_repair_station(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<u64> {
    let owner = substrate.entities.get(id)?.owner();
    let reach = unit_repair_reach();
    let mut best = None;
    let mut best_distance = i32::MAX;
    for station in house_unit_repair_stations(&substrate.entities, interner, houses, owner, rules) {
        // Ares 3.0 HouseClass_FindRepairBay (1005CB50, hook 0x455E4C):
        // a BalloonHover unit, a bay of the other Naval kind, an
        // aircraft factory, a helipad, or a hover pad without
        // `SeparateAircraft=` is passed over without the query.
        if rules.ares()
            && !ares_repair_bay_accepts(&substrate.entities, interner, id, station, rules)
        {
            continue;
        }
        let answer = crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            resolved_terrain,
            binary_frame,
            &mut *lifecycle_test_events,
            id,
            station,
            crate::sim::radio::RadioMessage::CanEnter,
            crate::sim::radio::RadioPayload::default(),
            rules,
        );
        // 1005CB50 also takes only ROGER; the original any answer. Fix
        // Original Gameplay Bugs plays this half without Ares.
        if answer == RadioResponse::None
            || rules.repair_seek_takes_only_roger() && answer != RadioResponse::Roger
        {
            continue;
        }
        let (Some((unit, unit_status)), Some((building, building_status))) = (
            substrate.entities.get_with_status(id),
            substrate.entities.get_with_status(station),
        ) else {
            continue;
        };
        let terrain = resolved_terrain;
        let from = object_location(unit, unit_status.on_bridge(), terrain);
        let to = object_location(building, building_status.on_bridge(), terrain);
        let distance = distance_3d_leptons([to.x, to.z, to.y], [from.x, from.z, from.y]);
        if distance < best_distance && distance < reach {
            best_distance = distance;
            best = Some(station);
        }
    }
    best
}

/// The type tests of `HouseClass_FindRepairBay @ 1005CB50` (Ares 3.0,
/// hook 0x455E4C) ahead of the CAN_LOAD query: the unit is not
/// `BalloonHover=` (UnitType `+0xD6A`), the bay's `Naval=` matches the
/// unit's (`+0xCCE`), and the bay is no aircraft factory (`Factory=` RTTI
/// 3, `+0xEB8`), no `Helipad=` (`+0x16CB`) and no `HoverPad=` (`+0x154E`)
/// unless `[General] SeparateAircraft=yes`.
fn ares_repair_bay_accepts(
    entities: &EntityStore,
    interner: &StringInterner,
    unit: u64,
    bay: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(unit), Some(bay)) = (
        entities
            .get(unit)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules)),
        entities
            .get(bay)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules)),
    ) else {
        return false;
    };
    !(unit.balloon_hover
        || bay.naval != unit.naval
        || bay.factory_rtti() == 3
        || bay.helipad
        || bay.hover_pad && !rules.general.separate_aircraft)
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "unit_repair_seek_tests.rs"]
mod tests;
