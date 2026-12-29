//! `Simulation` frame upkeep: house vision, spy-sat and fog refresh, super
//! weapon announcements and building-down visits, wakes, state-hash cadence,
//! profiling and unit voice visits.

#[cfg(any(test, feature = "test-support"))]
use std::sync::Arc;

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::intern::InternedId;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::PathGrid;
use crate::sim::production;
use crate::sim::vision;

use super::FrameEffects;
#[cfg(any(test, feature = "test-support"))]
use super::HouseAiActivationOrderTestEvent;
use super::SimSoundEvent;
use super::Simulation;
use super::WAKE_DRAW_FLAGS;
use super::wake_anchor_for;
use crate::map::resolved_terrain::NativeAllocatedCellCursor;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::AlphaShapes;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::HouseAiActivationOrderTestTrace;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::shroud_refresh::house_maps;
use crate::sim::world::shroud_refresh::refresh_sight_sources;
use crate::sim::world::sim_house_ownership::building_services_require_discovery;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_map_services::trace_house_ai_activation_order;

/// Find whether this House has a native-eligible SpySat provider. This is
/// the House-rung edge detector; consumers read the persisted house latch.
/// `HouseClass::Update_SpySat @ 0x00508F60` walks the House's building
/// list (House+0x68, items `+0x6C`, count `+0x78`) in its order.
fn house_has_spy_sat_provider(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
    uplink_power: Option<&PowerStates>,
) -> bool {
    let selling =
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Selling);
    let house = &houses[&owner];
    let require_discovery = building_services_require_discovery(session, house);
    for &stable_id in house.base_projection().buildings() {
        let Some((entity, hot)) = entities.get_with_hot(stable_id) else {
            continue;
        };
        let status = hot.status();
        let mission = hot.mission();
        let coarse_candidate = !status.in_limbo()
            && status.cell_marked()
            && (!require_discovery || entity.seldom.discovery.discovered_by_current_house())
            && mission.current() != selling
            && mission.queued() != selling
            && interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.spy_sat);
        if !coarse_candidate {
            continue;
        }
        // Ares SpySat_Update_CheckEligible10024620 (hook508F91) skips a
        // jammed or EMPed uplink to the next one.
        if rules.ares() && (entity.seldom.ares.radar_jam.is_jammed() || entity.emp_remaining() > 0)
        {
            continue;
        }
        // Each orbit can use any finished, operational uplink. Check again
        // while in flight so a power cut or sale drops sight immediately.
        if let Some(power) = uplink_power {
            if !status.is_warped_out()
                && !status.is_dying()
                && status.is_object_alive()
                && super::gap_generator::building_operational_state(
                    entities,
                    interner,
                    power,
                    session.binary_frame(),
                    stable_id,
                    rules,
                ) == Some(true)
            {
                return true;
            }
            continue;
        }
        // The first coarse candidate decides the house. Warp-out is a
        // blocking result, not a reason to continue to a later uplink.
        return !status.is_warped_out();
    }
    false
}

impl Simulation {
    pub(super) fn spy_sat_pass(
        &self,
        viewer: InternedId,
        rules: &RuleSet,
    ) -> Option<vision::SatellitePass> {
        if !self.session.uses_spy_sat_passes(rules) {
            return None;
        }
        let pass =
            vision::SatellitePass::at(self.playfield_bounds()?, self.session.total_sim_ms())?;
        if self.houses.get(&viewer)?.is_defeated()
            || self
                .power_states
                .get(&viewer)
                .is_some_and(|p| !p.has_full_power())
        {
            return None;
        }
        house_has_spy_sat_provider(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            viewer,
            rules,
            Some(&self.power_states),
        )
        .then_some(pass)
    }
}

/// HouseClass::Update_SpySat508F60, reached inside its own House's
/// dirty-radar suffix (4F850A). The receiver clears +5779 at508F67,
/// before the Map callback and its possible discovery/dirty writes.
/// Source: original gamemd instructions; map/latch/cue owners are shared.
pub(super) fn assess_house_spy_sat(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<NativeAllocatedCellCursor>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: InternedId,
    rules: &RuleSet,
) {
    power_states.house_mut(owner).skip_radar_recheck();
    // The persistent latch grants whole-map sight, including on gap removal.
    // A passing satellite grants only transient sight in the viewer's fog.
    if session.uses_spy_sat_passes(rules) {
        if let Some(house) = houses.get_mut(&owner) {
            house.record_spy_sat(false);
        }
        return;
    }
    let active = house_has_spy_sat_provider(
        &substrate.entities,
        interner,
        session,
        &*houses,
        owner,
        rules,
        None,
    );
    if houses[&owner].spy_sat_active() != active {
        house_maps(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
        )
        .set_explored(owner, active, rules);
        if let Some(house) = houses.get_mut(&owner) {
            house.record_spy_sat(active);
            // House509069/509017 stores577A after the Map callback;
            //509090/50903F then requests the current PlayerPtr's cue.
            // Native750920 receives center8192, volume1f and NULL handle.
            // Other map callers (crates/infiltration) do not reach this
            // aggregate edge. Source: tools/input_oracle/spy_sat_audio.md.
            if session.current_house() == Some(owner) {
                let sound = if active {
                    &rules.general.spy_sat_activation_sound
                } else {
                    &rules.general.spy_sat_deactivation_sound
                };
                if let Some(sound_id) = sound {
                    sounds.emit(SimSoundEvent::VocCentered {
                        sound_id: rules.sound_name(sound_id),
                    });
                }
            }
        }
    }
}

/// Raw entity fixtures bypass lifecycle dirty writers and the House rung;
/// explicitly assess their supplied providers through the same SpySat owner.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn reconcile_active_vision_structures(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<NativeAllocatedCellCursor>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
) {
    for owner in houses.order().to_vec() {
        assess_house_spy_sat(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            sounds,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
            owner,
            rules,
        );
    }
}

/// Early mechanisms inside one reached House update.
///
/// gamemd-derived: `LogicClass__PerTickUpdate @ 0x0055AFB0`, House loop
/// `0x0055B68D..0x0055B6B1`, walks the House array forward, skips nulls,
/// and reloads the live count after every `HouseClass__Update @ 0x004F8440`
/// call. The bounded Rust mechanisms are anger decay before the verified
/// AI-activation block `0x004F8564..0x004F85B7`.
pub(super) fn update_house_anger_and_activation(
    session: &ScenarioSession,
    house_ai_activation_order_test_trace: &mut HouseAiActivationOrderTestTrace,
    houses: &mut Houses,
    owner: InternedId,
    rules: &RuleSet,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = house_ai_activation_order_test_trace;
    let current_frame = session.binary_frame() as i32;
    let policy = session.rule_policy();
    let iq_production = Some(rules.general.iq_production);
    let represented = houses.contains_key(&owner);
    if let Some((house, house_order)) = houses.get_mut_with_order(&owner) {
        house.decay_anger_scores(house_order, current_frame);
    }
    if represented {
        #[cfg(any(test, feature = "test-support"))]
        trace_house_ai_activation_order(
            house_ai_activation_order_test_trace,
            HouseAiActivationOrderTestEvent::HouseAngerDecay(owner),
        );
        if let Some(iq_production) = iq_production {
            houses
                .get_mut(&owner)
                .expect("represented House remains registered during its update")
                .update_ai_activation(policy, iq_production);
            #[cfg(any(test, feature = "test-support"))]
            trace_house_ai_activation_order(
                house_ai_activation_order_test_trace,
                HouseAiActivationOrderTestEvent::HouseActivation(owner),
            );
        }
    }
}

/// The per-frame fog pass: ends last frame's sight and marks the retained
/// footprints again ([`crate::sim::world::object_sight::refresh_sight_sources`]). It reveals and
/// releases no source sight or Gap Generator deposits:
/// footprints open, move and close only at their native events
/// ([`crate::sim::vision`] lists them).
pub(super) fn refresh_fog(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    config: &vision::VisionConfig,
    rules: &RuleSet,
) {
    refresh_sight_sources(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        config,
        rules,
    );

    // Gap events publish their retained cell counters synchronously; a
    // view refresh neither reclassifies nor replays an active generator.

    // Diagnostic: log fog grid stats on first tick to debug coverage issues.
    if session.tick() == 1 {
        log::info!(
            "Fog grid: {}x{}, {} owners",
            fog.width(),
            fog.height(),
            fog.by_owner().len()
        );
        for (owner, vis) in fog.by_owner().iter() {
            let owner = houses.display_name(*owner, interner);
            let total = vis.width() as u32 * vis.height() as u32;
            let visible_count = vis.cells_raw().iter().filter(|c| **c & 0x02 != 0).count();
            let revealed_count = vis.cells_raw().iter().filter(|c| **c & 0x01 != 0).count();
            log::info!(
                "  Owner '{}': {}/{} visible, {}/{} revealed",
                owner,
                visible_count,
                total,
                revealed_count,
                total
            );
        }
        use std::collections::BTreeMap as DiagMap;
        let mut entity_stats: DiagMap<String, (u32, u16, u16, u16, u16)> = DiagMap::new();
        for entity in entities.values() {
            let entry = entity_stats
                .entry(houses.display_name(entity.owner(), interner).to_owned())
                .or_insert((0, u16::MAX, u16::MAX, 0, 0));
            entry.0 += 1;
            entry.1 = entry.1.min(entity.position.rx());
            entry.2 = entry.2.min(entity.position.ry());
            entry.3 = entry.3.max(entity.position.rx());
            entry.4 = entry.4.max(entity.position.ry());
        }
        for (owner, (count, min_rx, min_ry, max_rx, max_ry)) in &entity_stats {
            log::info!(
                "  Entities '{}': {} units, rx={}..{}, ry={}..{}",
                owner,
                count,
                min_rx,
                max_rx,
                min_ry,
                max_ry
            );
        }
    }
}

/// `BuildingClass::OnConstructionComplete @ 0x00445F80`, the
/// `SuperWeapon=` announce block (`0x004468AD..0x00446995`): a completed
/// building whose type names a `[SuperWeaponTypes]` section
/// (`Type+0x16F0 != -1`) reports itself. Only the owner-independent half
/// lives here; the listener gates (local player, `IsAlliedWith(PlayerPtr)`,
/// `[0xA8B538]`, `GameMode`, `AuxBuilding` ownership) are the app's.
/// Ares's hook there (4468F4, Ares.dll 100349D0) announces the first Super
/// of the type its owner can use (BuildingTypeExt 1000D610), including
/// `SuperWeapon2=` and `SuperWeapons=`.
pub(crate) fn announce_super_weapon_building_complete(
    entities: &EntityStore,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    super_weapons: &SuperWeapons,
    stable_id: u64,
    rules: &RuleSet,
) {
    let Some((building, _)) = entities
        .get_with_status(stable_id)
        .filter(|(e, status)| e.category().is_structure() && !status.is_dying())
    else {
        return;
    };
    let owner = building.owner();
    let sw_type = if rules.ares() {
        crate::sim::superweapon::first_available_building_super(
            entities,
            &*interner,
            session,
            houses,
            super_weapons,
            rules,
            building,
        )
        .map(|instance| instance.type_id())
    } else {
        interner
            .object_type(building.type_ref(), rules)
            .and_then(|obj| obj.super_weapon.as_deref())
            .map(|section| interner.intern(section))
    };
    let Some(sw_type) = sw_type else {
        return;
    };
    sounds.emit(SimSoundEvent::SuperWeaponDetected { owner, sw_type });
}

impl Simulation {
    /// The Selling mission's visit in the building's own LogicVector slot
    /// (`BuildingClass::Update`: UpdateAnimation `0x0043FE22`, then Sell
    /// through the mission dispatch in `TechnoClass::Update` `0x0043FE56`), so
    /// stage 1's Scenario draws and the completion keep native order among the
    /// frame's objects. `sim::building_construction` steps the pack-up and
    /// `production::production_sell` runs Sell's stages. Every visit stops the
    /// repair (`ToggleRepair(0)`, `0x00449C41`) and re-arms the mission for
    /// the next frame (Sell returns 1). A building at Health 0 runs no mission
    /// handler (`MissionClass::AI 0x005B30A7`), a warped one no AI
    /// (`GameEntity::ai_frozen`). An object that enters the map (the crew, an
    /// undeploy's unit) marks the frame's spawn refresh; the object turn
    /// reports a building that left it.
    pub(crate) fn visit_building_down(
        &mut self,
        sid: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::building_construction::PackUpFrame;
        let now = self.session.binary_frame() as i32;
        let visit = {
            let Some((entity, hot)) = self.substrate.entities.get_with_hot(sid) else {
                return;
            };
            let hot_status = hot.status();
            let hot_mission = hot.mission();
            // The visit is the Selling mission's handler; Assign_Mission
            // (which Selling does not refuse) can end it early.
            if !entity.building_down(hot_mission)
                || hot_mission.current().known() != Some(crate::sim::mission::MissionType::Selling)
                || entity.ai_frozen(hot_status)
                || !entity.is_ai_alive_with(hot_status, hot.health())
                || hot_status.in_limbo()
            {
                return;
            }
            let Some((entity, mission)) = self.substrate.entities.get_mut_with_mission(sid) else {
                return;
            };
            let mut status = mission.handler_state();
            let visit = entity.advance_building_down(&mut status);
            mission.set_handler_state(status);
            mission.write_dispatch_epilogue(now, 1);
            visit
        };
        // Every visit stops a repair first (`ToggleRepair(0)`, `0x00449C41`).
        production::toggle_repair(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.sound_events,
            &self.houses,
            rules,
            sid,
            production::RepairControl::Stop,
        );
        let spawned = match visit {
            PackUpFrame::StageZero => {
                production::sell_stage_zero(self, rules, sid, effects);
                false
            }
            PackUpFrame::StageOne => {
                production::sell_stage_one(self, rules, overlay_registry, sid, effects)
            }
            PackUpFrame::Complete => {
                production::sell_complete(self, rules, overlay_registry, sid, effects)
            }
            PackUpFrame::Waiting => false,
        };
        if spawned {
            self.mission_spawned_entities = true;
        }
    }
}

/// Whether this frame's wakes come in each mover's turn ([`WakePass::Mover`])
/// and not after the object walk. With separate turn streams units move in a
/// pass of their own, without a turn to leave a wake in.
pub(super) fn wakes_follow_each_mover(rules: &RuleSet, separate_turn_streams: bool) -> bool {
    rules.wakes_follow_each_mover() && !separate_turn_streams
}

/// Whose wakes [`spawn_wakes_for_frame`] spawns.
pub(super) enum WakePass<'a> {
    /// Every mover's, after the object walk; these took a tube turn instead of
    /// their locomotor's.
    Frame(&'a std::collections::BTreeSet<u64>),
    /// One mover's, right after its own Process.
    Mover(u64),
}

/// The Drive, Hover and Ship locomotors each spawn `Rules->Wake`
/// (Rules+0x94) from their own process; [`wake_anchor_for`] holds the
/// three gates. All three build `AnimClass(Wake, Location, 0, 1, 0x600,
/// 0, 0)` at the unit's exact `Location` (`+0x9C`), not the cell centre,
/// so each wake stays where the hull was and the trail forms behind it as
/// the unit advances. The Location keeps its Z: the Anim's Unlimbo
/// (`0x005F4EC0`) stores it through `AnimTypeClass` vt+0x6C (`0x0041CF80`,
/// unchanged) and `SetLocation` (`0x005F6940`), so a Hover's wake starts
/// at its hovering hull, not on the water below.
///
/// A recording's match builds each mover's wake in the mover's own turn
/// ([`WakePass::Mover`]): its checksum holds an animation's ID.
///
/// RESIDUAL: elsewhere one pass builds every wake after movement, where Drive
/// (`0x004B078C..0x004B0823`), Hover (`0x00514A21..0x00514AC3`) and Ship
/// (`0x0069FE97..0x0069FEEB`) build theirs inside each unit's Process. A
/// wake draws no random number, so three things differ, none visible:
/// its creation order (its AbstractClass ID) relative to objects made
/// later in the same frame; the gate (alive, moving now, cell, bridge)
/// is read after the whole LogicVector, not in the unit's own Process;
/// and its first AI comes a frame late, since a native wake made
/// mid-walk joins that frame's walk.
pub(super) fn spawn_wakes_for_frame(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    houses: &Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    pass: WakePass<'_>,
) {
    if !session.binary_frame().is_multiple_of(10) && !session.binary_frame().is_multiple_of(8) {
        return;
    }
    let Some(terrain) = resolved_terrain.as_ref() else {
        return;
    };
    if !terrain.has_water() {
        return;
    }
    let binary_frame = session.binary_frame();
    let rules_context = crate::sim::movement::SpeedRules::new(rules, &*interner, houses);
    let water_land = crate::rules::terrain_rules::LandType::Water.as_index();
    let slots = match pass {
        WakePass::Frame(_) => 0..substrate.entities.slot_count(),
        WakePass::Mover(id) => {
            let Some(slot) = substrate.entities.slot_of(id) else {
                return;
            };
            slot.index()..slot.index() + 1
        }
    };
    let wake_positions: Vec<(crate::sim::anim_class::AnimWorldCoord, String)> = slots
        .filter_map(|index| substrate.entities.live_slot(index))
        .filter(|slot| {
            matches!(
                slot.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            ) && !slot.status().on_bridge()
        })
        .filter_map(|slot| {
            let entity = slot.entity()?;
            // Check cell water and bridge before loading ObjectType or
            // evaluating locomotor speed: 99%+ of ground units are on land.
            if entity.sinking().is_active()
                || terrain
                    .cell(entity.position.rx(), entity.position.ry())
                    .is_none_or(|cell| cell.land_type != water_land)
            {
                return None;
            }
            // Unit AI 7363A4 and Infantry AI 51BAB8 took TubeMovement
            // in place of their locomotor, even on the exit turn.
            if matches!(pass, WakePass::Frame(tubes) if tubes.contains(&entity.stable_id())) {
                return None;
            }
            let object = interner.object_type(entity.type_ref(), rules)?;
            let underwater = object.underwater;
            let (world, name) = wake_anchor_for(
                entity,
                substrate.entities.active_tube(slot.id()),
                slot.body_facing(),
                false,
                object,
                rules,
                rules_context,
                underwater,
                Some(terrain),
                binary_frame,
            )?;
            Some((world, name.to_owned()))
        })
        .collect();
    if wake_positions.is_empty() {
        return;
    }
    // `new AnimClass(Wake, &coord, 0, 1, 0x600, 0, 0)`: delay 0, one
    // loop, draw flags 0x600, no ZAdjust, not reversed. Going through the
    // AnimClass constructor puts the wake on the sorted ground layer with
    // its art `YSortAdjust=-288`, so it sorts under the hull instead of
    // over it.
    for (world, name) in wake_positions {
        let wake_name = interner.intern(&name);
        let (rx, ry, sub_x, sub_y, level) = world.to_cell_sub_z();
        let descriptor = AnimClassSpawnDescriptor {
            loop_count: 1,
            draw_flags: WAKE_DRAW_FLAGS,
            ..AnimClassSpawnDescriptor::new(wake_name, rx, ry, sub_x, sub_y, level)
        };
        if let Err(error) = spawn_anim_at_world(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            descriptor,
            world,
            Some(houses),
        ) {
            log::debug!("wake [{name}] did not construct: {error}");
        }
    }
}

impl Simulation {
    /// A frame reads only the canonical `path_grid`. A fixture that builds its
    /// grid beside the simulation seeds it here once; after that the installed
    /// grid (and any republish of it) wins over the fixture's copy.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_fixture_path_grid(&mut self, path_grid: Option<&PathGrid>) {
        install_fixture_path_grid(&mut self.map.path_grid, path_grid)
    }
}

/// A frame reads only the canonical `path_grid`. A fixture that builds its
/// grid beside the simulation seeds it here once; after that the installed
/// grid (and any republish of it) wins over the fixture's copy.
#[cfg(any(test, feature = "test-support"))]
pub fn install_fixture_path_grid(
    path_grid_slot: &mut Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    path_grid: Option<&PathGrid>,
) {
    if path_grid_slot.as_deref().is_none()
        && let Some(grid) = path_grid
    {
        *path_grid_slot = Some(Arc::new(grid.clone()));
    }
}

impl Simulation {
    /// From the next frame on, hash the state for the TickResult only after
    /// frames whose tick is a multiple of `frames` (1: every frame), and after
    /// every frame that ends the match (an EXIT, a quit, the current house's
    /// win or loss, a lost connection), whose `frame_committed` is false. A
    /// fixed frame count, so the same commands always hash the same frames.
    pub fn hash_state_every(&mut self, frames: std::num::NonZeroU64) {
        hash_state_every(&mut self.state_hash_interval, frames)
    }

    /// Skip periodic full-world replay hashing until [`Self::hash_state_every`]
    /// is called again, while keeping terminal-frame hashes and multiplayer
    /// checksums intact (used while a live watcher fast-forwards through history).
    pub fn skip_periodic_state_hashing(&mut self) {
        self.state_hash_interval = None;
    }
}

/// From the next frame on, hash the state for the TickResult only after
/// frames whose tick is a multiple of `frames` (1: every frame), and after
/// every frame that ends the match (an EXIT, a quit, the current house's
/// win or loss, a lost connection), whose `frame_committed` is false. A
/// fixed frame count, so the same commands always hash the same frames.
pub fn hash_state_every(
    state_hash_interval_slot: &mut Option<std::num::NonZeroU64>,
    frames: std::num::NonZeroU64,
) {
    *state_hash_interval_slot = Some(frames);
}

impl Simulation {
    /// Whether the next frame's tick falls on the interval
    /// [`Self::hash_state_every`] last set, so that frame hashes the state.
    /// A frame that ends the match hashes too, which is not known beforehand.
    pub fn next_frame_hashes_state(&self) -> bool {
        next_frame_hashes_state(&self.state_hash_interval, self.session.tick())
    }
}

/// Whether the next frame's tick falls on the interval
/// [`Self::hash_state_every`] last set, so that frame hashes the state.
/// A frame that ends the match hashes too, which is not known beforehand.
pub fn next_frame_hashes_state(
    state_hash_interval_slot: &Option<std::num::NonZeroU64>,
    tick: u64,
) -> bool {
    state_hash_interval_slot
        .is_some_and(|frames| tick.saturating_add(1).is_multiple_of(frames.get()))
}

impl Simulation {
    /// Start or stop diagnostic wall-clock measurement. A transition starts a
    /// fresh sample window; repeated requests preserve the accumulated profile.
    /// New and deserialized simulations start disabled with an empty profile.
    /// The telemetry build and the in-game performance panel turn it on.
    pub fn set_frame_profiling(&mut self, enabled: bool) {
        set_frame_profiling(&mut self.frame_profiling, &mut self.frame_profile, enabled)
    }

    /// Install the client's current tactical battlefield rectangle for
    /// presentation-only detonation gates. The app replaces it before each
    /// tick; `None` (headless simulation) treats every point as visible.
    pub fn publish_local_tactical_view(
        &mut self,
        view: Option<crate::sim::combat::LocalTacticalView>,
    ) {
        self.local_tactical_view = view;
    }
}

/// Start or stop diagnostic wall-clock measurement. A transition starts a
/// fresh sample window; repeated requests preserve the accumulated profile.
/// New and deserialized simulations start disabled with an empty profile.
/// The telemetry build and the in-game performance panel turn it on.
pub fn set_frame_profiling(
    frame_profiling: &mut bool,
    frame_profile: &mut crate::sim::frame_profile::FrameProfile,
    enabled: bool,
) {
    if *frame_profiling != enabled {
        frame_profile.reset();
        *frame_profiling = enabled;
    }
}

impl Simulation {
    pub fn frame_profile(&self) -> &crate::sim::frame_profile::FrameProfile {
        &self.frame_profile
    }

    /// Start a fresh sample window while measurement stays on. Report points
    /// close one window per capture, so each point covers the time since the
    /// previous point instead of the whole elapsed match.
    #[cfg(feature = "telemetry")]
    pub fn reset_frame_profile(&mut self) {
        reset_frame_profile(&mut self.frame_profile)
    }
}

/// Start a fresh sample window while measurement stays on. Report points
/// close one window per capture, so each point covers the time since the
/// previous point instead of the whole elapsed match.
#[cfg(feature = "telemetry")]
pub fn reset_frame_profile(frame_profile: &mut crate::sim::frame_profile::FrameProfile) {
    frame_profile.reset();
}

impl Simulation {
    /// Install the sole audio owner's read-only pending-interest projection
    /// immediately before an admitted frame. No voice names/state live here.
    pub fn prepare_unit_voice_visits(&mut self, owners: std::collections::BTreeSet<u64>) {
        prepare_unit_voice_visits(&mut self.unit_voice_visit_interest, owners)
    }
}

/// Install the sole audio owner's read-only pending-interest projection
/// immediately before an admitted frame. No voice names/state live here.
pub fn prepare_unit_voice_visits(
    unit_voice_visit_interest: &mut std::collections::BTreeSet<u64>,
    owners: std::collections::BTreeSet<u64>,
) {
    *unit_voice_visit_interest = owners;
}

/// Emit only interested reached heads, in the existing ordered channel.
pub(super) fn record_unit_voice_visit(
    unit_voice_visit_interest: &std::collections::BTreeSet<u64>,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    owner: u64,
) {
    if unit_voice_visit_interest.contains(&owner) {
        sounds.emit(SimSoundEvent::UnitVoiceVisit { owner });
    }
}

/// A deploy conversion's voice hand-off (UnitClass::Deploy
/// `0x00739971..0x007399B2`, BuildingClass::Mission_Selling
/// `0x0044A0D4..0x0044A115`). The audio owner moves the handle and latch;
/// a pending line's visit interest follows it to the new object.
pub(crate) fn move_unit_voice(
    unit_voice_visit_interest: &mut std::collections::BTreeSet<u64>,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    from: u64,
    to: u64,
) {
    if unit_voice_visit_interest.remove(&from) {
        unit_voice_visit_interest.insert(to);
    }
    sounds.emit(SimSoundEvent::UnitVoiceMoved { from, to });
}
