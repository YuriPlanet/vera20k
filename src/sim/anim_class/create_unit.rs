//! Phobos `CreateUnit=` animation completion (`AnimClass::AI` hook
//! `0x00424932`, `Ext/Anim/Hooks.AnimCreateUnit.cpp` and
//! `TechnoTypeExt::CreateUnit`, `Ext/TechnoType/Body.cpp:586..731`).
//!
//! An animation that ends with a resolved `CreateUnit=` spawns that Techno
//! before the stock `MakeInfantry=`/destroy decision. The constructed object
//! goes through the shared limbo constructor, placement and tracking owners.

use super::{
    AnimId, AnimOccupationOperation, AnimWorldCoord,
    spawn::{NamedAnimOwner, pick_random_anim_type, spawn_named_anim_with_owner},
};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::aircraft::drop_payload::spawn_parachuted;
use crate::sim::cell_rect::{
    CellPassabilityArgs, CellPassabilityMap, check_cell_passability, get_cellclass_in_query,
};
use crate::sim::components::DriveCoord;
use crate::sim::find_nearby_cell::{
    NearbyFootprint, NearbyQuery, NearbySearchOptions, PassabilityArgs,
    find_nearby_passable_cell_with_options, map_owned_radius_cap,
};
use crate::sim::movement::ground_pose::{deck_surface_z, query_ground_height};
use crate::sim::world::FrameEffects;
use crate::sim::world::PlacementEvidence;
use crate::sim::world::Simulation;
use crate::sim::world::UninitContext;
use crate::sim::world::civilian_side_house;
use crate::util::direction_tables::round_facing16_to_8;

/// `Unsorted::CellHeight` (208 leptons). The native air test is
/// `location.Z >= Unsorted::CellHeight * 2`.
const CELL_HEIGHT_LEPTONS: i32 = 208;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static FORCE_IN_LIMBO_AFTER_REVEAL: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Test seam for the native `if (!pTechno->InLimbo)` guard around CreateUnit's
/// post-placement movement and mission queue. Runs `run` with the next
/// successfully placed CreateUnit object left in limbo after placement.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn force_create_unit_in_limbo_for_test<R>(run: impl FnOnce() -> R) -> R {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            FORCE_IN_LIMBO_AFTER_REVEAL.with(|flag| flag.set(false));
        }
    }
    FORCE_IN_LIMBO_AFTER_REVEAL.with(|flag| flag.set(true));
    let _reset = Reset;
    run()
}

impl Simulation {
    /// The `CreateUnit=` half of `0x00424932`. Returns the spawned object's
    /// stable id when one was created. Occupancy marked by the creating anim
    /// is cleared at the cell's bridge coordinate before the random facing
    /// draw, once a resolved `CreateUnitType` exists (Phobos
    /// `Hooks.AnimCreateUnit.cpp:35-42`).
    pub(super) fn anim_create_unit_phobos(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        if !rules.phobos() {
            return None;
        }
        let occupation_location = self.anim_absolute_coord(id)?;
        let (
            location,
            owner_house,
            invoker,
            invoker_house,
            from_death,
            death_facing,
            death_has_turret,
            death_turret_facing,
        ) = {
            let anim = self.substrate.anims.get(id)?;
            (
                anim.world_coord,
                anim.owner_house,
                anim.invoker,
                anim.invoker_house,
                anim.from_death_unit,
                anim.death_unit_facing,
                anim.death_unit_has_turret,
                anim.death_unit_turret_facing,
            )
        };
        let reference = config.phobos_create_unit_type.as_ref()?;
        let occupation_coords =
            Self::create_unit_occupation_coords(&self.map.resolved_terrain, occupation_location);
        Self::apply_make_infantry_raw_occupation(
            &mut self.substrate,
            &self.map.resolved_terrain,
            occupation_coords,
            AnimOccupationOperation::Clear,
        );
        // `AnimClass_AI` (`0x00424932`) draws the random facing right after
        // resolving `CreateUnit=`, before `TechnoTypeExt::CreateUnit` runs any
        // rejection (Building type, missing owner, placement failure).
        let facing = if config.phobos_create_unit_random_facing {
            self.scenario_rng.next_range_i32_inclusive(0, 255) as u8
        } else {
            config.phobos_create_unit_facing
        };
        if reference.category == ObjectCategory::Building {
            return None;
        }
        let created_type = rules.object_in_category(reference.category, &reference.id)?;
        let owner = match owner_house.filter(|house| {
            !self
                .houses
                .get(house)
                .is_some_and(|state| state.is_defeated())
        }) {
            Some(owner) => owner,
            None => {
                if config.phobos_create_unit_require_owner {
                    return None;
                }
                civilian_side_house(&self.interner, &self.houses, rules)?
            }
        };

        let mut coord = DriveCoord {
            x: location.x,
            y: location.y,
            z: location.z,
        };
        let base_height = location.z;
        let in_air = location.z >= CELL_HEIGHT_LEPTONS * 2;
        let mut rx = (location.x.div_euclid(256)) as u16;
        let mut ry = (location.y.div_euclid(256)) as u16;

        // `ConsiderPathfinding`: a blocked source cell searches the map's
        // ordinary nearby passable cell. The source check is native
        // `CellClass::IsClearToMove` (slow, not ignoring infantry/vehicles,
        // zone -1, Normal, level -1, bridge only when the terrain row admits
        // the speed type).
        let speed_type = if created_type.category == ObjectCategory::Aircraft {
            SpeedType::Wheel
        } else {
            created_type.speed_type
        };
        let allow_bridges = rules
            .terrain_rules
            .row(LandType::Clear)
            .cost_for_speed_type(speed_type)
            .is_some_and(|cost| f32::from_bits(cost.bits()) > 0.0);
        let source_is_bridge = allow_bridges
            && self.map.resolved_terrain.as_ref().is_some_and(|terrain| {
                let cells = NativeCellQuery::canonical(terrain);
                let identity = cells.lookup((rx as i16, ry as i16));
                !matches!(identity, crate::map::cell_index::NativeCellIdentity::Dummy)
                    && cells.flags(identity) & 0x100 != 0
            });
        if config.phobos_create_unit_consider_pathfinding
            && current_cell_blocks_spawn(
                &self.map,
                &self.substrate.raw_cell_occupation,
                rx,
                ry,
                speed_type,
                allow_bridges,
            )
        {
            let native_cells = self
                .map
                .resolved_terrain
                .as_ref()
                .map(NativeCellQuery::canonical);
            let query = NearbyQuery {
                native_cells: native_cells.as_ref(),
                raw_occupation: Some(&self.substrate.raw_cell_occupation),
                passability: PassabilityArgs {
                    speed_type,
                    required_zone_id: None,
                    movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                    bridge_aware_zone: source_is_bridge,
                },
                footprint: NearbyFootprint::SINGLE,
                allow_bridge_cells: source_is_bridge,
                check_height: false,
                require_burrowable: false,
                burrowing_contents: None,
                check_occupancy: false,
                radius_cap: map_owned_radius_cap(
                    self.playfield_bounds().map_or(0, |b| b.base),
                    self.playfield_size_height().unwrap_or(0),
                ),
                target_cell: None,
                path_grid: None,
                resolved_terrain: self.map.resolved_terrain.as_ref(),
                overlay_grid: self.map.overlay_grid.as_ref(),
                occupancy: Some(&self.substrate.occupancy),
                entities: None,
                zone_grid: None,
                playfield_bounds: self.playfield_bounds(),
            };
            if let Some((nx, ny)) = find_nearby_passable_cell_with_options(
                (i32::from(rx), i32::from(ry)),
                &query,
                NearbySearchOptions {
                    reject_any_overlay: true,
                },
                self.session.binary_frame(),
            ) {
                rx = nx;
                ry = ny;
                coord.x = i32::from(nx) * 256 + 128;
                coord.y = i32::from(ny) * 256 + 128;
            }
        }

        // `TryGetCellAt`: a missing/out-of-map cell returns nullptr after the
        // pathfinding attempt (the random facing was already drawn).
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return None;
        };
        let cells = NativeCellQuery::canonical(terrain);
        if matches!(
            cells.lookup((rx as i16, ry as i16)),
            crate::map::cell_index::NativeCellIdentity::Dummy
        ) {
            return None;
        }

        // Cell floor and bridge deck height.
        let (floor_height, on_bridge) = cell_floor_for_create_unit(&self.map, coord, allow_bridges);
        if !config.phobos_create_unit_always_spawn_on_ground
            && config.phobos_create_unit_spawn_height >= 0
        {
            coord.z = floor_height.wrapping_add(config.phobos_create_unit_spawn_height);
        } else if config.phobos_create_unit_always_spawn_on_ground {
            coord.z = floor_height;
        } else {
            coord.z = floor_height.max(base_height);
        }

        let primary_facing = if config.phobos_create_unit_inherit_facings && from_death {
            death_facing.unwrap_or(0)
        } else {
            facing
        };
        let secondary_facing = (created_type.category == ObjectCategory::Vehicle
            && created_type.has_turret
            && from_death
            && death_has_turret
            && config.phobos_create_unit_inherit_turret_facings)
            .then(|| death_turret_facing.map_or(0, round_facing16_to_8));

        let stable = self.construct_resolved_object_limbo_at_height(
            created_type,
            owner,
            rx,
            ry,
            0,
            0,
            rules,
            frame_effects,
        )?;
        // Native `pTechno->OnBridge = isBridge` precedes `Unlimbo`; the
        // retain-placement path uses the same status/locomotor pair.
        if let Some((entity, status)) = self.substrate.entities.get_mut_with_status(stable) {
            status.on_bridge_mut().store(on_bridge);
            if let Some(locomotor) = entity.locomotor.as_mut() {
                locomotor.store_ground_layer(on_bridge);
            }
        }

        let is_aircraft = created_type.category == ObjectCategory::Aircraft;
        let parachuted = !is_aircraft
            && config.phobos_create_unit_spawn_parachuted_in_air
            && !config.phobos_create_unit_always_spawn_on_ground
            && in_air;
        let placed = if parachuted {
            spawn_parachuted(self, rules, stable, coord, 0, frame_effects).is_ok()
        } else {
            // Native `++Unsorted::ScenarioInit` wraps Unlimbo unless a
            // building stands on the cell and ConsiderPathfinding is on.
            let cell_has_building = self
                .substrate
                .occupancy
                .first_building_on_layer(
                    rx,
                    ry,
                    crate::sim::movement::locomotor::MovementLayer::Ground,
                )
                .is_some();
            let scenario_init =
                !(config.phobos_create_unit_consider_pathfinding && cell_has_building);
            let bracket = scenario_init.then(|| self.object_placement_scope.open());
            let placed = matches!(
                self.reveal_constructed_object_at_coord_with_overlay_context(
                    stable,
                    coord,
                    primary_facing,
                    PlacementEvidence::EvaluateMark,
                    rules,
                    overlay_registry,
                    frame_effects,
                ),
                Some(_)
            );
            if let Some(bracket) = bracket {
                self.object_placement_scope.close(bracket);
            }
            placed
        };
        if !placed {
            self.uninit_with_context(
                stable,
                UninitContext::new(rules).with_effects(frame_effects),
            );
            return None;
        }

        if let Some(dir) = secondary_facing
            && let Some(entity) = self.substrate.entities.get_mut(stable)
        {
            let value = u16::from(dir) << 8;
            let frame = self.session.binary_frame();
            match entity.barrel_facing.as_mut() {
                Some(facing) => {
                    facing.snap(value, frame);
                }
                None => {
                    entity.barrel_facing = Some(crate::sim::movement::FacingClass::new(value, -1));
                }
            }
        }

        // `AnimExt::CreateRandomAnim(SpawnAnim, location, Invoker, InvokerHouse, true)`.
        if !config.phobos_create_unit_spawn_anim.is_empty()
            && let Some(anim_type) = pick_random_anim_type(
                &mut self.interner,
                &mut self.scenario_rng,
                rules,
                &config.phobos_create_unit_spawn_anim,
            )
        {
            let anim_coord = AnimWorldCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            };
            let anim_owner_house = invoker_house.or_else(|| {
                invoker.and_then(|invoker_id| {
                    self.substrate
                        .entities
                        .get(invoker_id)
                        .map(|entity| entity.owner())
                })
            });
            spawn_named_anim_with_owner(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                anim_type,
                anim_coord,
                0,
                0x600,
                0,
                NamedAnimOwner::PhobosRandomAnimWithInvoker {
                    owner: anim_owner_house,
                    invoker,
                    invoker_house: anim_owner_house,
                    owned_object: false,
                    houses: &self.houses,
                },
            );
        }

        #[cfg(any(test, feature = "test-support"))]
        if FORCE_IN_LIMBO_AFTER_REVEAL.with(|flag| flag.replace(false)) {
            if let Some(status) = self.substrate.entities.status_mut_for_test(stable) {
                status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
            }
        }
        let in_limbo = self.substrate.entities.in_limbo(stable);
        if !in_limbo && !config.phobos_create_unit_always_spawn_on_ground {
            // Native reads `pTechno->IsInAir()` after Unlimbo, not the
            // animation's original Z (e.g. SpawnHeight=0 on the ground).
            let placed_coord = DriveCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            };
            let unit_in_air = match self.map.resolved_terrain.as_ref() {
                Some(terrain) => {
                    let cells = NativeCellQuery::canonical(terrain);
                    crate::sim::movement::air_movement::object_flight_predicate(
                        true,
                        || {
                            crate::sim::movement::air_movement::object_height_in_query(
                                placed_coord,
                                on_bridge,
                                Some(&cells),
                            )
                        },
                        true,
                    )
                }
                None => coord.z.wrapping_sub(floor_height) >= CELL_HEIGHT_LEPTONS * 2,
            };
            let kind = self
                .substrate
                .entities
                .get(stable)
                .and_then(|entity| entity.locomotor.as_ref().map(|loco| loco.active_kind()));
            match kind {
                Some(crate::rules::locomotor_type::LocomotorKind::Fly) => {
                    // Phobos CreateUnit Fly branch (`Ext/TechnoType/Body.cpp:658`):
                    // `pTechno->SetLocation(location)` after Unlimbo moved the
                    // object onto the cell.
                    crate::sim::movement::ground_pose::foot_set_location(
                        &mut self.substrate.entities,
                        stable,
                        coord,
                        rules,
                        &self.interner,
                    );
                    let airport_bound = created_type.category == ObjectCategory::Aircraft
                        && created_type.airport_bound;
                    let cell_has_content = crate::sim::world::native_cell_content(
                        &self.substrate.occupancy,
                        &self.terrain_objects,
                        self.map.resolved_terrain.as_ref(),
                        (rx, ry),
                    )
                    .next()
                    .is_some();
                    if cell_has_content || airport_bound {
                        let _ = crate::sim::aircraft::enter_idle_mode_for(
                            self,
                            stable,
                            rules,
                            frame_effects,
                        );
                    } else if let Some(terrain) = self.map.resolved_terrain.as_ref() {
                        let cells = NativeCellQuery::canonical(terrain);
                        let mut dest =
                            crate::sim::movement::target_cell_coord(rx, ry, Some(&cells));
                        if on_bridge {
                            dest.z = floor_height;
                        }
                        let _ = Self::move_air_coordinate(
                            &mut self.interner,
                            &self.session,
                            &mut self.substrate,
                            &mut self.sound_events,
                            &self.map.resolved_terrain,
                            stable,
                            dest,
                            None,
                            rules,
                        );
                    }
                }
                Some(crate::rules::locomotor_type::LocomotorKind::Jumpjet) => {
                    // Phobos CreateUnit Jumpjet branch
                    // (`Ext/TechnoType/Body.cpp:674-700`): the locomotor takes
                    // the created facing; LastMapCoords records the placement
                    // cell (`0x687`); a BalloonHover unit climbs straight up in
                    // place, any other airborne unit flies to the cell.
                    self.substrate
                        .entities
                        .set_last_map_coords(stable, (rx as i16, ry as i16));
                    let frame = self.session.binary_frame();
                    let mut move_airborne = false;
                    if let Some(entity) = self.substrate.entities.get_mut(stable) {
                        let current = crate::sim::movement::ground_pose::position_world_coord(
                            &entity.position,
                        );
                        if let Some(loco) = entity.locomotor.as_mut()
                            && let Some(runtime) = loco.jumpjet_runtime_mut()
                        {
                            runtime.set_locomotion_facing_current(primary_facing, frame);
                            if created_type.balloon_hover {
                                runtime.begin_straight_ascend(current);
                            } else if unit_in_air {
                                move_airborne = true;
                            }
                        }
                    }
                    if move_airborne {
                        let _ = crate::sim::movement::jumpjet_movement::jumpjet_move_to(
                            self.playfield_bounds(),
                            self.playfield_size_height(),
                            &mut self.substrate,
                            &self.interner,
                            &self.terrain_objects,
                            &mut self.scenario_rng,
                            &self.houses,
                            self.map.zone_grid.as_ref(),
                            &self.map.path_grid,
                            &self.map.resolved_terrain,
                            self.map.overlay_grid.as_ref(),
                            self.session.binary_frame(),
                            stable,
                            coord,
                            rules,
                        );
                    }
                }
                _ => {
                    if unit_in_air
                        && !parachuted
                        && let Some(entity) = self.substrate.entities.get_mut(stable)
                    {
                        entity.begin_free_fall();
                        entity.mark_on_parachuted();
                    }
                }
            }
        }

        // Phobos keeps the queue mission inside `if (!pTechno->InLimbo)`
        // (`Ext/TechnoType/Body.cpp:705`); SpawnAnim above and the tech-tree
        // recheck below run even for an object still in limbo.
        if !in_limbo {
            let human = self
                .houses
                .get(&owner)
                .is_some_and(|state| state.is_controlled_by_human(self.session.rule_policy()));
            let new_mission = if !human && config.phobos_create_unit_ai_mission.is_some() {
                config
                    .phobos_create_unit_ai_mission
                    .unwrap_or(config.phobos_create_unit_mission)
            } else {
                config.phobos_create_unit_mission
            };
            if let Some((entity, mission)) = self.substrate.entities.get_mut_with_mission(stable) {
                crate::sim::mission::authority::queue_entity_mission_deferred(
                    entity,
                    mission,
                    crate::sim::mission::MissionId::from_known(new_mission),
                );
            }
        }
        if self
            .houses
            .get(&owner)
            .is_some_and(|house| !house.multiplay_passive())
        {
            self.houses.request_house_tech_tree_recheck(owner);
        }
        Some(stable)
    }
}

fn current_cell_blocks_spawn(
    map: &crate::sim::world::WorldMap,
    raw_cell_occupation: &crate::sim::occupancy::RawCellOccupationGrid,
    rx: u16,
    ry: u16,
    speed_type: SpeedType,
    allow_bridges: bool,
) -> bool {
    let Some(terrain) = map.resolved_terrain.as_ref() else {
        return true;
    };
    let cells = NativeCellQuery::canonical(terrain);
    let identity = cells.lookup((rx as i16, ry as i16));
    // `NativeCellQuery::lookup` stamps Dummy for an out-of-map cell, which
    // native `TryGetCellAt` reports as `pCell == nullptr` and the hook
    // treats as blocked.
    if matches!(identity, crate::map::cell_index::NativeCellIdentity::Dummy) {
        return true;
    }
    let flags = cells.flags(identity);
    let is_bridge = allow_bridges && flags & 0x100 != 0;
    let cell = get_cellclass_in_query(Some(terrain), i32::from(rx), i32::from(ry), Some(&cells));
    let passability = CellPassabilityMap {
        terrain: Some(terrain),
        overlays: map.overlay_grid.as_ref(),
        zones: None,
        native_cells: Some(&cells),
        raw_occupation: Some(raw_cell_occupation),
        listed_occupancy: None,
    };
    let args = CellPassabilityArgs {
        speed_type,
        ignore_infantry: false,
        ignore_vehicles: false,
        zone: None,
        movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
        level: None,
        is_bridge,
    };
    !check_cell_passability(&cell, args, &passability).admits()
}

fn cell_floor_for_create_unit(
    map: &crate::sim::world::WorldMap,
    coord: DriveCoord,
    allow_bridges: bool,
) -> (i32, bool) {
    let Some(terrain) = map.resolved_terrain.as_ref() else {
        return (0, false);
    };
    let cells = NativeCellQuery::canonical(terrain);
    let point = DriveCoord {
        x: coord.x,
        y: coord.y,
        z: 0,
    };
    let floor = query_ground_height(&cells, point).unwrap_or(0);
    let cell = cells.lookup_world(coord.x, coord.y);
    let on_bridge = allow_bridges && cells.flags(cell) & 0x100 != 0;
    let floor = if on_bridge {
        deck_surface_z(&cells, cell, floor)
    } else {
        floor
    };
    (floor, on_bridge)
}
