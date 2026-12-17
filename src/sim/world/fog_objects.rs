//! Native cell fog stamps and the frozen building-picture lifecycle.
//!
//! FogState owns stamps, live draw suppression and immutable records. The
//! live object keeps simulating; only a later reveal removes its saved image.

#[cfg(all(test, tests_sim_world_c_o))]
use super::Simulation;
use super::UninitContext;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::sim::anim_class::AnimStore;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::{CellObjectMember, entity_occupancy_cells};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::vision::{FoggedDrawKind, FoggedDrawRecord, FrozenBuilding};
use crate::sim::world::FrameChannel;
use crate::sim::world::LifecycleOutput;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cell_content::cell_objects;
use crate::sim::world::cell_content::next_cell_object;
use crate::sim::world::world_commands::object_deselect;

/// `CellClass::FogCell @ 0x00486A70`: eight height-admitted diagonal
/// cells; stamp before visiting the ground list, so IsAllFogged457A10
/// freezes a building only after its entire foundation has been stamped.
pub(crate) fn fog_cell(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    anims: &AnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    viewer: InternedId,
    cell: (u16, u16),
    mut context: UninitContext<'_>,
) {
    if !session.game_options().fog_of_war {
        return;
    }
    for rung in 0..8i16 {
        let candidate = {
            let Some(terrain) = context.terrain().or(resolved_terrain) else {
                return;
            };
            let cells = NativeCellQuery::canonical(terrain);
            let identity = cells.lookup((
                (cell.0 as i16).wrapping_add(rung),
                (cell.1 as i16).wrapping_add(rung),
            ));
            let level = i16::from(cells.ground_fields(identity).0 as i8);
            if level < 2 * rung - 1 || level > 2 * rung + 1 {
                continue;
            }
            let coord = cells.coord(identity);
            let candidate = (coord.0 as u16, coord.1 as u16);
            if fog.is_cell_object_fogged(viewer, candidate, Some(&cells)) {
                continue;
            }
            fog.set_cell_object_fogged(viewer, candidate, Some(&cells), true);
            candidate
        };
        let mut member =
            cell_objects(occupancy, terrain_objects, candidate, MovementLayer::Ground).next();
        while let Some(current) = member {
            if let CellObjectMember::Entity(id) = current {
                match entities.get(id).map(|entity| entity.category()) {
                    Some(EntityCategory::Structure) => {
                        freeze_building_in_fog(
                            entities,
                            anims,
                            interner,
                            type_tech_levels,
                            session,
                            fog,
                            lifecycle_outputs,
                            resolved_terrain,
                            viewer,
                            id,
                            true,
                            context.reborrow(),
                        );
                    }
                    Some(
                        EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft,
                    ) => {
                        deselect_fogged_object(entities, session, lifecycle_outputs, viewer, id);
                    }
                    _ => {}
                }
            }
            // FogCell486BA4 reads NextObject after the virtual call.
            member = next_cell_object(
                playfield_bounds,
                playfield_size_height,
                occupancy,
                &*entities,
                terrain_objects,
                resolved_terrain,
                current,
            );
        }
    }
}

/// `BuildingClass::FreezeInFog @ 0x00457AA0`, with IsAllFogged457A10's
/// admission. All foundation vectors share one record; no RNG or object
/// ID allocation occurs in FoggedObject4D0EF0.
pub(super) fn freeze_building_in_fog(
    entities: &mut EntityStore,
    anims: &AnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    viewer: InternedId,
    id: u64,
    visible: bool,
    context: UninitContext<'_>,
) {
    let Some((slot, entity)) = entities.get_in_hot_slot(id) else {
        return;
    };
    let footprint = entity_occupancy_cells(entity);
    let Some(terrain) = context.terrain().or(resolved_terrain) else {
        return;
    };
    let cells = NativeCellQuery::canonical(terrain);
    if !fog.all_cells_object_fogged(viewer, footprint.iter().copied(), Some(&cells)) {
        return;
    }
    let rules = context.rules();
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let location = position_world_coord(&entity.position);
    let origin = cells.lookup_world(location.x, location.y);
    let slots = *entity.building_art.anim_slots();
    let mut records = vec![FoggedDrawRecord {
        kind: FoggedDrawKind::Building,
        type_ref: entity.type_ref(),
        frame: crate::sim::building_art::current_body_frame(
            entity,
            entities.health_at(slot),
            entities.mission_at(slot),
            entities.stage_at(slot).value(),
            object,
            rules,
            type_tech_levels.get(object),
        ),
        no_zshape: object.firestorm_wall
            || (object.laser_fence && matches!(entity.building_body_state(), Some(8 | 12))),
        z_adjust: 0,
    }];
    for anim in slots.into_iter().flatten().filter_map(|id| anims.get(id)) {
        let start = rules
            .art()
            .anim_runtime_config(interner.resolve(anim.type_id()))
            .map_or(0, |config| config.start);
        records.push(FoggedDrawRecord {
            kind: FoggedDrawKind::Animation,
            type_ref: anim.type_id(),
            frame: anim.runtime().current_frame.wrapping_add(start),
            no_zshape: false,
            z_adjust: anim.z_adjust(),
        });
    }
    let drawing = FrozenBuilding {
        owner: entity.owner(),
        location,
        level: i32::from(cells.ground_fields(origin).0 as i8),
        // FogCell486B5A calls virtual80 (Is1x1WithUndeploy), then
        // 486B68 hides a building faded out (+6ED == 15).
        visible: visible && !object.is_1x1_with_undeploy() && entity.building_cloak_stage() != 15,
        records,
    };
    deselect_fogged_object(entities, session, lifecycle_outputs, viewer, id);
    fog.set_object_fogged(viewer, id, true);
    for anim in slots.into_iter().flatten() {
        fog.set_object_fogged(viewer, anim, true);
    }
    fog.insert_frozen_building(viewer, id, footprint, drawing);
}

/// `CellClass::CleanFog @ 0x00486BF0` visits seven diagonals (unlike
/// FogCell's eight), clears their stamp and deletes shared snapshots in
/// reverse cell-vector order through ClearFoggedObjects486C50.
pub(crate) fn clean_fog(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    viewer: InternedId,
    cell: (u16, u16),
    context: UninitContext<'_>,
) {
    // Native reveal callers admit CleanFog only for Scenario FogOfWar.
    if !session.game_options().fog_of_war {
        return;
    }
    fog.note_shared_write();
    for rung in 0..7i16 {
        let candidate = {
            let Some(terrain) = context.terrain().or(resolved_terrain) else {
                return;
            };
            let cells = NativeCellQuery::canonical(terrain);
            let identity = cells.lookup((
                (cell.0 as i16).wrapping_add(rung),
                (cell.1 as i16).wrapping_add(rung),
            ));
            let level = i16::from(cells.ground_fields(identity).0 as i8);
            if level < 2 * rung - 1 || level > 2 * rung + 1 {
                continue;
            }
            let coord = cells.coord(identity);
            let candidate = (coord.0 as u16, coord.1 as u16);
            fog.set_cell_object_fogged(viewer, candidate, Some(&cells), false);
            candidate
        };
        for record in fog.clear_fogged_objects_at(viewer, candidate.0, candidate.1) {
            let Some(drawing) = record.drawing else {
                continue;
            };
            // FoggedObject destructor4D17D2 looks up the CURRENT ground
            // building at saved XYZ. It never follows the old source ID.
            let current = {
                let terrain = context.terrain().or(resolved_terrain).unwrap();
                let cells = NativeCellQuery::canonical(terrain);
                let identity = cells.lookup_world(drawing.location.x, drawing.location.y);
                let coord = cells.coord(identity);
                occupancy.first_building_on_layer(
                    coord.0 as u16,
                    coord.1 as u16,
                    MovementLayer::Ground,
                )
            };
            if let Some(id) = current {
                fog.set_object_fogged(viewer, id, false);
                if let Some(entity) = entities.get(id) {
                    for anim in entity.building_art.anim_slots().iter().flatten() {
                        fog.set_object_fogged(viewer, *anim, false);
                    }
                }
            }
        }
    }
}

/// ObjectClass::Deselect5F44A0, called by FogCell486B9E and
/// FreezeInFog457AC4. The app's selection ledger consumes the retained
/// selection bit; FollowReleased carries Deselect5F4503's camera release.
/// The original Building, Unit, Infantry and Aircraft vtable+150 entries
/// all hold5F44A0 (7E400C,7F5DC0,7EB1A8,7E23F4).
fn deselect_fogged_object(
    entities: &mut EntityStore,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    viewer: InternedId,
    id: u64,
) {
    if session.current_house() != Some(viewer) {
        return;
    }
    object_deselect(entities, lifecycle_outputs, id);
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::FrameEffects;

    fn world() -> (Simulation, RuleSet, InternedId) {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[BuildingTypes]\n0=DEPOT\n[DEPOT]\nStrength=100\nImage=DEPOT\n[InfantryTypes]\n0=SCOUT\n[SCOUT]\nStrength=100\nSight=4\n"),
            &IniFile::from_str("[DEPOT]\nFoundation=2x2\n"),
        )
        .unwrap();
        let mut sim = Simulation::with_seed(31);
        crate::sim::world::sim_construction::intern_rule_type_ids(&mut sim.interner, &rules);
        crate::sim::world::sim_construction::resolve_type_handles(
            &mut sim.interner,
            &mut sim.rule_handles,
            &rules,
        );
        let viewer = sim.interner.intern("Player");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                viewer, 0, None, true, 0, 10,
            ));
        let other = sim.interner.intern("Other");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                other, 0, None, false, 0, 10,
            ));
        sim.session.set_current_house_for_test(Some(viewer));
        sim.session.game_options_mut_for_test().fog_of_war = true;
        sim.fog.set_width_for_test(32);
        sim.fog.set_height_for_test(32);
        let cells = (0..32)
            .flat_map(|y| {
                (0..32).map(move |x| {
                    super::super::lifecycle_tests::common_raw_terrain_cell(x, y, 0, false)
                })
            })
            .collect();
        crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
            crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(32, 32, cells),
        );
        (sim, rules, viewer)
    }

    fn place(sim: &mut Simulation, rules: &RuleSet) -> u64 {
        let id = crate::sim::world::world_spawn::construct_object_limbo_at_height(
            &mut sim.substrate,
            &mut sim.interner,
            &sim.session,
            &sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.houses,
            &mut sim.planning,
            "DEPOT",
            "Other",
            12,
            12,
            0,
            0,
            rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .position
            .put_location(crate::sim::components::DriveCoord {
                x: 12 * 256 + 128,
                y: 12 * 256 + 128,
                z: 0,
            });
        sim.reveal_entity_with_rules(id, rules);
        sim.substrate
            .entities
            .finish_building_construction_for_test(id);
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .selection
            .set_selected_for_test(true);
        id
    }

    #[test]
    fn automatic_shroud_growth_reaches_the_map_without_fog_and_preserves_saved_cadence() {
        let (mut sim, mut rules, viewer) = world();
        sim.playfield_bounds = Some(
            crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(16, 0, 0, 16, 16),
        );
        sim.playfield_size_height = Some(16);
        rules.general = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[AudioVisual]\nShroudGrow=yes\nShroudRate=4\n"),
            &IniFile::empty(),
        )
        .unwrap()
        .general;
        sim.session.game_options_mut_for_test().fog_of_war = false;
        sim.fog.set_ground_bits_for_test(viewer, 10, 10, 8);
        sim.fog.set_ground_bits_for_test(viewer, 11, 10, 24);
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        assert!(!sim.fog.is_ground_unshrouded(viewer, 10, 10));
        assert!(sim.fog.is_ground_unshrouded(viewer, 11, 10));
        let timer = crate::sim::timer::CdTimer::started(0, 3600);
        assert_eq!(sim.session.shroud_growth_timer(), timer);
        let saved = GameSnapshot::save(&sim, 0, 0, "shroud", 0);
        let mut restored = GameSnapshot::load(&saved).unwrap().sim;
        restored.session.set_binary_frame_for_test(3599);
        restored.advance_tick(&[], Some(&rules), None, None, 67);
        assert_eq!(restored.session.shroud_growth_timer(), timer);
        assert!(restored.fog.is_ground_unshrouded(viewer, 11, 10));
        restored.advance_tick(&[], Some(&rules), None, None, 67);
        assert_eq!(restored.session.shroud_growth_timer().start_frame(), 3600);
        assert!(!restored.fog.is_ground_unshrouded(viewer, 11, 10));
    }

    #[test]
    fn disabled_zero_and_unordered_shroud_growth_do_not_rearm_the_timer() {
        let (mut sim, mut rules, _) = world();
        sim.session.set_binary_frame_for_test(7);
        let initial = sim.session.shroud_growth_timer();
        crate::sim::world::shroud_refresh::tick_shroud_growth(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.display,
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            UninitContext::new(&rules),
        );
        assert_eq!(sim.session.shroud_growth_timer(), initial);
        rules.general.shroud_grow = true;
        rules.general.shroud_rate = crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO;
        crate::sim::world::shroud_refresh::tick_shroud_growth(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.display,
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            UninitContext::new(&rules),
        );
        assert_eq!(sim.session.shroud_growth_timer(), initial);
        rules.general.shroud_rate =
            crate::util::native_x87::NativeF64Bits::from_bits(f64::NAN.to_bits());
        crate::sim::world::shroud_refresh::tick_shroud_growth(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.display,
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            UninitContext::new(&rules),
        );
        assert_eq!(sim.session.shroud_growth_timer(), initial);
        rules.general.shroud_rate = crate::rules::ruleset::default_shroud_rate();
        crate::sim::world::shroud_refresh::tick_shroud_growth(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.display,
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            UninitContext::new(&rules),
        );
        assert_eq!(
            sim.session.shroud_growth_timer(),
            crate::sim::timer::CdTimer::started(7, 3600)
        );
    }

    /// Fog every cell of the DEPOT's 2x2 foundation, the way a shrouded
    /// reveal-less map leaves it: one frozen picture, live flag set.
    fn freeze_depot(sim: &mut Simulation, rules: &RuleSet, viewer: InternedId, id: u64) {
        let mut context = UninitContext::new(rules);
        for cell in [(12, 12), (13, 12), (12, 13), (13, 13)] {
            fog_cell(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.anims,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.fog,
                &mut sim.lifecycle_outputs,
                sim.map.resolved_terrain.as_ref(),
                viewer,
                cell,
                context.reborrow(),
            );
        }
        assert!(sim.fog.is_object_fogged(viewer, id), "fixture froze");
    }

    /// A Spy Satellite coming online runs `MapClass::Reveal` (`0x00577D90`),
    /// whose bulk cell store dispatches no occupied-object callback, so
    /// `CellClass::CleanFog` never reaches the pictures this map froze. The
    /// reveal has to drop them itself: while `Building+6E7` stays set,
    /// `ProcessClickCoords` refuses to pick the building (a neutral oil
    /// derrick can no longer be captured) and the frozen picture draws in
    /// place of the live one (its animation slots are missing).
    #[test]
    fn a_whole_map_reveal_drops_the_frozen_buildings_it_exposes() {
        let (mut sim, mut rules, viewer) = world();
        rules.general.fix_original_bugs = true;
        let id = place(&mut sim, &rules);
        let other = sim.interner.intern("Other");
        freeze_depot(&mut sim, &rules, viewer, id);
        // A second viewer's picture must survive: the cleanup is per map.
        freeze_depot(&mut sim, &rules, other, id);
        assert_eq!(sim.fog.fogged_objects().len(), 2);

        sim.house_maps().set_explored(viewer, true, &rules);

        assert!(sim.fog.whole_map_revealed_for_owner(viewer));
        assert!(
            !sim.fog.is_object_fogged(viewer, id),
            "the reveal left the building frozen in fog"
        );
        assert!(
            sim.fog.is_object_fogged(other, id),
            "another viewer's map must keep its picture"
        );
        assert_eq!(sim.fog.fogged_objects().len(), 1);
        assert_eq!(
            sim.fog.fogged_objects().values().next().unwrap().viewer,
            other
        );
        // The stamp has to go with the picture: `IsAllFogged` still reads it,
        // and the translucent draw plan and the next freeze both depend on it.
        for cell in [(12u16, 12u16), (13, 12), (12, 13), (13, 13)] {
            assert!(
                !sim.fog.is_cell_object_fogged(viewer, cell, None),
                "the reveal left the object stamp at {cell:?}"
            );
        }
        let entity = sim.substrate.entities.get(id).unwrap();
        assert!(
            !sim.fog
                .building_all_fogged(viewer, entity, sim.map.resolved_terrain.as_ref()),
            "IsAllFogged still hides the building the reveal thawed"
        );
    }

    /// `FogCell` freezes a building only after stamping its whole foundation,
    /// and it skips a cell whose stamp is already set. A thaw that dropped the
    /// pictures but kept the stamps would therefore never freeze this building
    /// again, leaving a live, pickable object under the returning fog.
    #[test]
    fn the_fog_that_returns_after_a_reveal_freezes_the_building_again() {
        let (mut sim, mut rules, viewer) = world();
        rules.general.fix_original_bugs = true;
        let id = place(&mut sim, &rules);
        freeze_depot(&mut sim, &rules, viewer, id);
        sim.house_maps().set_explored(viewer, true, &rules);
        assert!(!sim.fog.is_object_fogged(viewer, id));

        freeze_depot(&mut sim, &rules, viewer, id);

        assert_eq!(sim.fog.fogged_objects().len(), 1);
        assert_eq!(
            sim.fog.fogged_objects().values().next().unwrap().viewer,
            viewer
        );
    }

    #[test]
    fn a_whole_map_reveal_shows_mobile_enemies_independently_of_building_snapshots() {
        for fix in [false, true] {
            let (mut sim, mut rules, viewer) = world();
            rules.general.fix_original_bugs = fix;
            let building = place(&mut sim, &rules);
            let scout = sim
                .spawn_object("SCOUT", "Other", 17, 15, 0, &rules)
                .unwrap();
            freeze_depot(&mut sim, &rules, viewer, building);
            let remote = sim
                .spawn_object("SCOUT", "Other", 23, 23, 0, &rules)
                .unwrap();
            let visible = |sim: &Simulation, id| {
                crate::sim::world::object_seen_by(
                    sim.interner(),
                    sim.session(),
                    sim.houses(),
                    sim.fog(),
                    sim.house_alliances(),
                    sim.resolved_terrain(),
                    &rules,
                    sim.entities().get(id).unwrap(),
                    sim.entities().status(id).unwrap(),
                    viewer,
                )
            };
            assert!(!visible(&sim, scout));
            assert!(!visible(&sim, remote));
            sim.house_maps().set_explored(viewer, true, &rules);
            sim.houses
                .get_mut(&viewer)
                .unwrap()
                .set_spy_sat_active_for_test(true);
            assert!(visible(&sim, scout));
            assert!(visible(&sim, remote));
            assert_eq!(sim.fog.is_object_fogged(viewer, building), !fix);
            assert_eq!(visible(&sim, building), fix, "live building state");
            assert!(!sim.fog.is_cell_visible(viewer, 17, 15), "no local sight");

            let gap = crate::sim::vision::GapGeneratorSource {
                stable_id: 100,
                owner: sim.interner.get("Other").unwrap(),
                rx: 17,
                ry: 15,
                radius: 2,
            };
            for active in [true, false] {
                crate::sim::vision::publish_gap_generator_event(
                    &mut sim.fog,
                    &sim.house_alliances,
                    viewer,
                    gap,
                    active,
                    false,
                    &sim.interner,
                    &[viewer].into(),
                );
                assert!(!sim.fog.whole_map_revealed_for_owner(viewer));
                assert_eq!(visible(&sim, scout), !active);
                assert!(visible(&sim, remote), "outside the gap");
            }
            sim.house_maps().set_explored(viewer, false, &rules);
            assert!(!visible(&sim, scout));
            assert!(!visible(&sim, remote));

            // Exploring the terrain alone grants no live mobile tracking.
            sim.fog.reveal_all_for_owner(viewer);
            assert!(sim.fog.is_cell_revealed(viewer, 23, 23));
            assert!(!visible(&sim, remote));
        }
    }

    /// Without Fix Original Gameplay Bugs the reveal plays as the original:
    /// `MapClass::Reveal` (`0x00577D90`) never reaches `CellClass::CleanFog`,
    /// so the building stays frozen and keeps its cell stamps.
    #[test]
    fn a_whole_map_reveal_leaves_the_building_frozen_as_the_original_does() {
        let (mut sim, rules, viewer) = world();
        let id = place(&mut sim, &rules);
        freeze_depot(&mut sim, &rules, viewer, id);

        sim.house_maps().set_explored(viewer, true, &rules);

        assert!(sim.fog.whole_map_revealed_for_owner(viewer));
        assert!(sim.fog.is_object_fogged(viewer, id));
        assert!(sim.fog.is_cell_object_fogged(viewer, (12, 12), None));
    }

    /// The reveal dropped every stamp, and the reset store that follows a
    /// lost Spy Satellite writes none. The fix stamps the unmapped cells
    /// again, so a scout that sees one corner of the foundation and leaves
    /// lets the returning fog freeze the building.
    #[test]
    fn a_shroud_reset_after_a_reveal_lets_a_partly_seen_building_freeze_again() {
        let (mut sim, mut rules, viewer) = world();
        rules.general.fix_original_bugs = true;
        let id = place(&mut sim, &rules);
        freeze_depot(&mut sim, &rules, viewer, id);
        sim.house_maps().set_explored(viewer, true, &rules);
        assert!(!sim.fog.is_object_fogged(viewer, id));

        sim.house_maps().set_explored(viewer, false, &rules);

        assert!(
            !sim.fog.is_object_fogged(viewer, id),
            "the store freezes nothing"
        );
        for cell in [(12u16, 12u16), (13, 12), (12, 13), (13, 13)] {
            assert!(
                sim.fog.is_cell_object_fogged(viewer, cell, None),
                "the reset left {cell:?} without its object stamp"
            );
        }
        // One corner comes into view and goes out again.
        clean_fog(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.session,
            &mut sim.fog,
            sim.map.resolved_terrain.as_ref(),
            viewer,
            (12, 12),
            UninitContext::new(&rules),
        );
        assert!(!sim.fog.is_cell_object_fogged(viewer, (12, 12), None));
        let mut context = UninitContext::new(&rules);
        fog_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.anims,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &mut sim.lifecycle_outputs,
            sim.map.resolved_terrain.as_ref(),
            viewer,
            (12, 12),
            context.reborrow(),
        );
        assert!(
            sim.fog.is_object_fogged(viewer, id),
            "the returning fog did not freeze the partly seen building"
        );
    }

    #[test]
    fn frozen_foundation_survives_damage_destruction_and_load_until_revealed() {
        let (mut sim, rules, viewer) = world();
        let id = place(&mut sim, &rules);
        let mut context = UninitContext::new(&rules);
        for cell in [(12, 12), (13, 12), (12, 13)] {
            fog_cell(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.anims,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.fog,
                &mut sim.lifecycle_outputs,
                sim.map.resolved_terrain.as_ref(),
                viewer,
                cell,
                context.reborrow(),
            );
            assert!(sim.fog.fogged_objects().is_empty());
        }
        fog_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.anims,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &mut sim.lifecycle_outputs,
            sim.map.resolved_terrain.as_ref(),
            viewer,
            (13, 13),
            context.reborrow(),
        );
        let record = sim.fog.fogged_objects().values().next().unwrap().clone();
        assert_eq!(sim.fog.fogged_objects().len(), 1);
        assert_eq!(record.occupied_cells.len(), 4);
        assert!(
            !sim.substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .selection
                .is_selected()
        );
        assert!(sim.fog.is_object_fogged(viewer, id));
        let (entity, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(id).unwrap();
        hot.health_mut().set(1);
        assert_ne!(
            record.drawing.as_ref().unwrap().records[0].frame,
            crate::sim::building_art::current_body_frame(
                entity,
                hot.health(),
                hot.mission(),
                hot.stage().value(),
                rules.object("DEPOT").unwrap(),
                &rules,
                0,
            ),
        );
        sim.uninit_with_context(id, context.reborrow());
        sim.flush_pending_delete();
        assert!(!sim.fog.is_object_fogged(viewer, id));
        assert_eq!(sim.fog.fogged_objects().values().next(), Some(&record));

        let terrain = sim.map.resolved_terrain.as_ref().unwrap().clone();
        let bytes = GameSnapshot::save(&sim, 0, 0, "frozen_building", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map(
            &mut restored.terrain_objects,
            &mut restored.houses,
            &mut restored.movement_pass_cache,
            &mut restored.map.resolved_terrain,
            &mut restored.map.shared_cell_dummy,
            &mut restored.map.real_cell_bridge_flags_0x1180,
            &mut restored.map.dynamic_terrain_cells,
            &mut restored.map.ice_cracks,
            terrain,
        );
        crate::sim::world::sim_construction::resolve_type_handles(
            &mut restored.interner,
            &mut restored.rule_handles,
            &rules,
        );
        assert_eq!(restored.fog.fogged_objects().values().next(), Some(&record));
        let replacement = place(&mut restored, &rules);
        assert_eq!(restored.fog.fogged_objects().values().next(), Some(&record));
        assert!(restored.fog.is_object_fogged(viewer, replacement));
        clean_fog(
            &restored.substrate.occupancy,
            &restored.substrate.entities,
            &restored.session,
            &mut restored.fog,
            restored.map.resolved_terrain.as_ref(),
            viewer,
            (12, 12),
            context,
        );
        assert!(restored.fog.fogged_objects().is_empty());
        assert!(!restored.fog.is_object_fogged(viewer, replacement));
        for cell in &record.occupied_cells {
            assert!(
                restored
                    .fog
                    .fogged_object_cells()
                    .get(&(viewer, cell.0, cell.1))
                    .is_none_or(Vec::is_empty)
            );
        }
    }
    #[test]
    fn building_placed_in_existing_fog_stays_hidden_until_revealed() {
        let (mut sim, rules, viewer) = world();
        let mut context = UninitContext::new(&rules);
        for cell in [(12, 12), (13, 12), (12, 13), (13, 13)] {
            fog_cell(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.anims,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.fog,
                &mut sim.lifecycle_outputs,
                sim.map.resolved_terrain.as_ref(),
                viewer,
                cell,
                context.reborrow(),
            );
        }
        assert!(sim.fog.fogged_objects().is_empty());
        let building = place(&mut sim, &rules);
        assert!(sim.fog.is_object_fogged(viewer, building));
        let record = sim.fog.fogged_objects().values().next().unwrap();
        assert!(!record.drawing.as_ref().unwrap().visible);
        assert_eq!(record.occupied_cells.len(), 4);
        clean_fog(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.session,
            &mut sim.fog,
            sim.map.resolved_terrain.as_ref(),
            viewer,
            (12, 12),
            context,
        );
        assert!(!sim.fog.is_object_fogged(viewer, building));
        assert!(sim.fog.fogged_objects().is_empty());
    }

    #[test]
    fn regrowth_after_scout_leaves_freezes_building_on_the_native_timer() {
        let (mut sim, rules, viewer) = world();
        let building = place(&mut sim, &rules);
        let scout = crate::sim::world::world_spawn::construct_object_limbo_at_height(
            &mut sim.substrate,
            &mut sim.interner,
            &sim.session,
            &sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.houses,
            &mut sim.planning,
            "SCOUT",
            "Player",
            12,
            12,
            0,
            0,
            &rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
        sim.substrate
            .entities
            .get_mut(scout)
            .unwrap()
            .position
            .put_location(crate::sim::components::DriveCoord {
                x: 12 * 256 + 128,
                y: 12 * 256 + 128,
                z: 0,
            });
        sim.reveal_entity_with_rules(scout, &rules);
        crate::sim::world::shroud_refresh::tick_fog_regrowth(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.display,
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.anims,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &mut sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_outputs,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            UninitContext::new(&rules),
        );
        assert!(
            !sim.fog.is_object_fogged(viewer, building),
            "live scout protects the building"
        );
        let deadline = sim.session.fog_regrow_timer().duration();
        assert!(deadline > 0);
        sim.techno_limbo_with_context(scout, UninitContext::new(&rules));
        sim.session.set_binary_frame_for_test(deadline as u32 - 1);
        crate::sim::world::shroud_refresh::tick_fog_regrowth(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.display,
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.anims,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &mut sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_outputs,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            UninitContext::new(&rules),
        );
        assert!(!sim.fog.is_object_fogged(viewer, building));
        sim.session.set_binary_frame_for_test(deadline as u32);
        crate::sim::world::shroud_refresh::tick_fog_regrowth(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.display,
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.anims,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &mut sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_outputs,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            UninitContext::new(&rules),
        );
        // RegrowFog4ACC50 removes one frontier at a time: the old sight's
        // outer ring fogs first, then the next period consumes its new edge.
        assert!(sim.fog.is_cell_object_fogged(viewer, (8, 12), None));
        assert!(!sim.fog.is_object_fogged(viewer, building));
        for period in 2..=5 {
            sim.session
                .set_binary_frame_for_test((period * deadline) as u32);
            crate::sim::world::shroud_refresh::tick_fog_regrowth(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.display,
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.anims,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &mut sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.houses,
                &mut sim.reveal_viewers,
                &sim.map.path_grid,
                &sim.map.resolved_terrain,
                &mut sim.map.native_allocated_cell_cursor,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                UninitContext::new(&rules),
            );
        }
        assert!(sim.fog.is_object_fogged(viewer, building));
        assert_eq!(sim.session.fog_regrow_timer().start_frame(), 5 * deadline);
        assert_eq!(sim.fog.fogged_objects().len(), 1);
    }
    #[test]
    fn fog_records_and_timer_do_not_depend_on_the_local_viewer() {
        let make_peer = || {
            let (mut sim, rules, viewer) = world();
            // Two human viewers use noncampaign House control/defeat rules.
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            // Both players intentionally have scouts and no base.
            sim.session.game_options_mut_for_test().short_game = false;
            let remote = sim.interner.intern("Remote");
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    remote, 0, None, true, 0, 10,
                ));
            let building = place(&mut sim, &rules);
            for (owner, x, y) in [("Player", 12, 10), ("Remote", 24, 24)] {
                let scout = crate::sim::world::world_spawn::construct_object_limbo_at_height(
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.session,
                    &sim.object_placement_scope,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.houses,
                    &mut sim.planning,
                    "SCOUT",
                    owner,
                    x,
                    y,
                    0,
                    0,
                    &rules,
                    &mut FrameEffects::default(),
                )
                .unwrap();
                sim.substrate
                    .entities
                    .get_mut(scout)
                    .unwrap()
                    .position
                    .put_location(crate::sim::components::DriveCoord {
                        x: i32::from(x) * 256 + 128,
                        y: i32::from(y) * 256 + 128,
                        z: 0,
                    });
                sim.reveal_entity_with_rules(scout, &rules);
            }
            for house in [viewer, remote] {
                sim.fog.reveal_forced_map_cell(house, (20, 20), None);
            }
            (sim, rules, viewer, remote, building)
        };
        let (mut first, rules, viewer, remote, building) = make_peer();
        let (mut second, _, _, _, _) = make_peer();
        second.session.set_current_house_for_test(Some(remote));
        assert_eq!(first.state_hash(), second.state_hash());
        crate::sim::world::shroud_refresh::initialize_fog_of_war(
            first.playfield_bounds(),
            first.playfield_size_height(),
            &first.substrate.occupancy,
            &mut first.substrate.entities,
            &first.substrate.anims,
            &first.interner,
            &first.type_tech_levels,
            &first.terrain_objects,
            &first.session,
            &mut first.fog,
            &mut first.lifecycle_outputs,
            &first.houses,
            &first.reveal_viewers,
            first.map.resolved_terrain.as_ref(),
            &mut first.map.native_allocated_cell_cursor,
            UninitContext::new(&rules),
        );
        crate::sim::world::shroud_refresh::initialize_fog_of_war(
            second.playfield_bounds(),
            second.playfield_size_height(),
            &second.substrate.occupancy,
            &mut second.substrate.entities,
            &second.substrate.anims,
            &second.interner,
            &second.type_tech_levels,
            &second.terrain_objects,
            &second.session,
            &mut second.fog,
            &mut second.lifecycle_outputs,
            &second.houses,
            &second.reveal_viewers,
            second.map.resolved_terrain.as_ref(),
            &mut second.map.native_allocated_cell_cursor,
            UninitContext::new(&rules),
        );
        crate::sim::world::shroud_refresh::tick_fog_regrowth(
            first.playfield_bounds(),
            first.playfield_size_height(),
            first.object_placement_scope_depth(),
            &first.substrate.display,
            &first.substrate.occupancy,
            &mut first.substrate.entities,
            &first.substrate.anims,
            &mut first.substrate.discovery_follow_ups,
            &first.interner,
            &first.type_tech_levels,
            &first.terrain_objects,
            &mut first.session,
            &mut first.fog,
            &first.house_alliances,
            &mut first.lifecycle_outputs,
            &mut first.houses,
            &mut first.reveal_viewers,
            &first.map.path_grid,
            &first.map.resolved_terrain,
            &mut first.map.native_allocated_cell_cursor,
            &mut first.dirty_cells,
            &mut first.power_states,
            &first.trigger_runtime,
            UninitContext::new(&rules),
        );
        crate::sim::world::shroud_refresh::tick_fog_regrowth(
            second.playfield_bounds(),
            second.playfield_size_height(),
            second.object_placement_scope_depth(),
            &second.substrate.display,
            &second.substrate.occupancy,
            &mut second.substrate.entities,
            &second.substrate.anims,
            &mut second.substrate.discovery_follow_ups,
            &second.interner,
            &second.type_tech_levels,
            &second.terrain_objects,
            &mut second.session,
            &mut second.fog,
            &second.house_alliances,
            &mut second.lifecycle_outputs,
            &mut second.houses,
            &mut second.reveal_viewers,
            &second.map.path_grid,
            &second.map.resolved_terrain,
            &mut second.map.native_allocated_cell_cursor,
            &mut second.dirty_cells,
            &mut second.power_states,
            &second.trigger_runtime,
            UninitContext::new(&rules),
        );
        assert!(!first.fog.is_object_fogged(viewer, building));
        assert!(first.fog.is_object_fogged(remote, building));
        // These are the complete fog owner and timer hashes. Other owners
        // retain process-local discovery notifications until their own phase.
        let fog_hash = |sim: &Simulation| {
            sim.hash_owner_diagnostics_for_test()
                .into_iter()
                .find(|(name, _)| *name == "fog_alliances")
                .unwrap()
                .1
        };
        assert_eq!(fog_hash(&first), fog_hash(&second));
        assert_eq!(
            first.session.fog_regrow_timer(),
            second.session.fog_regrow_timer()
        );
    }
}
