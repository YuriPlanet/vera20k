//! Building placement validation, sell/repair, and producer focus management.
//!
//! Handles placement preview, build area checks, sell refunds with crew ejection,
//! repair tick, and producer cycling.

use crate::map::entities::EntityCategory;
use crate::map::houses::is_allied_with;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::CommandRefusal;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use super::production_tech::{
    producer_candidates_for_owner_category, production_category_for_object,
};
use super::production_types::*;
use super::wall_placement;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_firestorm::ares_firestorm_placement_shadow;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_upgrades::can_install_building_upgrade_with_alliances;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cheats::debug_flags_for;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::slave_manager_hand_off;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::building_upgrade_host_at;
use crate::sim::world::cell_objects;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::owner_is_human;
use crate::sim::world::terrain_cell_level;

pub fn placement_preview_for_owner_with_overlays(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
    type_id: &str,
    rx: u16,
    ry: u16,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Option<BuildingPlacementPreview> {
    placement_preview_for_owner_with_overlays_inner(
        sim,
        rules,
        owner,
        type_id,
        rx,
        ry,
        overlay_registry,
        false,
    )
}

/// Offline cheat placement preview: same foundation/terrain grid as normal
/// construction, but without the completed factory product or build-area
/// proximity gates. Used by the Cheat Panel's armed building placement.
pub fn placement_preview_for_cheat_with_overlays(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
    type_id: &str,
    rx: u16,
    ry: u16,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Option<BuildingPlacementPreview> {
    placement_preview_for_owner_with_overlays_inner(
        sim,
        rules,
        owner,
        type_id,
        rx,
        ry,
        overlay_registry,
        true,
    )
}

fn placement_preview_for_owner_with_overlays_inner(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
    type_id: &str,
    rx: u16,
    ry: u16,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cheat: bool,
) -> Option<BuildingPlacementPreview> {
    let obj = rules.object_in_category(ObjectCategory::Building, type_id)?;
    let (width, height) = obj.foundation.dimensions();
    // One fork covers admission, ground/shroud reads and wall filler queries;
    // none of the cursor's nested lookups may stamp simulation's live Dummy.
    let native_cells = sim
        .map
        .resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let evaluation = evaluate_building_placement(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules,
        owner,
        type_id,
        rx,
        ry,
        overlay_registry,
        native_cells.as_ref(),
        cheat,
    );
    let mut reason = evaluation.reason;
    let in_build_area = evaluation.in_build_area;
    let replaces_tile = sim
        .map
        .resolved_terrain
        .as_ref()
        .is_some_and(|terrain| crate::sim::build_site::resolved_to_tile(terrain, obj));
    let is_upgrade = obj.building_upgrade().host().is_some();
    // The shrouded draw at 47ED82 reads the raw proximity stored at 4A9485.
    // The placement gate can also pass via a compatible upgrade host.
    let valid_in_shroud = in_build_area
        && obj.category == ObjectCategory::Building
        && replaces_tile
        && (!is_upgrade || sim.is_within_build_area(rules, owner, obj, rx, ry));
    let owner_id = sim.interner.get(owner);
    let wall_overlay_id = overlay_registry.and_then(|registry| {
        obj.wall
            .then(|| wall_placement::linked_overlay_id(obj, registry))
            .flatten()
    });
    let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));
    //4A9070 is a separate rectangle visibility query using declared width
    //and height. It cannot reuse just the sparse active marker cells.
    let all_unshrouded = sim.session.current_house().is_none_or(|viewer| {
        native_cells.as_ref().is_none_or(|query| {
            (0..width).all(|dx| {
                (0..height).all(|dy| {
                    !crate::sim::vision::cell_is_shrouded(
                        &sim.fog,
                        query,
                        viewer,
                        (rx.wrapping_add(dx), ry.wrapping_add(dy)),
                    )
                })
            })
        })
    });
    if let Some(query) = native_cells.as_ref() {
        for (dx, dy) in obj.foundation.cell_offsets() {
            let cx = rx.wrapping_add_signed(dx);
            let cy = ry.wrapping_add_signed(dy);
            let (level, slope) = query.ground_fields(query.lookup((cx as i16, cy as i16)));
            // Cell47ED33..47ED79 queries the current player's mapped
            // ground via its actual height-corrected centre. The shared
            // vision owner handles odd levels and the retained Dummy.
            // A headless evaluation with no current viewer enrolls no
            // client visibility; active local gameplay always has one.
            let shrouded = sim.session.current_house().is_some_and(|viewer| {
                crate::sim::vision::cell_is_shrouded(&sim.fog, query, viewer, (cx, cy))
            });
            let valid = if shrouded && !cheat {
                valid_in_shroud
            } else if is_upgrade {
                // Cell47EE61 tests the upgrade host and bypasses proximity.
                owner_id.is_some_and(|owner| {
                    accepts_upgrade_at(
                        &sim.substrate.occupancy,
                        &sim.substrate.entities,
                        &sim.interner,
                        rules,
                        owner,
                        obj,
                        (cx, cy),
                        &sim.houses,
                        &sim.house_alliances,
                    )
                })
            } else {
                in_build_area
                    && (!obj.wall || wall_overlay_id.is_some())
                    && crate::sim::build_site::is_clear_to_build(
                        sim.playfield_bounds(),
                        sim.object_placement_scope_depth(),
                        &sim.substrate.occupancy,
                        &sim.substrate.raw_cell_occupation,
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.houses,
                        sim.map.resolved_terrain.as_ref(),
                        sim.map.overlay_grid.as_ref(),
                        rules,
                        overlay_registry,
                        query.lookup((cx as i16, cy as i16)),
                        crate::sim::build_site::building_speed_type(obj),
                        Some(obj),
                        owner_id,
                        Some(query),
                        None,
                    )
            };
            cells.push(BuildingPlacementCell {
                coord: (cx, cy),
                valid,
                level: level as i8,
                slope,
            });
        }
    }
    // Display4A9070/4A94DA publishes visibility independently of proximity;
    // local LeftUp4ABAB2 refuses a shrouded ordinary foundation. ToTile's
    // resolved pointer (+E58) alone bypasses that visibility refusal.
    let local_owner =
        sim.session.current_house().is_some() && sim.session.current_house() == owner_id;
    let foundation_visible = cheat || !local_owner || all_unshrouded || replaces_tile;
    if !foundation_visible && reason.is_none() {
        reason = Some(BuildingPlacementError::BlockedTerrain);
    }
    // Tactical6D53CB only draws connections when every active foundation marker
    // passed its cursor check. The PLACE command has separate checks.
    let foundation_allows_connections = || cells.iter().all(|cell| cell.valid);
    // Ares sub_6D5030 (10015140, hook 0x6D5455): a non-LaserFencePost
    // linkable type (a firestorm wall or a trench, IsLinkable 1000D770)
    // draws the firestorm shadow in place of the wall's.
    let firestorm_shadow: Option<Vec<(u16, u16)>> = if rules.ares_form() {
        (!obj.laser_fence_post && obj.building_type_ext().is_linkable())
            .then(|| owner_id.zip(native_cells.as_ref()))
            .flatten()
            .filter(|_| foundation_allows_connections())
            .map(|(owner_id, query)| {
                ares_firestorm_placement_shadow(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    obj,
                    (rx, ry),
                    owner_id,
                    rules,
                    overlay_registry,
                    query,
                )
            })
    } else {
        None
    };
    let wall_coords = if let Some(cells) = firestorm_shadow {
        cells
    } else {
        match (owner_id, wall_overlay_id, overlay_registry) {
            (Some(owner_id), Some(overlay_id), Some(registry))
                if foundation_allows_connections() =>
            {
                wall_placement::autofill_cells(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    rules,
                    registry,
                    obj,
                    (rx, ry),
                    owner_id,
                    overlay_id,
                    native_cells.as_ref(),
                )
            }
            _ => Vec::new(),
        }
    };
    // Both wall preview routines draw each accepted gap cell with PLACE frame 0.
    let wall_autofill_cells = native_cells.as_ref().map_or_else(Vec::new, |query| {
        wall_coords
            .into_iter()
            .map(|coord| {
                let (level, slope) =
                    query.ground_fields(query.lookup((coord.0 as i16, coord.1 as i16)));
                BuildingPlacementCell {
                    coord,
                    valid: true,
                    level: level as i8,
                    slope,
                }
            })
            .collect()
    });
    Some(BuildingPlacementPreview {
        rx,
        ry,
        width,
        height,
        valid: reason.is_none(),
        in_build_area,
        foundation_visible,
        reason,
        cells,
        wall_autofill_cells,
    })
}

pub(crate) fn cycle_active_producer_for_owner_category<'k>(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &mut Houses,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    category: ProductionCategory,
) -> bool {
    let candidates = producer_candidates_for_owner_category(
        entities,
        rules,
        interner.key_name(owner.into()),
        category,
        true,
        interner,
    );
    if candidates.is_empty() {
        return false;
    }

    let next_sid = match candidates
        .iter()
        .position(|candidate| production.is_primary_factory(candidate.0))
    {
        Some(index) => candidates[(index + 1) % candidates.len()].0,
        None => candidates[0].0,
    };
    // Choosing the already-primary sole candidate keeps the VERA-only cycle
    // a no-op. Every actual change goes through the native manual owner.
    production.is_primary_factory(next_sid)
        || super::can_build::toggle_factory_primary(
            playfield_bounds,
            entities,
            interner,
            production,
            session,
            sounds,
            houses,
            rules,
            next_sid,
        )
}

/// One HouseClass::Place_Production4FB0E0 owner. A building PLACE uses
/// its clicked type/cell; mobile type_index=-1 resolves the current category
/// head when the queued event executes, not the object held when Strip issued it.
pub fn place_production_with_overlays<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    request: ProductionPlacement<'_>,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> Result<(), CommandRefusal> {
    let owner = owner.into();
    //4FB0FE..4FB191 uses the requested type only to choose a Factory slot.
    // The completed object in that slot supplies the actual placement type;
    // there is no requested-type/held-type equality test.
    let (category, cell, selection) = match request {
        ProductionPlacement::Building { type_id, cell } => {
            let object = match type_id {
                InternKey::Id(id) => {
                    sim.interner
                        .object_type_in_category(id, ObjectCategory::Building, rules)
                }
                InternKey::Name(name) => rules.object_in_category(ObjectCategory::Building, name),
            }
            .ok_or(CommandRefusal::Other)?;
            let Some(mut selection) = super::ProductionSelection::for_type(rules, object) else {
                return Err(CommandRefusal::Other);
            };
            selection.rtti = selection.object_rtti();
            (
                production_category_for_object(object),
                cell,
                Some(selection),
            )
        }
        ProductionPlacement::Mobile { category } => (category, (u16::MAX, u16::MAX), None),
        ProductionPlacement::Selected { selection, cell } => {
            let Some(category) = selection.category(rules) else {
                return Err(CommandRefusal::Other);
            };
            (category, cell, Some(selection))
        }
    };
    let Some(owner_id) = sim.interner.key_id(owner) else {
        return Err(CommandRefusal::Other);
    };
    let requested_type_id = match request {
        ProductionPlacement::Building { type_id, .. } => sim.interner.key_id(type_id),
        ProductionPlacement::Selected { selection, .. } => selection
            .object_type(rules)
            .and_then(|obj| sim.interner.get(&obj.id)),
        ProductionPlacement::Mobile { .. } => None,
    };
    let Some(complete) = sim
        .production
        .factories()
        .view(owner_id, category)
        .and_then(|factory| factory.complete_object())
        .or_else(|| {
            // VERA `PerFactoryQueues=yes`: a finished player building waits
            // in its yard's slot (`FactoryHolder::PlayerBuilding`). A PLACE of
            // a type takes a yard's finished building of that type, never
            // another type's; one without a type takes the first.
            sim.production
                .factories()
                .player_building_factories(owner_id, category)
                .filter(|(building_id, _)| {
                    super::per_factory::player_factory_holder_admits(
                        &sim.substrate.entities,
                        *building_id,
                        owner_id,
                    )
                })
                .filter_map(|(_, factory)| factory.view().complete_object())
                .find(|obj| requested_type_id.is_none_or(|tid| obj.type_id == tid))
        })
    else {
        // HouseClass::Place_Object 0x004FB0E0 returns with no completed
        // product (guard 0x004FB182..0x004FB18A to the 0x004FB512 epilogue);
        // the success clear 0x004FB328..0x004FB35A and the failed-Unlimbo
        // restore 0x004FB395..0x004FB4A0 never run. Emit only for non-sentinel
        // building PLACE commands (never for mobile exits or sentinel cells)
        // so a lost building placement drops its matching pending foundation
        // without disturbing unrelated active cursors.
        if category.object_category() == ObjectCategory::Building
            && !matches!(cell, (0, 0) | (u16::MAX, u16::MAX))
        {
            sim.lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::BuildingPlacementRefused {
                    owner: owner_id,
                    category,
                    cell,
                },
            );
        }
        return Err(CommandRefusal::NotReady);
    };
    let type_id = complete.type_id;
    // Empty Cell and Cell(-1,-1) take the same producer-exit arm4FB520,
    // regardless of the requested RTTI. Keep that decision in this owner.
    let (rx, ry) = if matches!(cell, (0, 0) | (u16::MAX, u16::MAX)) {
        use crate::sim::ai_base_building::BuildingExit;
        //4FB5B5 and4FB663 retain the original event selector even after
        // Complete clears the product. Only legacy semantic callers have
        // no selector and request the category's wildcard cleanup.
        let cancellation = selection.map_or(
            super::ProductionCancellation::Category(category),
            super::ProductionCancellation::Selected,
        );
        let Some(owner_id) = sim.interner.key_id(owner) else {
            return Err(CommandRefusal::Other);
        };
        let Some(object) = sim
            .production
            .factories()
            .view(owner_id, category)
            .and_then(|factory| factory.complete_object())
        else {
            return Err(CommandRefusal::NotReady);
        };
        let product_type_id = object.type_id;
        let Some(entity_id) = object.entity_id else {
            return Err(CommandRefusal::Other);
        };
        let Some(obj) = sim
            .substrate
            .entities
            .get(entity_id)
            .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
        else {
            return Err(CommandRefusal::Other);
        };
        let is_building = obj.category == ObjectCategory::Building;
        // Native wrapper5F5C20 -> TypeFindFactory5F7900 with (0,1); an
        // aircraft (`What_Am_I` 2) alone retries with the busy-airfield
        // gate skipped (1,1) (0x004FB524..0x004FB54C). A null producer
        // leaves the head and queue untouched.
        let producer = super::object_find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &sim.ext_modules,
            rules,
            entity_id,
            false,
            true,
        )
        .or_else(|| {
            (obj.category == ObjectCategory::Aircraft)
                .then(|| {
                    super::object_find_factory(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.type_tech_levels,
                        &sim.production,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.houses,
                        &sim.trigger_runtime,
                        &sim.ext_modules,
                        rules,
                        entity_id,
                        true,
                        true,
                    )
                })
                .flatten()
        });
        let Some(producer) = producer else {
            return Err(CommandRefusal::CannotPlace);
        };
        // NPatch item 49 (#2954): the same construction hold as the exit
        // owner, applied before the selector's accept/refund tail so a
        // manual PLACE keeps the finished object held instead of releasing it.
        if super::production_queue::npatch_holds_unfinished_factory(
            &sim.substrate.entities,
            &sim.interner,
            rules,
            producer,
        ) {
            return Err(CommandRefusal::CannotPlace);
        }
        let (exit, clone_ticket, receiver) = super::production_queue::exit_paid_product(
            sim,
            rules,
            super::FactoryHolder::House(owner_id, category),
            producer,
            entity_id,
            (0, 0),
            overlay_registry,
            effects,
        );
        let accepted = exit == BuildingExit::Placed
            || exit == BuildingExit::TryLater
                && sim
                    .production
                    .factories()
                    .building_factory(producer)
                    .is_some();
        // House4FB57F's +524 is a producer Factory pointer, not a
        // product pointer. The Exit1/+524 exception is instruction-established
        // only; no human/AI held-pointer alias transfer is invented here.
        if accepted {
            // House4FB5FB queries the selected producer's GetCoords447AC0,
            // then4FB600..FB622 truncates XY into packed CellStruct words.
            // Source: factory_infantry_output native notification controls;
            // a fallback GI can occupy14,15 while radar6 names15,15.
            if owner_is_human(&sim.session, &sim.houses, owner_id)
                && let Some((factory_entity, factory_status)) =
                    sim.substrate.entities.get_with_status(producer)
            {
                let coords = crate::sim::movement::ground_pose::object_get_coords(
                    factory_entity,
                    factory_status.on_bridge(),
                    sim.map.resolved_terrain.as_ref(),
                );
                sim.sound_events
                    .emit(crate::sim::world::SimSoundEvent::UnitComplete {
                        owner: owner_id,
                        type_id: product_type_id,
                        radar: crate::sim::radar::RadarEventRequest::new(
                            crate::sim::radar::RadarEventType::UnitReady,
                            crate::util::lepton::lepton_to_cell_packed(coords.x) as u16,
                            crate::util::lepton::lepton_to_cell_packed(coords.y) as u16,
                        ),
                    });
            }
            super::factory_lifecycle::release_delivered_mobile(
                sim,
                rules,
                owner_id,
                category,
                cancellation,
                receiver,
                effects,
            );
            super::production_queue::finish_match_clone(
                sim,
                rules,
                clone_ticket,
                overlay_registry,
                effects,
            );
        } else if is_building {
            // House4FB5BA returns immediately for a refused building
            // exit (RTTI6). The completed product stays paid and held;
            // only refused mobile products enter the refund tail.
            return Err(CommandRefusal::CannotPlace);
        } else {
            // Exit0 or Exit1 with producer+524zero: the original selector
            // decides whether Abandon refunds/disposes the held object.
            // HousePlace4FB663 forwards it after terminal mobile failure; a
            // matching finished object refunds its whole Cost_Of and may
            // start a successor.
            if super::cancel_production_notes(
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &mut sim.interner,
                &mut sim.production,
                &sim.session,
                &mut sim.lifecycle_outputs,
                &mut sim.houses,
                rules,
                owner_id,
                cancellation,
                false,
            ) {
                sim.apply_call_follow_ups(rules, effects);
            }
        }
        return CommandRefusal::CannotPlace.unless(accepted);
    } else {
        cell
    };
    let Some(obj) =
        sim.interner
            .object_type_in_category(type_id, category.object_category(), rules)
    else {
        return Err(CommandRefusal::Other);
    };
    if obj.category != ObjectCategory::Building {
        return Err(CommandRefusal::Other);
    }

    let type_interned = type_id;
    // Retain the selected Factory even if its held type's own category differs.
    let Some(held) = super::factory_lifecycle::ready_object(
        &sim.substrate.entities,
        &sim.production,
        owner_id,
        category,
        type_interned,
    ) else {
        // Same resolution as the missing completed product above: nothing is
        // held to retry, so the matching pending foundation must drop its cells.
        sim.lifecycle_outputs.emit(
            crate::sim::world::LifecycleOutput::BuildingPlacementRefused {
                owner: owner_id,
                category,
                cell: (rx, ry),
            },
        );
        return Err(CommandRefusal::NotReady);
    };
    // Original PLACE4FB1DA keeps Object::FindFactory(0,0)'s yard through
    // HELLO, Unlimbo (including the wall arm), the child's C message and the
    // yard's FirstContact BREAK. The House factory owns the completed object.
    // PerFactoryQueues=yes: the completed building lives in its exact holding
    // yard's PlayerBuilding slot. That holder is the receiver/producer for
    // HELLO, radio/Birth attribution and promotion; FindFactory cannot name a
    // different yard when the primary changes between completion and PLACE.
    let per_factory_yard = held.per_factory_holder().and_then(|holder| match holder {
        super::FactoryHolder::PlayerBuilding(building_id, _) => Some(building_id),
        _ => None,
    });
    let yard = if let Some(building_id) = per_factory_yard {
        if !super::per_factory::player_factory_holder_admits(
            &sim.substrate.entities,
            building_id,
            owner_id,
        ) {
            sim.lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::BuildingPlacementRefused {
                    owner: owner_id,
                    category,
                    cell: (rx, ry),
                },
            );
            return Err(CommandRefusal::CannotPlace);
        }
        building_id
    } else {
        let Some(yard) = super::object_find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &sim.ext_modules,
            rules,
            held.entity_id(),
            false,
            false,
        ) else {
            // HouseClass::Place_Production4FB1E4 returns early before clear/retry
            // when no active Construction Yard exists (e.g. yard selling or lost).
            // Drop the matching saved pending foundation while leaving the held
            // product and any unrelated active cursor untouched.
            sim.lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::BuildingPlacementRefused {
                    owner: owner_id,
                    category,
                    cell: (rx, ry),
                },
            );
            return Err(CommandRefusal::CannotPlace);
        };
        yard
    };
    crate::sim::radio::transmit(
        sim,
        yard,
        held.entity_id(),
        crate::sim::radio::RadioMessage::Hello,
        crate::sim::radio::RadioPayload::default(),
        rules,
        effects,
    );
    let new_sid = if obj.wall {
        if evaluate_resolved_building_placement(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
            sim.interner.key_name(owner),
            Some(obj),
            rx,
            ry,
            overlay_registry,
            None,
            false,
        )
        .reason
        .is_some()
        {
            failed_building_unlimbo(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                sim.session.binary_frame(),
                rules,
                owner_id,
                yard,
            );
            return Err(CommandRefusal::CannotPlace);
        }
        let Some(registry) = overlay_registry else {
            failed_building_unlimbo(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                sim.session.binary_frame(),
                rules,
                owner_id,
                yard,
            );
            return Err(CommandRefusal::CannotPlace);
        };
        //4FB1F7..4FB22E forms centered XY and literal Z0 for +D8. The
        //shared Building wall arm owns sale/Overlay/radio/sight/UnInit.
        if sim
            .reveal_constructed_object_at_coord_with_overlay_context(
                held.entity_id(),
                crate::sim::components::DriveCoord {
                    x: i32::from(rx) * 256 + 128,
                    y: i32::from(ry) * 256 + 128,
                    z: 0,
                },
                0,
                crate::sim::world::PlacementEvidence::EvaluateMark,
                rules,
                Some(registry),
                effects,
            )
            .is_none()
        {
            failed_building_unlimbo(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                sim.session.binary_frame(),
                rules,
                owner_id,
                yard,
            );
            return Err(CommandRefusal::CannotPlace);
        }
        wall_placement::autofill_walls(sim, rules, registry, obj, (rx, ry), owner_id, effects);
        // The native4FB240..4FB2C7 completion/radio/abandon tail also runs
        // for an UnInit'ed object. RESIDUAL (invisible): PlayerPtr's
        // 4FB2DE..4FB2F7 vt+0x198 call (44D5D0 -> 6F4960) is not ported; in
        // multiplayer Unlimbo made it already (440D25..440D61), and its House
        // writes repeat Record_Last_Built's and Unlimbo's.
        held.entity_id()
    } else {
        let foundation = &obj.foundation;
        let z: u8 = terrain_cell_level(sim.map.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
        log::info!(
            "Placing building {} at ({},{}) z={} foundation={}",
            sim.interner.resolve(type_id),
            rx,
            ry,
            z,
            foundation,
        );
        // Event::Execute4C70E1..4C710B passes an admitted PLACE straight to
        // House4FB0E0. Its placement refusal occurs after HELLO4FB1F1, and
        // still reaches the yard's FirstContact BREAK4FB4A6.
        if evaluate_resolved_building_placement(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
            sim.interner.key_name(owner),
            Some(obj),
            rx,
            ry,
            overlay_registry,
            None,
            false,
        )
        .reason
        .is_some()
        {
            failed_building_unlimbo(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                sim.session.binary_frame(),
                rules,
                owner_id,
                yard,
            );
            return Err(CommandRefusal::CannotPlace);
        }
        let Some(new_sid) = sim.reveal_constructed_object_at_height(
            held.entity_id(),
            rx,
            ry,
            0,
            z,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            effects,
        ) else {
            // The failed placement reaches the same4FB4A6 FirstContact teardown;
            // its retained limbo object remains in the house factory for retry.
            failed_building_unlimbo(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                sim.session.binary_frame(),
                rules,
                owner_id,
                yard,
            );
            return Err(CommandRefusal::CannotPlace);
        };
        // Log screen position for debugging placement alignment.
        if let Some(ge) = sim.substrate.entities.get(new_sid) {
            let (fw, fh) = foundation.dimensions();
            // The entity anchor — the projection of the building's own coordinate,
            // which is its north-west cell's diamond centre. The drawn art sits half
            // a tile above this (render's building render-coordinate lift); this is
            // a debug log, and sim/ cannot call render/ to apply it.
            let screen = crate::util::lepton::lepton_to_screen(
                ge.position.rx(),
                ge.position.ry(),
                ge.position.sub_x(),
                ge.position.sub_y(),
                ge.position.z(),
            );
            log::info!(
                "  → spawned sid={} screen=({:.0},{:.0}) foundation_cells: ({},{})..({},{})",
                new_sid,
                screen.0,
                screen.1,
                rx,
                ry,
                rx + fw - 1,
                ry + fh - 1,
            );
        }
        // The placed building's Unlimbo queued Construction
        // (`crate::sim::world::world_spawn::building_enter_idle_mode`); the HELLO above kept its
        // cell-put discovery from opening it. A computer house's yard places its
        // own through `sim::ai_base_building::exit_building`.
        // Shared Building Unlimbo requested the owner's native1FC House tail.

        new_sid
    };
    // House4FB240..4FB252 tests RTTI, not the alive byte: the common
    // successful tail includes a temporary consumed by an upgrade or wall.
    slave_manager_hand_off(&mut sim.substrate, new_sid);
    sim.apply_call_follow_ups(rules, effects);
    // Ares HouseClass_UnitFromFactory_Firewall (10014D50, hook 0x4FB257):
    // a firestorm wall section fills the gaps to the sections it links to.
    if rules.ares_form() {
        sim.ares_build_lines(
            new_sid,
            (rx, ry),
            owner_id,
            rules,
            overlay_registry,
            effects,
        );
    }
    held.complete_placement(&mut sim.production, &sim.session);
    crate::sim::radio::transmit(
        sim,
        new_sid,
        yard,
        crate::sim::radio::RadioMessage::DockArrived,
        crate::sim::radio::RadioPayload::default(),
        rules,
        effects,
    );
    if let Some(holder) = held.per_factory_holder() {
        super::per_factory::promote_or_remove_holder(sim, rules, owner_id, holder, effects);
    } else {
        let (abandon_owner, abandon) =
            held.abandon_after_placement(selection.expect("tactical PLACE has a selector"));
        if super::cancel_production_notes(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &mut sim.interner,
            &mut sim.production,
            &sim.session,
            &mut sim.lifecycle_outputs,
            &mut sim.houses,
            rules,
            abandon_owner,
            abandon,
            false,
        ) {
            sim.apply_call_follow_ups(rules, effects);
        }
    }
    // `0x004FB2CC..0x004FB314`: BuildingSlam follows every successful
    // Unlimbo, before the yard's FirstContact BREAK, whatever the release.
    sim.sound_events
        .emit(crate::sim::world::SimSoundEvent::BuildingPlaced {
            owner: owner_id,
            building_type: type_interned,
        });
    sim.lifecycle_outputs
        .emit(crate::sim::world::LifecycleOutput::BuildingPlacementSucceeded { owner: owner_id });
    crate::sim::radio::transmit_to_contact(
        sim,
        yard,
        crate::sim::radio::RadioMessage::Break,
        rules,
        effects,
    );
    // Original4FB4B7 records the successful build after FirstContact BREAK,
    // not during CompletedProduction4FB2A1 or its C message4FB2AD.
    let object = super::factory_lifecycle::BuiltObject::capture(&sim.substrate.entities, new_sid);
    super::factory_lifecycle::record_last_built(
        &sim.interner,
        &mut sim.sound_events,
        &mut sim.houses,
        rules,
        owner_id,
        object,
    );
    // Wasm module `Birth` (RFC 0001 appendix 4.3), the yard as producer.
    sim.raise_module_event(rules, effects, ModuleEvent::birth(new_sid, Some(yard)));
    Ok(())
}

/// The single failed-Unlimbo tail, HousePlace4FB35F..4FB4A6. Early null
/// factory/product/builder guards never enter it. The local-client half of
/// retry and EVA is consumed by existing app output owners.
/// Source: tools/sidebar_oracle/cameo_order.md, ready-building histories.
fn failed_building_unlimbo(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    yard: u64,
) {
    sounds.emit(crate::sim::world::SimSoundEvent::CannotDeployHere { owner });
    lifecycle_outputs.emit(crate::sim::world::LifecycleOutput::BuildingPlacementRetry { owner });
    crate::sim::radio::transmit_object_message_to_contact(
        &mut *substrate,
        interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        terrain,
        binary_frame,
        &mut *lifecycle_test_events,
        yard,
        crate::sim::radio::RadioMessage::Break,
        rules,
    );
}

/// The admission result and the independent Display+1180 proximity gate,
/// derived together by the production owner for preview and PLACE consumers.
struct BuildingPlacementEvaluation {
    reason: Option<BuildingPlacementError>,
    in_build_area: bool,
}

fn evaluate_building_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: &str,
    type_id: &str,
    rx: u16,
    ry: u16,
    overlay_registry: Option<&OverlayTypeRegistry>,
    native_cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    cheat: bool,
) -> BuildingPlacementEvaluation {
    evaluate_resolved_building_placement(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        interner,
        production,
        terrain_objects,
        session,
        debug_tools,
        alliances,
        houses,
        terrain,
        overlays,
        rules,
        owner,
        rules.object_in_category(ObjectCategory::Building, type_id),
        rx,
        ry,
        overlay_registry,
        native_cells,
        cheat,
    )
}

// HousePlace4FB1DA uses the held object's typed descriptor; cursor callers
// above still use their existing name-only API.
fn evaluate_resolved_building_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: &str,
    obj: Option<&crate::rules::object_type::ObjectType>,
    rx: u16,
    ry: u16,
    overlay_registry: Option<&OverlayTypeRegistry>,
    native_cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    cheat: bool,
) -> BuildingPlacementEvaluation {
    // Display4ABA94 asks452670 for the selected host, independently of the
    // ordinary foundation query. Actual upgrade Unlimbo also returns before
    // Techno/Object clear-to-build, through the same installation predicate.
    let upgrade_host = obj.zip(interner.get(owner)).is_some_and(|(obj, owner)| {
        accepts_upgrade_at(
            occupancy,
            entities,
            interner,
            rules,
            owner,
            obj,
            (rx, ry),
            houses,
            alliances,
        )
    });
    let in_build_area = cheat
        || upgrade_host
        || obj.is_some_and(|obj| {
            is_within_build_area(
                occupancy,
                entities,
                interner,
                session,
                debug_tools,
                alliances,
                houses,
                rules,
                owner,
                obj,
                rx,
                ry,
            )
        });
    let reason = (|| {
        let Some(obj) = obj else {
            return Err(BuildingPlacementError::NotBuilding);
        };
        if obj.category != ObjectCategory::Building {
            return Err(BuildingPlacementError::NotBuilding);
        }
        let owner_id = interner.get(owner);
        let ready = cheat
            || owner_id
                .zip(interner.get(&obj.id))
                .is_some_and(|(owner_id, type_id)| {
                    let category = production_category_for_object(obj);
                    super::factory_lifecycle::ready_object(
                        entities, production, owner_id, category, type_id,
                    )
                    .is_some()
                });
        if !ready {
            return Err(BuildingPlacementError::NotReady);
        }
        if upgrade_host {
            return Ok(());
        }
        if cheat && obj.building_upgrade().host().is_some() {
            return Err(BuildingPlacementError::BlockedTerrain);
        }
        if obj.wall
            && overlay_registry
                .and_then(|registry| wall_placement::linked_overlay_id(obj, registry))
                .is_none()
        {
            return Err(BuildingPlacementError::BlockedTerrain);
        }
        // The PLACE event's Unlimbo admits the building through its own
        // Can_Enter_Cell (`0x00449440`): BuildingTypeClass::CanPlaceAt at the
        // clicked cell for the owning house.
        if !crate::sim::build_site::can_place_building_at(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            terrain,
            overlays,
            rules,
            overlay_registry,
            obj,
            (rx as i16, ry as i16),
            owner_id,
            native_cells,
            None,
        ) {
            // The error variant only labels the refusal for presentation.
            let overlaps_structure = obj.foundation.cell_offsets().into_iter().any(|(dx, dy)| {
                cell_objects(
                    occupancy,
                    terrain_objects,
                    (rx.wrapping_add(dx as u16), ry.wrapping_add(dy as u16)),
                    MovementLayer::Ground,
                )
                .any(|member| {
                    matches!(member, crate::sim::occupancy::CellObjectMember::Entity(id)
                    if entities.get(id).is_some_and(|e| {
                        e.category().is_structure()
                    }))
                })
            });
            return Err(if overlaps_structure {
                BuildingPlacementError::OverlapsStructure
            } else {
                BuildingPlacementError::BlockedTerrain
            });
        }
        // The cursor's preview asks this on every pass while a building is
        // armed, so a refusal here is ordinary play, not a fault to log.
        if in_build_area {
            Ok(())
        } else {
            Err(BuildingPlacementError::OutOfBuildArea)
        }
    })()
    .err();
    BuildingPlacementEvaluation {
        reason,
        in_build_area,
    }
}

impl Simulation {
    /// Whether an offline cheat building-upgrade can be installed on a host
    /// at `cell`. Shares the ordinary upgrade-host predicate so the preview
    /// and the cheat placement never disagree.
    pub(crate) fn cheat_upgrade_host_admits(
        &self,
        owner: InternedId,
        obj: &ObjectType,
        cell: (u16, u16),
        rules: &RuleSet,
    ) -> bool {
        accepts_upgrade_at(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            rules,
            owner,
            obj,
            cell,
            &self.houses,
            &self.house_alliances,
        )
    }

    pub fn player_build_area_admits(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        obj: &ObjectType,
        cell: (i16, i16),
    ) -> bool {
        player_build_area_admits(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.debug_tools,
            &self.house_alliances,
            &self.houses,
            rules,
            owner,
            obj,
            cell,
        )
    }
    /// [`is_within_build_area`] for the client, which holds the world.
    pub fn is_within_build_area(
        &self,
        rules: &RuleSet,
        owner: &str,
        obj: &ObjectType,
        rx: u16,
        ry: u16,
    ) -> bool {
        is_within_build_area(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.debug_tools,
            &self.house_alliances,
            &self.houses,
            rules,
            owner,
            obj,
            rx,
            ry,
        )
    }

    /// Every foundation origin admitted by base proximity, in cell order.
    /// This is a read-only presentation query: terrain, shroud and upgrade-host
    /// admission remain with the cursor preview and authoritative placement.
    pub fn build_area_origin_cells(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        obj: &ObjectType,
    ) -> Vec<(u16, u16)> {
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return Vec::new();
        };
        let providers = self.build_area_provider_snapshot(rules, owner);
        build_area_origin_cells_from_snapshots(obj, &providers, terrain.width(), terrain.height())
    }

    /// Ground cells (structure occupancy or Kratos mobile provider positions)
    /// that may lend base area to `owner`. A presentation frame captures this
    /// before its detached world copy drops entities, so placement visuals can
    /// read the same provider set while a tick runs elsewhere.
    pub fn build_area_provider_cells(&self, rules: &RuleSet, owner: InternedId) -> Vec<(u16, u16)> {
        let snapshots = self.build_area_provider_snapshot(rules, owner);
        let mut cells = std::collections::BTreeSet::new();
        for snapshot in snapshots {
            cells.extend(snapshot.cells);
        }
        cells.into_iter().collect()
    }

    /// Provider cells with the structure metadata needed to apply the selected
    /// building's Phobos `Adjacent.Allowed` / `Disallowed` filters later.
    pub fn build_area_provider_snapshot(
        &self,
        rules: &RuleSet,
        owner: InternedId,
    ) -> Vec<BuildAreaProviderSnapshot> {
        if debug_flags_for(&self.session, &self.debug_tools, &self.houses, owner).build_anywhere {
            return Vec::new();
        }
        let has_mobile = rules.has_mobile_base_normal();
        let mut providers = Vec::new();
        for category in [
            EntityCategory::Structure,
            EntityCategory::Unit,
            EntityCategory::Infantry,
        ] {
            if !category.is_structure() && !has_mobile {
                continue;
            }
            for (entity, status) in self
                .substrate
                .entities
                .values_of_category_with_status(category)
            {
                let Some(obj) =
                    crate::sim::world::entity_object_type(&self.interner, entity, rules)
                else {
                    continue;
                };
                if !entity_provides_build_area_for_owner(
                    entity,
                    status,
                    obj,
                    &self.interner,
                    &self.session,
                    &self.house_alliances,
                    rules,
                    owner,
                ) {
                    continue;
                }
                if category.is_structure()
                    && obj.no_build_area_on_buildup()
                    && self
                        .substrate
                        .entities
                        .mission(entity.stable_id())
                        .is_some_and(|mission| {
                            mission.current().known()
                                == Some(crate::sim::mission::MissionType::Construction)
                        })
                {
                    continue;
                }
                if !category.is_structure() {
                    providers.push(BuildAreaProviderSnapshot {
                        cells: vec![(entity.position.rx(), entity.position.ry())],
                        type_id: None,
                        own: entity.owner() == owner,
                    });
                    continue;
                }
                let mut cells = Vec::new();
                for cell in crate::sim::occupancy::entity_occupancy_cells(entity) {
                    if self.substrate.occupancy.first_building_on_layer(
                        cell.0,
                        cell.1,
                        MovementLayer::Ground,
                    ) == Some(entity.stable_id())
                    {
                        cells.push(cell);
                    }
                }
                if !cells.is_empty() {
                    providers.push(BuildAreaProviderSnapshot {
                        cells,
                        type_id: rules.phobos().then(|| obj.id.clone()),
                        own: entity.owner() == owner,
                    });
                }
            }
        }
        providers
    }
}

/// The legal foundation origins of `obj` around an already resolved provider
/// cell set. Sharing the inverse ring with admission keeps presentation and
/// placement on one geometry.
pub fn build_area_origin_cells_from_providers(
    obj: &ObjectType,
    provider_cells: &[(u16, u16)],
    map_width: u16,
    map_height: u16,
) -> Vec<(u16, u16)> {
    if obj.adjacent < 0 || map_width == 0 || map_height == 0 {
        return Vec::new();
    }
    let map_max = (i32::from(map_width) - 1, i32::from(map_height) - 1);
    let dimensions = obj.foundation.dimensions();
    let mut origins = std::collections::BTreeSet::new();
    for &cell in provider_cells {
        add_build_area_origins(&mut origins, dimensions, cell, obj.adjacent, map_max);
    }
    origins.into_iter().collect()
}

/// Candidate-filtered legal origins from a captured provider snapshot,
/// applying `Adjacent.Allowed` / `Adjacent.Disallowed` / `Prohibit` and
/// `ProhibitDistance` exactly as placement does.
pub fn build_area_origin_cells_from_snapshots(
    obj: &ObjectType,
    snapshots: &[BuildAreaProviderSnapshot],
    map_width: u16,
    map_height: u16,
) -> Vec<(u16, u16)> {
    if obj.adjacent < 0 || map_width == 0 || map_height == 0 {
        return Vec::new();
    }
    let providers = BuildAreaProviders::from_snapshots(snapshots);
    let allowed_cells: Vec<(u16, u16)> = providers
        .providers
        .iter()
        .filter(|provider| {
            providers.provider_admission(obj, provider, false) == BuildAreaProviderAdmission::Allow
        })
        .flat_map(|provider| provider.cells.iter().copied())
        .collect();
    let mut origins =
        build_area_origin_cells_from_providers(obj, &allowed_cells, map_width, map_height);
    origins.retain(|&(rx, ry)| providers.admits(obj, rx, ry));
    origins
}

/// The union of every legal origin's actual foundation cells. Base proximity
/// admits origins, so a multi-cell building's visible build area extends its
/// own width and height past the origin-cell outline, especially on the south
/// and east edges. Custom foundations keep their real shape.
pub fn build_area_foundation_cells(
    obj: &ObjectType,
    origin_cells: &[(u16, u16)],
    map_width: u16,
    map_height: u16,
) -> Vec<(u16, u16)> {
    if map_width == 0 || map_height == 0 {
        return Vec::new();
    }
    let mut cells = std::collections::BTreeSet::new();
    for &(rx, ry) in origin_cells {
        for (x, y) in crate::sim::sim_geo::foundation_cells(rx, ry, &obj.foundation) {
            if x < map_width && y < map_height {
                cells.insert((x, y));
            }
        }
    }
    cells.into_iter().collect()
}

/// Player placement accepts a compatible upgrade host or a nearby base.
pub(crate) fn player_build_area_admits(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &HouseAlliances,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    cell: (i16, i16),
) -> bool {
    let (Ok(x), Ok(y)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return false;
    };
    accepts_upgrade_at(
        occupancy,
        entities,
        interner,
        rules,
        owner,
        obj,
        (x, y),
        houses,
        alliances,
    ) || is_within_build_area(
        occupancy,
        entities,
        interner,
        session,
        debug_tools,
        alliances,
        houses,
        rules,
        interner.resolve(owner),
        obj,
        x,
        y,
    )
}

fn accepts_upgrade_at(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    cell: (u16, u16),
    houses: &Houses,
    alliances: &HouseAlliances,
) -> bool {
    obj.building_upgrade().host().is_some()
        && building_upgrade_host_at(occupancy, entities, cell, true).is_some_and(|host| {
            can_install_building_upgrade_with_alliances(
                entities, interner, host, obj, owner, rules, houses, alliances,
            )
        })
}

/// Kratos `BaseNormalData` non-building provider decision. The type's
/// effective `BaseNormal` already includes Kratos' `BaseNormal` defaulting to
/// `EligibileForAllyBuilding`. AircraftType never lends mobile base space;
/// moving jumpjets (either `JumpJet=yes` or the Jumpjet locomotor) need
/// `AllowJumpjetAsBaseNormal` while stationary ones count as ordinary units.
/// Kratos' upstream hook gates the whole scan on `AllowUnitAsBaseNormal` and
/// leaves `AllowJumpjetAsBaseNormal` unused; VERA follows the documented
/// independent switches. Allied providers follow Kratos `CanBeBase`: the
/// `EligibileForAllyBuilding` flag is tested directly (Kratos' hook does not
/// consult `BuildOffAlly`).
fn mobile_entity_provides_build_area(
    entity: &crate::sim::game_entity::GameEntity,
    existing: &ObjectType,
    rules: &RuleSet,
    own: bool,
    allied: bool,
) -> bool {
    if !rules.kratos() || !existing.base_normal {
        return false;
    }
    if entity.category().is_aircraft() {
        return false;
    }
    let is_jumpjet = existing.jumpjet
        || existing.locomotor == crate::rules::locomotor_type::LocomotorKind::Jumpjet;
    let allowed = if is_jumpjet {
        rules.allows_jumpjet_as_base_normal()
            || (rules.allows_unit_as_base_normal()
                && !crate::sim::movement::motion_query::is_moving(entity).unwrap_or(false))
    } else {
        rules.allows_unit_as_base_normal()
    };
    allowed && (own || (allied && existing.eligibile_for_ally_building))
}

/// Whether this live object lends base space to `owner`, using a precomputed
/// ownership relation (`own`, `allied`). Keep lifecycle, delivery, BaseNormal
/// and BuildOffAlly policy shared by admission, AI and the placement outline
/// so the drawn area cannot drift from the real query.
pub(crate) fn entity_provides_build_area_for_relation(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    existing: &ObjectType,
    session: &ScenarioSession,
    rules: &RuleSet,
    own: bool,
    allied: bool,
) -> bool {
    // A dying object provides no build-area adjacency during its window.
    if status.is_dying() || status.in_limbo() {
        return false;
    }
    if !entity.category().is_structure() {
        return mobile_entity_provides_build_area(entity, existing, rules, own, allied);
    }
    let ares = rules.ares_form();
    if !ares && !entity.unit_delivery_provides_base_space() {
        return false;
    }
    // Ares skips the own-base flag on a delivery with `Deliver.BaseNormal=no`.
    // The following BuildOffAlly check still considers the provider, since
    // a house counts itself as an ally.
    if ares {
        if own && entity.unit_delivery_provides_base_space() {
            existing.base_normal
        } else {
            session.game_options().build_off_ally
                && existing.eligibile_for_ally_building
                && (own || allied)
        }
    } else if own {
        // Retail also checks BuildOffAlly for own buildings with BaseNormal=no.
        // Stock types eligible for allied building already have BaseNormal=yes.
        existing.base_normal
    } else {
        session.game_options().build_off_ally && existing.eligibile_for_ally_building && allied
    }
}

/// Relation-from-owner-id wrapper for callers with an [`InternedId`].
pub fn entity_provides_build_area_for_owner(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    existing: &ObjectType,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let own = entity.owner() == owner;
    // The provider checks its alliance with the placing house.
    let allied = !own
        && is_allied_with(
            alliances.as_map(),
            interner.resolve(entity.owner()),
            interner.resolve(owner),
        );
    entity_provides_build_area_for_relation(entity, status, existing, session, rules, own, allied)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BuildAreaProviderAdmission {
    Allow,
    Skip,
    Prohibit,
}

fn structure_provider_admits_candidate(
    candidate: &ObjectType,
    provider_type: &str,
    provider_is_own: bool,
    provider_hides_area: bool,
    ignore_disallowed: bool,
) -> BuildAreaProviderAdmission {
    if provider_hides_area {
        return BuildAreaProviderAdmission::Skip;
    }
    let allowed = candidate.adjacent_allowed();
    if !allowed.is_empty()
        && !allowed
            .iter()
            .any(|name| name.eq_ignore_ascii_case(provider_type))
    {
        return BuildAreaProviderAdmission::Skip;
    }
    if !ignore_disallowed
        && provider_is_own
        && candidate
            .adjacent_disallowed()
            .iter()
            .any(|name| name.eq_ignore_ascii_case(provider_type))
    {
        return if candidate.adjacent_disallowed_prohibit() {
            BuildAreaProviderAdmission::Prohibit
        } else {
            BuildAreaProviderAdmission::Skip
        };
    }
    BuildAreaProviderAdmission::Allow
}

struct BuildAreaProvider {
    cells: Vec<(u16, u16)>,
    /// `None` for a Kratos mobile provider; building-type filters apply only
    /// to structure providers.
    type_id: Option<String>,
    own: bool,
    hides_area_on_buildup: bool,
}

/// Pre-collected build-area provider cells for one house, reused across
/// batched candidate checks (`OpenSiteTest`) so repeated queries do not
/// re-scan all structures, mobile providers and occupancy cells on every
/// candidate.
pub struct BuildAreaProviders {
    build_anywhere: bool,
    providers: Vec<BuildAreaProvider>,
}

/// Candidate-independent provider snapshot captured for presentation frames
/// that outlive the live entity store; the selected building's `Adjacent.*`
/// filters are applied when its perimeter is built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildAreaProviderSnapshot {
    pub cells: Vec<(u16, u16)>,
    pub type_id: Option<String>,
    pub own: bool,
}

impl BuildAreaProviders {
    fn from_snapshots(snapshots: &[BuildAreaProviderSnapshot]) -> Self {
        Self {
            build_anywhere: false,
            providers: snapshots
                .iter()
                .map(|snapshot| BuildAreaProvider {
                    cells: snapshot.cells.clone(),
                    type_id: snapshot.type_id.clone(),
                    own: snapshot.own,
                    hides_area_on_buildup: false,
                })
                .collect(),
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn of(
        occupancy: &OccupancyGrid,
        entities: &EntityStore,
        interner: &StringInterner,
        session: &ScenarioSession,
        debug_tools: &DebugTools,
        alliances: &HouseAlliances,
        houses: &Houses,
        rules: &RuleSet,
        owner: InternedId,
    ) -> Self {
        Self::of_in_bounds(
            occupancy,
            entities,
            interner,
            session,
            debug_tools,
            alliances,
            houses,
            rules,
            owner,
            None,
        )
    }

    /// Like [`Self::of`], restricting collected provider cells to
    /// `provider_bounds` (`(min_x, min_y, max_x, max_y)` inclusive) when the
    /// caller only queries candidates whose build-area rings fall inside that
    /// box. Avoids occupancy lookups on distant allied structures.
    #[allow(clippy::too_many_arguments)]
    pub fn of_in_bounds(
        occupancy: &OccupancyGrid,
        entities: &EntityStore,
        interner: &StringInterner,
        session: &ScenarioSession,
        debug_tools: &DebugTools,
        alliances: &HouseAlliances,
        houses: &Houses,
        rules: &RuleSet,
        owner: InternedId,
        provider_bounds: Option<(i32, i32, i32, i32)>,
    ) -> Self {
        if debug_flags_for(session, debug_tools, houses, owner).build_anywhere {
            return Self {
                build_anywhere: true,
                providers: Vec::new(),
            };
        }
        let owner_name = interner.resolve(owner);
        let build_off_ally = session.game_options().build_off_ally;
        let has_mobile = rules.has_mobile_base_normal();
        // Cache per-owner relation (`0 = unknown`, `1 = rejected`, `2 = own`,
        // `3 = allied`) indexed by `InternedId::index()` so enemy and allied
        // providers skip repeated string-based alliance checks.
        let mut owner_state: Vec<u8> = Vec::new();
        let owner_idx = owner.index() as usize;
        owner_state.resize(owner_idx + 1, 0);
        owner_state[owner_idx] = 2;
        let mut providers = Vec::new();
        for slot in entities.live_slots() {
            let category = slot.category();
            if !category.is_structure() && !has_mobile {
                continue;
            }
            let status = slot.status();
            if status.is_dying() || status.in_limbo() {
                continue;
            }
            let ent_owner = slot.owner();
            let idx = ent_owner.index() as usize;
            if owner_state.len() <= idx {
                owner_state.resize(idx + 1, 0);
            }
            let mut state = owner_state[idx];
            if state == 0 {
                // `owner_state[owner_idx]` is pre-seeded to `2` (`own`), and
                // `StringInterner` is case-insensitive, so any unvisited ID is
                // a distinct house.
                state = if (has_mobile || build_off_ally)
                    && is_allied_with(alliances.as_map(), interner.resolve(ent_owner), owner_name)
                {
                    3
                } else {
                    1
                };
                owner_state[idx] = state;
            }
            if state == 1 {
                continue;
            }
            let Some(e) = slot.entity() else {
                continue;
            };
            let Some(existing) = entity_object_type(interner, e, rules) else {
                continue;
            };
            let provides = entity_provides_build_area_for_relation(
                e,
                status,
                existing,
                session,
                rules,
                state == 2,
                state == 3,
            );
            if !provides {
                continue;
            }
            let rx = e.position.rx();
            let ry = e.position.ry();
            if !category.is_structure() {
                if let Some((b_min_x, b_min_y, b_max_x, b_max_y)) = provider_bounds {
                    let (rxi, ryi) = (i32::from(rx), i32::from(ry));
                    if rxi < b_min_x || rxi > b_max_x || ryi < b_min_y || ryi > b_max_y {
                        continue;
                    }
                }
                providers.push(BuildAreaProvider {
                    cells: vec![(rx, ry)],
                    type_id: None,
                    own: state == 2,
                    hides_area_on_buildup: false,
                });
                continue;
            }
            let foundation = e.seldom.type_facts.foundation();
            if let Some((b_min_x, b_min_y, b_max_x, b_max_y)) = provider_bounds
                && matches!(foundation, crate::rules::foundation::Foundation::Stock(_))
            {
                let (fw, fh) = foundation.dimensions();
                let rxi = i32::from(rx);
                let ryi = i32::from(ry);
                if rxi + i32::from(fw) < b_min_x
                    || rxi > b_max_x
                    || ryi + i32::from(fh) < b_min_y
                    || ryi > b_max_y
                {
                    continue;
                }
            }
            let entity_id = e.stable_id();
            let mut provider_cells = Vec::new();
            for (dx, dy) in foundation.cell_offsets() {
                let (Some(cx), Some(cy)) = (rx.checked_add_signed(dx), ry.checked_add_signed(dy))
                else {
                    continue;
                };
                if let Some((b_min_x, b_min_y, b_max_x, b_max_y)) = provider_bounds {
                    let (cxi, cyi) = (i32::from(cx), i32::from(cy));
                    if cxi < b_min_x || cxi > b_max_x || cyi < b_min_y || cyi > b_max_y {
                        continue;
                    }
                }
                if occupancy.first_building_on_layer(cx, cy, MovementLayer::Ground)
                    == Some(entity_id)
                {
                    provider_cells.push((cx, cy));
                }
            }
            if !provider_cells.is_empty() {
                providers.push(BuildAreaProvider {
                    cells: provider_cells,
                    type_id: Some(existing.id.clone()),
                    own: state == 2,
                    hides_area_on_buildup: existing.no_build_area_on_buildup()
                        && slot.hot().current_mission()
                            == crate::sim::mission::MissionType::Construction,
                });
            }
        }
        Self {
            build_anywhere: false,
            providers,
        }
    }

    #[inline]
    fn provider_admission(
        &self,
        obj: &ObjectType,
        provider: &BuildAreaProvider,
        ignore_disallowed: bool,
    ) -> BuildAreaProviderAdmission {
        let Some(type_id) = provider.type_id.as_deref() else {
            return BuildAreaProviderAdmission::Allow;
        };
        structure_provider_admits_candidate(
            obj,
            type_id,
            provider.own,
            provider.hides_area_on_buildup,
            ignore_disallowed,
        )
    }

    #[inline]
    pub fn admits(&self, obj: &ObjectType, rx: u16, ry: u16) -> bool {
        if self.build_anywhere {
            return true;
        }
        let placed_adjacent = obj.adjacent;
        if placed_adjacent < 0 {
            return false;
        }
        let (width, height) = obj.foundation.dimensions();
        let ring = |cell: (u16, u16), adjacent: i32| {
            cell_in_build_area_ring((rx, ry, width, height), cell, adjacent)
        };
        let prohibit_distance = obj.adjacent_disallowed_prohibit_distance();
        if obj.adjacent_disallowed_prohibit() && prohibit_distance > 0 {
            let mut valid = false;
            for provider in &self.providers {
                for &cell in &provider.cells {
                    if !ring(cell, prohibit_distance) {
                        continue;
                    }
                    match self.provider_admission(obj, provider, false) {
                        BuildAreaProviderAdmission::Prohibit => return false,
                        BuildAreaProviderAdmission::Allow => valid = true,
                        BuildAreaProviderAdmission::Skip => {}
                    }
                }
            }
            if !valid {
                return false;
            }
            return self.providers.iter().any(|provider| {
                provider.cells.iter().any(|&cell| {
                    ring(cell, placed_adjacent)
                        && self.provider_admission(obj, provider, true)
                            == BuildAreaProviderAdmission::Allow
                })
            });
        }
        let mut valid = false;
        for provider in &self.providers {
            for &cell in &provider.cells {
                if !ring(cell, placed_adjacent) {
                    continue;
                }
                match self.provider_admission(obj, provider, false) {
                    BuildAreaProviderAdmission::Allow => valid = true,
                    BuildAreaProviderAdmission::Prohibit => return false,
                    BuildAreaProviderAdmission::Skip => {}
                }
            }
        }
        valid
    }
}

/// Read-only Display4A8EB0 proximity query, shared by preview and the fresh
/// LeftUp event gate. Production owns provider lifecycle and adjacency policy.
pub fn is_within_build_area(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &HouseAlliances,
    houses: &Houses,
    rules: &RuleSet,
    owner: &str,
    obj: &ObjectType,
    rx: u16,
    ry: u16,
) -> bool {
    let owner_id = interner.get(owner);
    if owner_id.is_some_and(|id| debug_flags_for(session, debug_tools, houses, id).build_anywhere) {
        return true;
    }
    let Some(owner_id) = owner_id else {
        return false;
    };
    BuildAreaProviders::of_in_bounds(
        occupancy,
        entities,
        interner,
        session,
        debug_tools,
        alliances,
        houses,
        rules,
        owner_id,
        None,
    )
    .admits(obj, rx, ry)
}

/// How far, in cells from its origin cell, a provider can sit and still admit
/// a placed `obj`: `Adjacent=` + 1 past its foundation's longer side. That is
/// the ring [`is_within_build_area`] tests, so an external builder walks the
/// engine's own admission ring, not a hand-picked spacing.
pub fn build_area_reach_cells(obj: &ObjectType) -> i32 {
    let (width, height) = obj.foundation.dimensions();
    let span = i32::from(width.max(height)).saturating_sub(1);
    obj.adjacent.saturating_add(1).saturating_add(span)
}

pub fn cell_in_build_area_ring(
    placed: (u16, u16, u16, u16),
    provider_cell: (u16, u16),
    adjacent: i32,
) -> bool {
    let (placed_rx, placed_ry, placed_width, placed_height) = placed;
    let expansion = adjacent.saturating_add(1);
    let placed_min_x = i32::from(placed_rx);
    let placed_min_y = i32::from(placed_ry);
    let placed_max_x = i32::from(placed_rx)
        .saturating_add(i32::from(placed_width))
        .saturating_sub(1);
    let placed_max_y = i32::from(placed_ry)
        .saturating_add(i32::from(placed_height))
        .saturating_sub(1);
    let min_x = placed_min_x.saturating_sub(expansion);
    let min_y = placed_min_y.saturating_sub(expansion);
    let max_x = placed_max_x.saturating_add(expansion);
    let max_y = placed_max_y.saturating_add(expansion);
    let (x, y) = (i32::from(provider_cell.0), i32::from(provider_cell.1));
    (min_x..=max_x).contains(&x)
        && (min_y..=max_y).contains(&y)
        && !((placed_min_x..=placed_max_x).contains(&x)
            && (placed_min_y..=placed_max_y).contains(&y))
}

/// Invert [`cell_in_build_area_ring`] for one provider cell. Its possible
/// origins occupy an outer rectangle; testing the shared predicate removes the
/// placed foundation's inner rectangle and preserves all stock edge behavior.
fn add_build_area_origins(
    origins: &mut std::collections::BTreeSet<(u16, u16)>,
    (width, height): (u16, u16),
    provider_cell: (u16, u16),
    adjacent: i32,
    map_max: (i32, i32),
) {
    let expansion = adjacent.saturating_add(1);
    let provider_x = i32::from(provider_cell.0);
    let provider_y = i32::from(provider_cell.1);
    let min_x = provider_x
        .saturating_sub(i32::from(width))
        .saturating_add(1)
        .saturating_sub(expansion)
        .max(0);
    let min_y = provider_y
        .saturating_sub(i32::from(height))
        .saturating_add(1)
        .saturating_sub(expansion)
        .max(0);
    let max_x = provider_x.saturating_add(expansion).min(map_max.0);
    let max_y = provider_y.saturating_add(expansion).min(map_max.1);
    for ry in min_y..=max_y {
        for rx in min_x..=max_x {
            let (Ok(rx), Ok(ry)) = (u16::try_from(rx), u16::try_from(ry)) else {
                continue;
            };
            if cell_in_build_area_ring((rx, ry, width, height), provider_cell, adjacent) {
                origins.insert((rx, ry));
            }
        }
    }
}
