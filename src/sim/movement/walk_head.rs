//! Walk75C240 retained head and Infantry5217C0/521850 raw subcell leaves.
//! The raw bits and mark-time house are canonical; no later occupancy rebuild
//! reconstructs the history from the path or a changed terrain layer.
use super::ground_pose;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::deploy::infantry_pending_deploy_stop_callback;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::movement::mech::mech_set_head;
use crate::sim::movement::track_host::leave_crate_pickup;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::trace_lifecycle_for_test;
use crate::sim::{
    components::DriveCoord,
    intern::InternedId,
    occupancy::{RawCellKey, RawCellOccupationGrid, infantry_raw_occupation_mask},
    pathfinding::PathGrid,
};
use crate::util::fixed_math::SimFixed;

pub(crate) fn selected_head(
    input: DriveCoord,
    slot: u8,
    input_ground_z: i32,
    bridge: bool,
) -> DriveCoord {
    head_at_surface(
        input,
        slot,
        ground_pose::z_at_height(input_ground_z, 0, bridge),
    )
}

pub(super) fn head_at_surface(input: DriveCoord, slot: u8, z: i32) -> DriveCoord {
    let (x, y) = crate::util::lepton::subcell_offset(slot);
    DriveCoord {
        x: (input.x & !255).wrapping_add(x),
        y: (input.y & !255).wrapping_add(y),
        z,
    }
}

pub(crate) fn raw_at(
    raw: &mut RawCellOccupationGrid,
    owner: InternedId,
    coord: DriveCoord,
    put: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    fallback: Option<&PathGrid>,
) {
    let (key, layer, mask) = raw_receiver(coord, put, terrain, fallback);
    raw.write_occupant(key, layer, mask, Some(owner), put);
}

/// The Cell, plane and sub-cell bit an infantryman's Mark (`put`) or Clear
/// at `coord` writes ([`raw_at`]).
pub(super) fn raw_receiver(
    coord: DriveCoord,
    put: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    fallback: Option<&PathGrid>,
) -> (RawCellKey, super::locomotor::MovementLayer, u8) {
    let cell = ((coord.x / 256) as u16, (coord.y / 256) as u16);
    // The native leaves select the Cell before ground height and raw plane.
    let identity = terrain.map(|t| t.native_cell_identity((cell.0 as i16, cell.1 as i16)));
    let key = terrain
        .zip(identity)
        .map_or(RawCellKey::Real(cell.0, cell.1), |(t, c)| {
            RawCellKey::from_native(t, c)
        });
    let deck_surface =
        ground_pose::ground_surface_z_at([coord.x, coord.y], true, terrain, fallback)
            .unwrap_or_else(|| ground_pose::z_at_height(coord.z, 0, true));
    let structural = terrain.zip(identity).map_or_else(
        || {
            fallback
                .and_then(|g| g.cell(cell.0, cell.1))
                .is_some_and(|c| c.bridge_deck_level_if_any().is_some())
        },
        |(t, c)| t.native_cell_flags(c) & 0x100 != 0,
    );
    let deck = coord.z >= deck_surface && (!put || structural);
    let mask = infantry_raw_occupation_mask(
        SimFixed::from_num(coord.x % 256),
        SimFixed::from_num(coord.y % 256),
    );
    let layer = if deck {
        super::locomotor::MovementLayer::Bridge
    } else {
        super::locomotor::MovementLayer::Ground
    };
    if let Some(deck) = RawCellKey::elevated(terrain, cell, coord.z, put) {
        return (deck, super::locomotor::MovementLayer::Bridge, mask);
    }
    (key, layer, mask)
}

/// The ground-plane Marks the infantry on the map hold, one per man, for
/// [`RawCellOccupationGrid::rebuild_infantry_counts`] after a load: each
/// infantryman out of Limbo (and not in a tube) holds his Mark where his
/// locomotor's Limbo would clear it. Fly and Rocket hold none; Jumpjet holds a
/// mark only when grounded or landing-latched; Teleport marks its resolved
/// destination when set. A falling man holds one only at the head of a step
/// Scatter started in the air (`0x0051D478`), not at that of a step he was
/// taking on a bridge deck when it fell.
pub(crate) fn infantry_ground_raw_marks(
    entities: &crate::sim::entity_store::EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    fallback: Option<&PathGrid>,
) -> Vec<RawCellKey> {
    use crate::rules::locomotor_type::LocomotorKind;
    entities
        .values_of_category(crate::map::entities::EntityCategory::Infantry)
        .filter_map(|entity| {
            let in_tube = entities.active_tube(entity.stable_id()).is_some();
            let (_, status) = entities.get_with_status(entity.stable_id())?;
            let falling = entity.is_falling_down();
            if status.in_limbo()
                || in_tube
                || (falling && super::foot_coordinate::stored_head(entity).is_none())
            {
                return None;
            }
            let loco = entity.locomotor.as_ref()?;
            let current = super::foot_coordinate::current_coordinate(entity);
            let coord = match loco.active_kind() {
                LocomotorKind::Fly | LocomotorKind::Rocket => return None,
                LocomotorKind::Jumpjet => {
                    let runtime = loco.jumpjet_runtime()?;
                    let head = runtime.coordinate(current);
                    if head == super::foot_coordinate::NULL_COORD
                        || (runtime.phase() != 0 && !runtime.landing_latched())
                    {
                        return None;
                    }
                    head
                }
                LocomotorKind::Teleport => {
                    if crate::sim::occupancy::cell_list_layer_for_entity(entity, status, terrain)
                        .is_none()
                    {
                        return None;
                    }
                    super::foot_coordinate::head_or_current(
                        loco.teleport_runtime()
                            .and_then(|runtime| runtime.resolved_destination()),
                        current,
                    )
                }
                _ => {
                    if crate::sim::occupancy::cell_list_layer_for_entity(entity, status, terrain)
                        .is_none()
                    {
                        return None;
                    }
                    super::foot_coordinate::head_or_current(
                        super::foot_coordinate::stored_head(entity),
                        current,
                    )
                }
            };
            // As his Clear would, by height alone: the deck may be gone.
            let (key, layer, _) = raw_receiver(coord, !falling, terrain, fallback);
            (layer == super::locomotor::MovementLayer::Ground).then_some(key)
        })
        .collect()
}

/// Successful fresh-head tail75BC2A..75BCBD. Facing+4C is75AE00 ->
/// FacingClass4C9300; owner+544 is4D3710. These owners are independent from
/// the physical movement adapter and the later Infantry Doing consumer.
pub(super) fn finish_fresh_head(
    entity: &mut crate::sim::game_entity::GameEntity,
    object_alive: bool,
    body_facing: &mut super::FacingClass,
    native_frame: u32,
) -> bool {
    let Some(loco) = entity.locomotor.as_mut() else {
        return false;
    };
    let mech = loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech;
    if !mech && loco.active_kind() != crate::rules::locomotor_type::LocomotorKind::Walk {
        return false;
    }
    let Some(head) = loco.step_head() else {
        return false;
    };
    loco.begin_walk_motion();
    if object_alive {
        let current = super::ground_pose::position_world_coord(&entity.position);
        let facing = crate::util::direction_tables::facing16_from_delta(
            head.x.wrapping_sub(current.x),
            head.y.wrapping_sub(current.y),
        );
        if mech {
            // Mech 5B10F7..5B111C sets the target and waits for its hull.
            super::drive_do_turn(body_facing, facing, native_frame);
            if body_facing.is_rotating(native_frame) {
                return true;
            }
        } else {
            super::locomotor_turn::walk_do_turn(body_facing, facing, native_frame);
        }
        entity
            .foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
        //75BC36's dead-owner exit bypasses75BCB2 and retains the exact byte.
        // Native controls: foot_scold_latch.json dead_fresh_head rows.
        entity.navigation.path_runtime_mut().clear_scold_latch();
    }
    true
}

/// Foot4DB260's first Limbo invokes ILocomotion+9C(0). Walk75CA30
/// queries the retained head (75AC00 falls back to current XYZ) and calls
/// Infantry+F4. It does not retire the stored head; the Lock (+0xB0,
/// `LocomotorState::walk_lock`) that follows it does. Repeated Limbo skips
/// this destructive raw clear, including when another walker reused it.
pub(crate) fn release_walk_occupation_before_foot_limbo(
    raw_occupation: &mut crate::sim::occupancy::RawCellOccupationGrid,
    entities: &crate::sim::entity_store::EntityStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let Some((owner, coord)) = entities.get_with_status(id).and_then(|(e, status)| {
        if status.in_limbo() {
            return None;
        }
        let loco = e.locomotor.as_ref()?;
        if loco.active_kind() != crate::rules::locomotor_type::LocomotorKind::Walk {
            return None;
        }
        Some((
            e.owner(),
            loco.step_head()
                .unwrap_or_else(|| super::ground_pose::position_world_coord(&e.position)),
        ))
    }) else {
        return;
    };
    raw_at(
        &mut *raw_occupation,
        owner,
        coord,
        false,
        terrain,
        path_grid,
    );
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        crate::sim::world::LifecycleTestEvent::RawOccupationCleared,
    );
}

/// Walk FindSubCellDest (`0x0075C240`), the one port for its three
/// callers: ProcessMovement's fresh head (`0x0075BC1A`) and arrival
/// (`0x0075BE18`, a null request) and Force_Immediate_Destination
/// (`0x0075AE5D`). [`select_step_head_at`], then the crate question on a
/// stored head (`0x0075C565..0x0075C5A6`), left for the world
/// ([`crate::sim::movement::track_host::leave_crate_pickup`]); then the Mark
/// tail ([`commit_walk_head`]).
pub(crate) fn walk_find_sub_cell_dest(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    id: u64,
    request: Option<DriveCoord>,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Result<bool, String> {
    if substrate
        .entities
        .get(id)
        .and_then(|a| a.locomotor.as_ref())
        .is_some_and(|l| l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech)
    {
        return mech_set_head(
            playfield_bounds,
            playfield_size_height,
            substrate,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            id,
            request,
            rules,
            registry,
        );
    }
    let grid = path_grid_slot.as_deref();
    let selection = select_step_head_at(
        &mut substrate.entities,
        &substrate.slave_managers,
        id,
        &substrate.occupancy,
        &mut substrate.raw_cell_occupation,
        resolved_terrain.as_ref(),
        grid,
        rules,
        interner,
        &mut *rng,
        request,
    );
    if let StepHead::Done(answer) = selection {
        return Ok(answer);
    }
    let head = substrate
        .entities
        .get(id)
        .and_then(|actor| actor.locomotor.as_ref())
        .and_then(|loco| loco.step_head())
        .ok_or("Walk head vanished before its crate question")?;
    // 0x0075C565..0x0075C5A6: the crate question, left for the world
    // (sim-scale deviation: native's false answer outside limbo reset the
    // head, and a dead owner then answered 0 without the Mark tail).
    leave_crate_pickup(
        playfield_bounds,
        playfield_size_height,
        &mut substrate.call_follow_ups,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        overlays,
        id,
        super::foot_path::coord_cell(head),
        registry,
    );
    Ok(commit_walk_head(
        &substrate.entities,
        id,
        &mut substrate.raw_cell_occupation,
        resolved_terrain.as_ref(),
        grid,
    ))
}

/// The Foot's Locomotor (`+0x674`) Force_Immediate_Destination
/// (ILocomotion +0x78). Walk's (`0x0075AE30`) reads its IsMoving byte
/// (+0x30), runs [`walk_find_sub_cell_dest`] on `coord` (`None` is
/// the null coordinate) and then, with both its head and its destination
/// null, clears IsMoving and calls the owner's +0x54C when the byte had
/// been set (`0x0075AE5B..0x0075AE9A`). Mech (0x005B01A0) stores all three supplied
/// coordinate words in its head. The other installed classes have the base no-op.
///
/// It leaves what its callees leave (`CallFollowUp`: FindSubCellDest's
/// crate pickup, the +0x54C callback's) for its world caller, which
/// applies them when its call returns. Sim-scale deviation: a crate at
/// the forced spot is picked up after the IsMoving clear and the +0x54C
/// callback, not before them (the crate deviation: when the host's world
/// caller returns).
pub(crate) fn foot_force_immediate_destination(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut crate::sim::rng::SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    coord: Option<DriveCoord>,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Result<(), String> {
    if let Some(loco) = substrate
        .entities
        .get_mut_if(id, |actor| {
            actor.locomotor.as_ref().is_some_and(|loco| {
                loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech
            })
        })
        .and_then(|actor| actor.locomotor.as_mut())
    {
        loco.set_step_head(coord.filter(|c| *c != super::foot_coordinate::NULL_COORD));
        return Ok(());
    }
    let Some(was_moving) = substrate
        .entities
        .get(id)
        .and_then(|actor| actor.locomotor.as_ref())
        .and_then(|loco| loco.walk_is_moving())
    else {
        return Ok(());
    };
    walk_find_sub_cell_dest(
        playfield_bounds,
        playfield_size_height,
        &mut *substrate,
        &*interner,
        &mut *rng,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        id,
        coord,
        rules,
        registry,
    )?;
    let Some(loco) = substrate
        .entities
        .get_mut(id)
        .and_then(|actor| actor.locomotor.as_mut())
    else {
        return Ok(());
    };
    if loco.step_head().is_none() && loco.walk_destination().is_none() {
        // With no head, a null MoveTo writes only IsMoving.
        loco.set_walk_destination(None);
        if was_moving {
            infantry_pending_deploy_stop_callback(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &mut *substrate,
                &mut *interner,
                terrain_objects,
                session,
                debug_tools,
                &mut *rng,
                fog,
                alliances,
                &mut *lifecycle_test_events,
                &mut *sounds,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                triggers,
                id,
                rules,
            )?;
        }
    }
    Ok(())
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn dead_fresh_head_preserves_native_scold_byte() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/foot_scold_latch.json",
        ))
        .unwrap();
        let mut checked = 0;
        for row in corpus["paid_tails"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["case"] == "dead_fresh_head")
        {
            let mut actor =
                crate::sim::game_entity::GameEntity::test_default(1, "E1", "Owner", 9, 10);
            actor.locomotor = Some(super::super::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Walk,
            ));
            actor
                .locomotor
                .as_mut()
                .unwrap()
                .set_step_head(Some(DriveCoord::cell(10, 10, 0)));
            actor
                .foot_speed
                .set_speed_fraction(SimFixed::from_num(0.75));
            actor
                .navigation
                .path_runtime_mut()
                .set_scold_latch_for_test(row["supplied_byte"].as_u64().unwrap() as u8);
            let mut body_facing = super::super::FacingClass::default();
            let body_before = body_facing;
            assert!(finish_fresh_head(&mut actor, false, &mut body_facing, 100));
            assert_eq!(
                u64::from(actor.navigation.path_runtime().scold_latch_raw()),
                row["final_byte"].as_u64().unwrap()
            );
            assert_eq!(
                actor.locomotor.as_ref().unwrap().walk_animation_moving(),
                Some(row["motion"] == 1)
            );
            assert_eq!(
                actor.foot_speed.applied_fraction(),
                SimFixed::from_num(row["speed_fraction"].as_f64().unwrap())
            );
            assert_eq!(body_facing, body_before, "a dead owner turns nothing");
            checked += 1;
        }
        assert_eq!(checked, 3);
    }

    #[test]
    fn slave_priority_reserves_head_through_live_master_occupation_without_rng() {
        use super::super::locomotor::{LocomotorState, MovementLayer};
        use crate::map::entities::EntityCategory;
        use crate::rules::{ini_parser::IniFile, locomotor_type::LocomotorKind, ruleset::RuleSet};
        use crate::sim::{
            entity_store::EntityStore,
            game_entity::GameEntity,
            intern::StringInterner,
            occupancy::{CellListInsertion, OccupancyGrid},
            slave_manager::SlaveManager,
        };
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=MASTER\n[MASTER]\nFoundation=1x1\n[InfantryTypes]\n0=SLAV\n",
        ))
        .unwrap();
        let mut interner = StringInterner::new();
        let owner = interner.intern("Owner");
        let mut entities = EntityStore::new();
        let mut master = GameEntity::test_default_of_category(
            1,
            "MASTER",
            "Owner",
            4,
            4,
            EntityCategory::Structure,
        );
        master.set_owner_for_test(owner);
        master.set_type_ref_for_test(interner.intern("MASTER"));
        let slav = interner.intern("SLAV");
        // An existing manager that does not hold the slave refuses it.
        let mut slave_managers = crate::sim::slave_manager::SlaveManagerStore::default();
        slave_managers.install_record_for_test(1, SlaveManager::new(slav, [None; 0], 0, 0, 0));
        entities.insert(master);
        let mut slave = GameEntity::test_default(2, "SLAV", "Owner", 3, 4);
        slave.set_owner_for_test(owner);
        slave.set_type_ref_for_test(interner.intern("SLAV"));
        slave.set_category_for_test(EntityCategory::Infantry);
        slave.position.set_sub_x_for_test(SimFixed::from_num(192));
        slave.position.set_sub_y_for_test(SimFixed::from_num(64));
        slave.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
        slave
            .navigation
            .set_path_replay_for_test(crate::sim::components::FootPathQueue::for_test(
                vec![2],
                0,
                Some((3, 4)),
            ));
        slave.set_slave_for_test(crate::sim::slave_manager::SlaveLink::for_test(
            Some(1),
            Vec::new(),
        ));
        let current = super::super::ground_pose::position_world_coord(&slave.position);
        entities.insert(slave);
        let terrain = ResolvedTerrainGrid::from_cells(
            8,
            8,
            (0..8)
                .flat_map(|y| {
                    (0..8).map(move |x| {
                        crate::sim::world::common_raw_test_terrain_cell(x, y, 0, false)
                    })
                })
                .collect(),
        );
        let mut occupancy = OccupancyGrid::default();
        occupancy.add(
            4,
            4,
            1,
            MovementLayer::Ground,
            None,
            CellListInsertion::AppendBuilding,
        );
        let mut raw = RawCellOccupationGrid::default();
        raw.mark_ground(4, 4, 0x40);
        raw_at(&mut raw, owner, current, true, Some(&terrain), None);
        let mut rng = crate::sim::rng::SimRng::new(31);
        let rng_before = rng.logical_state();
        assert!(!prepare_step_head(
            &mut entities,
            &slave_managers,
            2,
            &occupancy,
            &mut raw,
            Some(&terrain),
            None,
            Some(&rules),
            &interner,
            &mut rng
        ));
        assert_eq!(
            raw.ground_bits(3, 4) & 0x1c,
            4,
            "failed selection restores the cleared current slot"
        );
        slave_managers.install_record_for_test(1, SlaveManager::new(slav, [Some(2)], 0, 0, 0));
        assert!(prepare_step_head(
            &mut entities,
            &slave_managers,
            2,
            &occupancy,
            &mut raw,
            Some(&terrain),
            None,
            Some(&rules),
            &interner,
            &mut rng
        ));
        assert_eq!(
            entities
                .get(2)
                .unwrap()
                .locomotor
                .as_ref()
                .unwrap()
                .step_head(),
            Some(DriveCoord {
                x: 4 * 256 + 192,
                y: 4 * 256 + 64,
                z: 0
            })
        );
        assert_eq!(raw.ground_bits(3, 4) & 0x1c, 0);
        assert_eq!(raw.ground_infantry_owner(3, 4), None);
        assert_eq!(raw.ground_bits(4, 4), 0x44);
        assert_eq!(raw.ground_infantry_owner(4, 4), Some(owner));
        assert_eq!(
            rng.logical_state(),
            rng_before,
            "priority skips placement RNG"
        );
    }

    fn coord(v: &serde_json::Value) -> DriveCoord {
        DriveCoord {
            x: v[0].as_i64().unwrap() as i32,
            y: v[1].as_i64().unwrap() as i32,
            z: v[2].as_i64().unwrap() as i32,
        }
    }

    #[test]
    fn placement_and_raw_history_match_original_infantry_bodies() {
        let data: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/walk_head_occupation.json",
        ))
        .unwrap();
        let selections = data["selection"].as_array().unwrap();
        assert_eq!(selections.len(), 176);
        let mut terrain = ResolvedTerrainGrid::from_cells(
            11,
            11,
            (0..11)
                .flat_map(|y| {
                    (0..11).map(move |x| {
                        crate::sim::world::common_raw_test_terrain_cell(x, y, 0, false)
                    })
                })
                .collect(),
        );
        let c = terrain.cell_mut_for_test(10, 10).unwrap();
        c.level = 2;
        c.slope_type = 1;
        for row in selections {
            let i = &row["input"];
            let out = &row["output"];
            let input = coord(&i["input"]);
            let bridge = i["bridge"].as_bool().unwrap();
            let ground = i["ground"].as_u64().unwrap() as u8;
            let deck = i["deck"].as_u64().unwrap() as u8;
            let mut raw = RawCellOccupationGrid::default();
            raw.mark_ground(10, 10, ground);
            raw.mark_deck(10, 10, deck);
            let mut rng = crate::sim::rng::SimRng::new(i["seed"].as_u64().unwrap());
            let layer = if bridge {
                super::super::locomotor::MovementLayer::Bridge
            } else {
                super::super::locomotor::MovementLayer::Ground
            };
            let slot = super::super::bump_crush::place_infantry_in_native_cell(
                &raw,
                RawCellKey::Real(10, 10),
                layer,
                input,
                i["priority"].as_bool().unwrap(),
                super::super::bump_crush::GroundGate::Recorded(i["gate"] == 2),
                &mut rng,
            );
            let z = super::super::ground_pose::ground_surface_z_at(
                [input.x, input.y],
                false,
                Some(&terrain),
                None,
            )
            .unwrap();
            let actual = slot.map(|s| selected_head(input, s, z, bridge));
            let expected = coord(&out["head"]);
            let expected = (expected != DriveCoord { x: 0, y: 0, z: 0 }).then_some(expected);
            assert_eq!(actual, expected, "{i}");
            assert_eq!(
                rng.logical_view().index_a,
                out["random_indices"][0].as_i64().unwrap() as i32,
                "{i}"
            );
            assert_eq!(
                rng.logical_view().index_b,
                out["random_indices"][1].as_i64().unwrap() as i32,
                "{i}"
            );
        }
        let rows = data["raw"].as_array().unwrap();
        assert_eq!(rows.len(), 160);
        for row in rows {
            let i = &row["input"];
            let out = &row["output"];
            terrain
                .cell_mut_for_test(10, 10)
                .unwrap()
                .bridge_facts
                .raw_flags = if i["structural"].as_bool().unwrap() {
                0x100
            } else {
                0
            };
            let mut raw = RawCellOccupationGrid::default();
            raw.mark_ground_infantry_for_test(
                10,
                10,
                i["ground"].as_u64().unwrap() as u8,
                InternedId::from_index(41),
            );
            raw.mark_deck_infantry_for_test(
                10,
                10,
                i["deck"].as_u64().unwrap() as u8,
                InternedId::from_index(42),
            );
            raw_at(
                &mut raw,
                InternedId::from_index(i["owner"].as_u64().unwrap() as u32),
                coord(&i["input"]),
                i["put"].as_bool().unwrap(),
                Some(&terrain),
                None,
            );
            assert_eq!(
                raw.ground_bits(10, 10),
                out["ground"].as_u64().unwrap() as u8,
                "{i}"
            );
            assert_eq!(
                raw.deck_bits(10, 10),
                out["deck"].as_u64().unwrap() as u8,
                "{i}"
            );
            for (index, layer) in [
                crate::sim::movement::locomotor::MovementLayer::Ground,
                crate::sim::movement::locomotor::MovementLayer::Bridge,
            ]
            .into_iter()
            .enumerate()
            {
                let expected = out["owners"][index].as_u64().unwrap() as u32;
                assert_eq!(
                    raw.occupant_at(RawCellKey::Real(10, 10), layer).1,
                    (expected != u32::MAX).then(|| InternedId::from_index(expected)),
                    "{i}"
                );
            }
        }
    }

    fn assert_native_rng(rng: &crate::sim::rng::SimRng, hex: &str) {
        let bytes: Vec<u8> = hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        let word = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        let view = rng.logical_view();
        assert_eq!(view.disabled, bytes[0]);
        // Native padding bytes1..3 have no Rust state authority.
        assert_eq!(view.index_a, word(4) as i32);
        assert_eq!(view.index_b, word(8) as i32);
        let expected: Vec<u32> = (0..250).map(|i| word(12 + i * 4)).collect();
        assert_eq!(view.words, expected.as_slice());
    }

    #[test]
    fn fresh_walk_head_effects_and_rng_match_original_process() {
        use crate::sim::{
            components::{FootPathQueue, NavTargetRef},
            entity_store::EntityStore,
            game_entity::GameEntity,
            intern::StringInterner,
            mission::{MissionId, state::MissionTestFixture},
            occupancy::OccupancyGrid,
        };
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/walk_first_step.json",
        ))
        .unwrap();
        let terrain = ResolvedTerrainGrid::from_cells(
            11,
            11,
            (0..11)
                .flat_map(|y| {
                    (0..11).map(move |x| {
                        let mut cell =
                            crate::sim::world::common_raw_test_terrain_cell(x, y, 2, false);
                        cell.slope_type = 1;
                        cell
                    })
                })
                .collect(),
        );
        for row in corpus["ready_path"].as_array().unwrap() {
            let input = &row["input"];
            let mut entity = GameEntity::test_default(1, "E1", "Owner", 9, 10);
            entity.set_category_for_test(crate::map::entities::EntityCategory::Infantry);
            let mut hot = crate::sim::entity_store::HotRow::default();
            if input["infantry_constructor_facing"]
                .as_bool()
                .unwrap_or(false)
            {
                // Infantry default turn rate (127).
                hot.configure_body_facing_rot(entity.category(), 0);
            } else {
                // Retain the older corpus's explicitly supplied rate0 owner.
                *hot.body_facing_mut() = super::super::FacingClass::new(0, 0);
            }
            entity.set_owner_for_test(InternedId::from_index(41));
            entity
                .position
                .set_sub_x_for_test(SimFixed::from_num(input["sub"][0].as_i64().unwrap()));
            entity
                .position
                .set_sub_y_for_test(SimFixed::from_num(input["sub"][1].as_i64().unwrap()));
            entity.position.set_exact_z_leptons_for_test(Some(260));
            entity.locomotor = Some(super::super::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Walk,
            ));
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .set_walk_destination(Some(DriveCoord {
                    x: 2688,
                    y: 2688,
                    z: 260,
                }));
            hot.mission_mut_for_test().apply_test_fixture(MissionTestFixture {
                current: MissionId::from_raw(input["mission"].as_i64().unwrap_or(1) as i32),
                queued: MissionId::NONE,
                suspended: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
            });
            entity
                .navigation
                .set_path_replay_for_test(FootPathQueue::for_test(
                    vec![2, 3, 4, 5],
                    0,
                    Some((9, 8)),
                ));
            if input["nav"].as_bool().unwrap_or(true) {
                entity
                    .navigation
                    .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 10, ry: 10 }));
            }
            let current = super::super::ground_pose::position_world_coord(&entity.position);
            let mut raw = RawCellOccupationGrid::default();
            raw_at(
                &mut raw,
                entity.owner(),
                current,
                true,
                Some(&terrain),
                None,
            );
            assert_eq!(
                raw.ground_bits(9, 10),
                row["initial_raw"].as_u64().unwrap() as u8
            );
            let mut entities = EntityStore::new();
            entities.insert_with_hot_for_test(entity, hot);
            let slave_managers = crate::sim::slave_manager::SlaveManagerStore::default();
            let mut rng = crate::sim::rng::SimRng::new(input["seed"].as_u64().unwrap_or(31));
            assert_native_rng(&rng, row["rng_before"].as_str().unwrap());
            assert!(prepare_step_head(
                &mut entities,
                &slave_managers,
                1,
                &OccupancyGrid::default(),
                &mut raw,
                Some(&terrain),
                None,
                None,
                &StringInterner::new(),
                &mut rng
            ));
            let alive = entities.is_object_alive(1);
            let (entity, body_facing) = entities.get_mut_with_body_facing(1).unwrap();
            assert!(finish_fresh_head(entity, alive, body_facing, 100));
            assert_eq!(
                super::super::ground_pose::position_world_coord(&entity.position),
                coord(&row["current"])
            );
            assert_eq!(
                entity.locomotor.as_ref().unwrap().step_head(),
                Some(coord(&row["head"]))
            );
            assert_eq!(
                entity.locomotor.as_ref().unwrap().walk_animation_moving(),
                Some(row["motion"] == 1)
            );
            assert_eq!(serde_json::to_value(*body_facing).unwrap(), row["facing"]);
            assert_eq!(
                entity.foot_speed.applied_fraction(),
                SimFixed::from_num(row["speed_fraction"].as_f64().unwrap())
            );
            assert_eq!(
                entity.navigation.path_replay().directions(),
                vec![2, 3, 4, 5]
            );
            assert_eq!(
                entity.navigation.path_replay().reference_cell(),
                Some((9, 8))
            );
            assert_eq!(
                raw.ground_bits(9, 10),
                row["current_raw"].as_u64().unwrap() as u8
            );
            assert_eq!(
                raw.ground_bits(10, 10),
                row["head_raw"].as_u64().unwrap() as u8
            );
            assert_native_rng(&rng, row["rng_after"].as_str().unwrap());
        }
        for row in corpus["completed_queue"].as_array().unwrap() {
            let mut queue = FootPathQueue::for_test(
                row["before"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_i64().unwrap() as u8)
                    .collect(),
                0,
                Some((9, 8)),
            );
            super::super::path_markers::consume_walk_path_replay(&mut queue);
            let expected: Vec<u8> = row["after"]
                .as_array()
                .unwrap()
                .iter()
                .take(23)
                .map(|v| v.as_i64().unwrap() as u8)
                .collect();
            assert_eq!(
                &queue.directions()[usize::from(queue.cursor())..],
                expected.as_slice()
            );
            assert_eq!(queue.reference_cell(), Some((9, 8)));
            assert_eq!(
                queue.remaining_directions().is_empty(),
                row["invalidated"].as_bool().unwrap()
            );
        }
    }

    #[test]
    fn releasing_last_walk_slot_clears_only_its_plane_owner() {
        let mut raw = RawCellOccupationGrid::default();
        let owner = InternedId::from_index(1);
        let other = InternedId::from_index(2);
        let coord = DriveCoord {
            x: 3 * 256 + 192,
            y: 4 * 256 + 64,
            z: 0,
        };
        raw_at(&mut raw, owner, coord, true, None, None);
        raw.mark_ground_infantry_for_test(3, 4, 8, other);
        raw.mark_deck_infantry_for_test(3, 4, 4, owner);
        raw_at(&mut raw, owner, coord, false, None, None);
        assert_eq!(raw.ground_bits(3, 4), 8);
        assert_eq!(raw.ground_infantry_owner(3, 4), Some(other));
        raw_at(
            &mut raw,
            other,
            DriveCoord {
                x: 3 * 256 + 64,
                y: 4 * 256 + 192,
                z: 0,
            },
            false,
            None,
            None,
        );
        assert_eq!(raw.ground_infantry_owner(3, 4), None);
        assert_eq!(raw.deck_bits(3, 4), 4);
    }

    /// A Force_Immediate_Destination that cannot be seated drops the held
    /// head: FindSubCellDest stores PlaceInfantryInCell's answer as the head
    /// (`0x0075C541..0x0075C562`), here the empty coordinate for a cell with
    /// a vehicle, and Marks the Foot's own coordinate.
    #[test]
    fn a_force_refused_its_spot_drops_the_held_head() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\nSpeed=4\n\
                 Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::test_flat_ground_grid(16),
        );
        let id = sim
            .spawn_object("E1", "Americans", 6, 5, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .set_step_head(Some(DriveCoord {
                x: 7 * 256 + 64,
                y: 5 * 256 + 64,
                z: 0,
            }));
        sim.substrate.raw_cell_occupation.mark_ground(7, 5, 0x20);
        foot_force_immediate_destination(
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
            &sim.trigger_runtime,
            id,
            Some(DriveCoord::cell(7, 5, 0)),
            &rules,
            None,
        )
        .unwrap();
        let actor = sim.substrate.entities.get(id).unwrap();
        assert_eq!(actor.locomotor.as_ref().unwrap().step_head(), None);
    }
}

/// Test adapter over [`prepare_step_head_at`]: the prospective coordinate is
/// the Foot+5E0 head word's neighbour (Walk 0x0075B5A7), as the admission
/// request reads it. Pre-head CanEnter75B690 remains the caller's
/// responsibility.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn prepare_step_head(
    entities: &mut crate::sim::entity_store::EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    id: u64,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    raw: &mut RawCellOccupationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
) -> bool {
    use crate::rules::locomotor_type::LocomotorKind;
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(loco) = entity.locomotor.as_ref() else {
        return true;
    };
    if loco.active_kind() != LocomotorKind::Walk || loco.step_head().is_some() {
        return true;
    }
    let Some(&direction) = entity
        .navigation
        .path_replay()
        .remaining_directions()
        .first()
    else {
        return true;
    };
    let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[usize::from(direction & 7)];
    let current = super::ground_pose::position_world_coord(&entity.position);
    let input = DriveCoord {
        x: current.x.wrapping_add(dx * 256),
        y: current.y.wrapping_add(dy * 256),
        z: current.z,
    };
    prepare_step_head_at(
        entities, slave_managers, id, occupancy, raw, terrain, grid, rules, interner, rng,
        input,
    )
}

/// The chooser's answer up to its crate question (`0x0075C56C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StepHead {
    /// A Walk head is stored (`+0x28`) and awaits the crate question and
    /// [`commit_walk_head`].
    Pending,
    /// The chooser already answered: a non-Walk locomotor, a null request, or
    /// a failed subcell selection that restored the Foot's own raw occupation.
    Done(bool),
}

/// Walk FindSubCellDest (`0x0075C240`) up to its crate question. The retained
/// head's raw bits, else the Foot's own, are cleared first (`0x0075C2A0`). A
/// null request stores no head and takes the Mark tail at once
/// (`0x0075C2C6..0x0075C2DF` -> `0x0075C5C5`); any other request is placed
/// through the priority corridor and PlaceInfantryInCell and stored. The
/// crate question (`CellClass::PickupCrate @ 0x00481A00` at `0x0075C56C`) and
/// the Mark tail ([`commit_walk_head`]) follow in
/// [`crate::sim::world::Simulation::walk_find_sub_cell_dest`].
pub(super) fn select_step_head_at(
    entities: &mut crate::sim::entity_store::EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    id: u64,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    raw: &mut RawCellOccupationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    input: Option<DriveCoord>,
) -> StepHead {
    use super::locomotor::MovementLayer;
    use crate::map::entities::EntityCategory;
    use crate::rules::locomotor_type::LocomotorKind;
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return StepHead::Done(false);
    };
    let status = hot.status();
    let entity_mission = hot.mission();
    let Some(loco) = entity.locomotor.as_ref() else {
        return StepHead::Done(true);
    };
    if loco.active_kind() != LocomotorKind::Walk {
        return StepHead::Done(true);
    }
    let owner = entity.owner();
    let current = super::ground_pose::position_world_coord(&entity.position);
    //75C25A..75C2A0 clears the retained head, else current; even a failed
    //chooser restores current raw at75C62A.
    raw_at(
        raw,
        owner,
        loco.step_head().unwrap_or(current),
        false,
        terrain,
        grid,
    );
    let Some(input) = input else {
        if let Some(loco) = entities.get_mut(id).and_then(|e| e.locomotor.as_mut()) {
            loco.set_step_head(None);
        }
        return StepHead::Done(commit_walk_head(entities, id, raw, terrain, grid));
    };
    let next = ((input.x / 256) as u16, (input.y / 256) as u16);
    let mut priority = false;
    // RESIDUAL: 0x0075C2F3..0x0075C333 ask Get_Mission (0x005B3040: current,
    // else queued); this reads current. They differ only while current is
    // NONE with one of these missions queued, before the first Commence
    // (rare): native already grants the target cell's priority, VERA waits.
    if [7, 8, 9, 11, 25].contains(&entity_mission.current().raw()) {
        let target = match entity.navigation.nav_com() {
            Some(crate::sim::components::NavTargetRef::Object { id }) => entities.get(id),
            _ => None,
        };
        if let Some(target) = target {
            priority = match target.category() {
                EntityCategory::Unit | EntityCategory::Aircraft => {
                    let c = super::ground_pose::position_world_coord(&target.position);
                    ((c.x / 256) as i16, (c.y / 256) as i16)
                        == ((input.x / 256) as i16, (input.y / 256) as i16)
                }
                EntityCategory::Structure => {
                    let cell = terrain.map_or(next, |t| {
                        let cell = t
                            .native_cell_identity(((input.x / 256) as i16, (input.y / 256) as i16));
                        let c = t.native_cell_coord(cell);
                        (c.0 as u16, c.1 as u16)
                    });
                    occupancy.first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
                        == Some(target.stable_id())
                }
                EntityCategory::Infantry => false,
            };
        }
    }
    //75C434 still executes when the ordinary target already granted
    //priority. Its map lookups cannot be elided by boolean short-circuit.
    if let Some(terrain) = terrain {
        let query = crate::sim::slave_deposit::SlaveDepositQuery {
            entities,
            slave_managers,
            occupancy,
            terrain,
            rules,
            interner,
        };
        let slave_priority = query.walk_priority(id, input);
        priority |= slave_priority;
    }
    //75C4C8 reloads input Cell after the complete priority corridor.
    let (structural, raw_key, corrected_deck) = terrain.map_or_else(
        || {
            (
                grid.and_then(|g| g.cell(next.0, next.1))
                    .is_some_and(|c| c.bridge_structural),
                RawCellKey::Real(next.0, next.1),
                None,
            )
        },
        |t| {
            let selected = t.native_cell_identity(((input.x / 256) as i16, (input.y / 256) as i16));
            (
                t.native_cell_flags(selected) & 0x100 != 0,
                RawCellKey::from_native(t, selected),
                ground_pose::corrected_deck_z(t, selected),
            )
        },
    );
    let elevated = RawCellKey::elevated(terrain, next, current.z, true);
    let raw_key = elevated.unwrap_or(raw_key);
    let corrected_deck = elevated.map(|_| current.z).or(corrected_deck);
    let sample_ground = || {
        ground_pose::ground_surface_z_at([input.x, input.y], false, terrain, grid)
            .unwrap_or(current.z)
    };
    let bridge = structural && {
        let ground = sample_ground();
        if let Some(deck) = corrected_deck {
            // Walk75C4C8's stock threshold assumes a four-level gap. Follow
            // the nearer surface of a corrected Cell and retain the current
            // layer when the elevations are equally close.
            match current.z.abs_diff(deck).cmp(&current.z.abs_diff(ground)) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Equal => status.on_bridge(),
                std::cmp::Ordering::Greater => false,
            }
        } else {
            current.z > ground.wrapping_add(312)
        }
    };
    let layer = if bridge {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let gate = super::bump_crush::GroundGate::Live {
        occupancy,
        entities,
        rules,
        interner,
    };
    //75C541..75C562 stores PlaceInfantryInCell's answer as the head; a
    //failed placement answers the empty coordinate, so the head is dropped
    //and 75C5C5 Marks current.
    let Some(slot) = super::bump_crush::place_infantry_in_native_cell(
        raw, raw_key, layer, input, priority, gate, rng,
    ) else {
        if let Some(loco) = entities.get_mut(id).and_then(|e| e.locomotor.as_mut()) {
            loco.set_step_head(None);
        }
        raw_at(raw, owner, current, true, terrain, grid);
        return StepHead::Done(false);
    };
    let head = if let Some(deck) = corrected_deck.filter(|_| bridge) {
        head_at_surface(input, slot, deck)
    } else {
        selected_head(input, slot, sample_ground(), bridge)
    };
    let Some(loco) = entities.get_mut(id).and_then(|e| e.locomotor.as_mut()) else {
        return StepHead::Done(false);
    };
    loco.set_step_head(Some(head));
    StepHead::Pending
}

/// `0x0075C5C5..0x0075C638`: the chooser's tail after the crate question. A
/// retained head is Marked (`vt+0xF0`, raw PUT) and the chooser answers 1; a
/// head reset to the dummy coordinate Marks the Foot's own XYZ instead and
/// answers 0, which the caller treats as a failed subcell selection.
pub(super) fn commit_walk_head(
    entities: &crate::sim::entity_store::EntityStore,
    id: u64,
    raw: &mut RawCellOccupationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let owner = entity.owner();
    match entity.locomotor.as_ref().and_then(|loco| loco.step_head()) {
        Some(head) => {
            raw_at(raw, owner, head, true, terrain, grid);
            true
        }
        None => {
            let current = super::ground_pose::position_world_coord(&entity.position);
            raw_at(raw, owner, current, true, terrain, grid);
            false
        }
    }
}

/// [`select_step_head_at`] then [`commit_walk_head`] with no crate on the
/// head: the test adapters' complete chooser. Production asks the crate
/// question between the two ([`walk_find_sub_cell_dest`]).
#[cfg(any(test, feature = "test-support"))]
pub(super) fn prepare_step_head_at(
    entities: &mut crate::sim::entity_store::EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    id: u64,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    raw: &mut RawCellOccupationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    input: DriveCoord,
) -> bool {
    match select_step_head_at(
        entities,
        slave_managers,
        id,
        occupancy,
        raw,
        terrain,
        grid,
        rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
        interner,
        rng,
        Some(input),
    ) {
        StepHead::Pending => commit_walk_head(entities, id, raw, terrain, grid),
        StepHead::Done(answer) => answer,
    }
}
