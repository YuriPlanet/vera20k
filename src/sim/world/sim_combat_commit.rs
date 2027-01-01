//! `Simulation` combat commits: fatal lifecycle stages, fire visits, wave and
//! direct damage receivers, cliff collapse, and under-attack and unit-lost events.

#[cfg(test)]
use std::collections::BTreeSet;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_aoe::AreaDamageReceiver;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::passenger;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::radar::RadarEventRequest;
use crate::sim::radar::RadarEventType;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::util::fixed_math::SimFixed;

use super::AresUnitLostLine;
use super::FrameChannel;
use super::FrameEffects;
#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::SimFireEvent;
use super::SimSoundEvent;
use super::Simulation;
use super::SimulationWallRuntimeHost;
use super::UninitContext;
use super::damage_consequences;
#[cfg(any(test, feature = "test-support"))]
use super::techno_ai;
use super::{CallFollowUp, Teardown};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::ares_tiberium::overlay_chain_reacts;
use crate::sim::entity_store::EntityStore;
use crate::sim::light_sources::publish_cell_lighting_levels;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::power_system::PowerStates;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::building_after_destruction::BuildingRubble;
use crate::sim::world::building_after_destruction::RubbleCell;
use crate::sim::world::building_after_destruction::building_after_destruction;
use crate::sim::world::client_world;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation_full;
use crate::sim::world::sim_object_admission::admit_wave;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::techno_ai::wave_update_context;

/// Grinding and warp weapons detonate at their owner. The caller commits
/// the resulting hit through the normal projectile damage path.
pub(crate) fn self_detonation(
    entities: &EntityStore,
    interner: &mut StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    object_id: u64,
    weapon_name: &str,
    damage_override: Option<i32>,
    rules: &RuleSet,
) -> Option<crate::sim::projectile::ProjectileDetonation> {
    let weapon = rules.weapon(weapon_name)?;
    let warhead_name = weapon.warhead.as_deref()?;
    let (object, object_status) = entities.get_with_status(object_id)?;
    let impact = crate::sim::movement::ground_pose::object_get_coords(
        object,
        object_status.on_bridge(),
        terrain,
    );
    let owner = object.owner();
    let warhead_ref = interner.intern(warhead_name);
    let weapon_ref = interner.intern(&weapon.id);
    let projectile = weapon
        .projectile
        .as_deref()
        .map(|name| interner.intern(name));
    Some(crate::sim::projectile::ProjectileDetonation {
        projectile_id: object_id,
        source_id: object_id,
        target: crate::sim::projectile::ProjectileTarget::Entity(object_id),
        impact: ProjectileCoord::new(impact.x, impact.y, impact.z),
        payload: crate::sim::projectile::ProjectilePayload::new(
            damage_override.unwrap_or(weapon.damage),
            warhead_ref,
            projectile,
            weapon.bright,
        )
        .with_installed_weapon(Some(weapon_ref))
        .with_source_house(Some(owner)),
        reason: crate::sim::projectile::ProjectileDetonationReason::GrindingWeapon,
    })
}

impl Simulation {
    /// The live CellClass level of a cell in the terrain the simulation owns,
    /// or `None` without terrain or off the map. Bridge-body and cliff writes
    /// update it, so readers never see a load-time copy.
    #[cfg(any(test, feature = "test-support"))]
    pub fn terrain_cell_level(&self, rx: u16, ry: u16) -> Option<u8> {
        terrain_cell_level(self.map.resolved_terrain.as_ref(), rx, ry)
    }
}

/// Unit's receiver retains a `Crashable=` type its Crash(0)
/// latched (`0x00738475`) and any other type's sinking hull
/// (`0x00738493`); their own AI terminal calls UnInit. A
/// Magnetron's drop raises the crash latch too, and keeps nothing.
fn retains_dying_hull(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        if interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.crashable)
        {
            entity.crash.is_crashing()
        } else {
            entity.sinking().is_active()
        }
    })
}

/// The live CellClass level of a cell in the terrain the simulation owns,
/// or `None` without terrain or off the map. Bridge-body and cliff writes
/// update it, so readers never see a load-time copy.
pub fn terrain_cell_level(terrain: Option<&ResolvedTerrainGrid>, rx: u16, ry: u16) -> Option<u8> {
    Some(terrain?.cell(rx, ry)?.level)
}

/// Resolve the CellClass identity returned by MapClass::Get_CellClass and
/// then dispatch its live GetTargetCoords virtual. Fixed-stride aliases
/// therefore use the returned real CellClass's canonical coordinate, while
/// misses retain and restamp the one process-global dummy identity.
pub(super) fn wave_cell_target_position(
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rx: u16,
    ry: u16,
) -> ProjectileCoord {
    wave_cell_target_position_in(terrain, shared_cell_dummy, terrain, rx, ry)
}

fn wave_cell_target_position_in(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    terrain: Option<&ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
) -> ProjectileCoord {
    use crate::sim::cell_rect::{CellRef, get_cellclass_fallback};

    match get_cellclass_fallback(terrain, i32::from(rx), i32::from(ry)) {
        CellRef::Real(cell) => crate::sim::projectile::cell_target_coord(terrain, cell.rx, cell.ry),
        CellRef::Dummy { cell } => {
            let live_dummy = if terrain.is_some() {
                cell
            } else {
                // A mapless lookup still addresses Simulation's retained
                // process dummy. The fallback supplies native i16 packing;
                // restamp only its coordinate so live level/slope/bridge
                // bytes remain authoritative.
                let coord = cell.snapshot().coord;
                let live_dummy = effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy);
                live_dummy.stamp_coord(coord.0, coord.1);
                live_dummy
            };
            crate::sim::projectile::dummy_cell_target_coord(&live_dummy)
        }
    }
}

impl Simulation {
    pub fn apply_fatal_lifecycle_stage(
        &mut self,
        rules: &RuleSet,
        stage: crate::sim::combat::FatalLifecycleStage,
        stable_id: u64,
        category: EntityCategory,
        mut uninit_context: UninitContext<'_>,
    ) {
        match stage {
            crate::sim::combat::FatalLifecycleStage::BeforeBuildingDestruction => {
                // Building442625..44264C, after Techno701900 has completed
                // its debris and synchronous death weapon. Garrison Scatter
                // draws belong here, before DestructionEffects442665 and its
                // foundation marks and survivors. True Cargo is independent:
                // DestructionEffects441F27 kills it after SpawnSurvivors.
                // Native execution: tools/spatial_oracle/building_garrison_fatal.json.
                if !category.is_structure() {
                    return;
                }
                // 442625 gates SellBuilding(0,0) at 44263B on CanBeOccupied.
                let object = self
                    .substrate
                    .entities
                    .get(stable_id)
                    .and_then(|entity| self.interner.object_type(entity.type_ref(), rules));
                if object.is_some_and(|object| object.can_be_occupied) {
                    passenger::garrison_eject::sell_building_occupants(
                        self,
                        rules,
                        stable_id,
                        passenger::garrison_eject::GarrisonEjectMode::Destroyed,
                        uninit_context.effects(),
                    );
                }
                //44264C precedes the recursive destruction effects.
                self.lighting_sources
                    .set_building_light_active(stable_id, false);
            }
            crate::sim::combat::FatalLifecycleStage::AfterDeathEffects => {
                if !matches!(category, EntityCategory::Unit | EntityCategory::Structure) {
                    return;
                }
                if retains_dying_hull(&self.substrate.entities, &self.interner, rules, stable_id) {
                    return;
                }
                // `BuildingClass::AfterDestruction @ 0x00441F60` follows the
                // dying building's UnInit and reads its type and Location.
                let destroyed_building = (category.is_structure())
                    .then(|| self.substrate.entities.get(stable_id))
                    .flatten()
                    .map(|building| {
                        (
                            building.type_ref(),
                            (building.position.rx(), building.position.ry()),
                        )
                    });
                self.uninit_with_context(stable_id, uninit_context.reborrow());
                // AfterDestruction's rubble arm, then its crate tail.
                if let Some((type_id, origin)) = destroyed_building
                    && let Some(after) = building_after_destruction(
                        &self.interner,
                        rules,
                        uninit_context.registry(),
                        type_id,
                    )
                {
                    if let Some(foundation) = after.rubble {
                        // The rubble arm (`0x00441F8A..0x004421A4`): each
                        // foundation cell that takes the rubble, then that
                        // cell's detach sweep (`0x0070D4A0`); last, the
                        // origin cell records the type.
                        let rubble = BuildingRubble::begin(
                            &self.substrate.entities,
                            &self.interner,
                            &self.map,
                            rules,
                            foundation,
                            origin,
                        );
                        for &cell in &rubble.cells {
                            match rubble.rubble_cell(
                                self.playfield_bounds(),
                                &self.substrate.entities,
                                &self.interner,
                                &mut self.dirty_cells,
                                &mut self.map,
                                rules,
                                after.registry,
                                cell,
                            ) {
                                RubbleCell::Stop => break,
                                RubbleCell::Skip => {}
                                RubbleCell::Detach => {
                                    self.stop_all_targeting_target(
                                        TargetKind::Cell(cell.0, cell.1),
                                        rules,
                                        uninit_context.effects(),
                                    );
                                }
                            }
                        }
                        if let Some(grid) = self.map.overlay_grid.as_mut() {
                            grid.set_rubble_building_type(origin.0, origin.1, type_id);
                        }
                    }
                    super::building_after_destruction::place_crate_beneath(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &self.debug_tools,
                        &mut self.object_placement_scope,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.load_objects,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.lighting_sources,
                        &mut self.projectiles,
                        &self.houses,
                        &mut self.map,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        &after,
                        origin,
                    );
                }
            }
        }
    }

    /// The receiver fixture's combat pass over this world
    /// ([`crate::sim::combat::world_fire::tick_combat`]).
    #[cfg(test)]
    pub(super) fn tick_combat_with_fatal_lifecycle(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        tick_ms: u32,
        logic_order: &[u64],
        fire_suppressed: &BTreeSet<u64>,
        projectile_detonations: &[crate::sim::projectile::ProjectileDetonation],
        frame_effects: &mut FrameEffects<'_>,
    ) -> crate::sim::combat::CombatTickResult {
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        let mut result = crate::sim::combat::world_fire::tick_combat(
            self,
            &mut run,
            rules,
            overlay_registry,
            tick_ms,
            logic_order,
            fire_suppressed,
            projectile_detonations,
        );
        result.consequences.finish_navigation(run.finish());
        result
    }

    /// Live class and mission FireAt deliveries finish before the next
    /// dynamic Logic object slot. The caller retains frame invalidations.
    pub fn commit_fire_visit(
        &mut self,
        visit: crate::sim::combat::world_fire::FireVisit,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> damage_consequences::DamageCommitReceipt {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::FIRING);
        // The stand-in module's gate: the Gattling oracle tests in
        // vera20k-headless install it through test-support, not cfg(test).
        #[cfg(any(test, feature = "test-support"))]
        if let crate::sim::combat::world_fire::FireVisit::Building { id, shot } = &visit
            && crate::sim::combat::receiver_fixture::substitute_building_fire(
                &self.session,
                &mut self.substrate,
                *id,
                *shot,
                rules,
            )
        {
            return damage_consequences::DamageCommitReceipt {
                structure_destroyed: false,
                bridge_state_changed: false,
            };
        }
        #[cfg(any(test, feature = "test-support"))]
        let observed_direct = match &visit {
            crate::sim::combat::world_fire::FireVisit::Direct { id, .. } => Some(*id),
            crate::sim::combat::world_fire::FireVisit::Building { id, .. } => Some(*id),
            _ => None,
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Some(id) = observed_direct {
            crate::sim::combat::receiver_fixture::observe_fire_visit(self, id, "entry");
        }
        // A visit that holds no target emits nothing, so its transaction would
        // commit nothing: it ends here (VERA-only, results unchanged).
        if crate::sim::combat::world_fire::visit_without_target(
            &mut self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &mut self.main_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.super_weapons,
            &visit,
            rules,
            frame_effects,
        ) {
            return damage_consequences::DamageConsequences::no_fire(&self.map)
                .map(|pending| pending.commit(self, rules, frame_effects))
                .unwrap_or_default();
        }
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        let mut emit = crate::sim::combat::CombatEmit::default();
        let mut pings = Vec::new();
        crate::sim::combat::world_fire::visit_fire(
            self,
            &mut run,
            visit,
            rules,
            overlay_registry,
            &mut emit,
            &mut pings,
        );
        // A plain bullet's shot commits nothing of its own, so what it left
        // for the world (a Wasm module's `ProjectileIncoming`) applies here.
        self.apply_call_follow_ups(rules, run.effects());
        let crate::sim::combat::CombatEmit {
            effects,
            fire_events,
            // The receiver has already committed the other effects.
            ..
        } = emit;
        let receipt = damage_consequences::DamageConsequences::live_fire(
            effects,
            pings,
            run.finish(),
            fire_events,
        )
        .commit(self, rules, frame_effects);
        #[cfg(any(test, feature = "test-support"))]
        if let Some(id) = observed_direct {
            crate::sim::combat::receiver_fixture::observe_fire_visit(self, id, "return");
        }
        receipt
    }

    /// Commit completed detonations through the Bullet receiver chain: a
    /// Bullet's own, while its current Logic slot and physical object are still
    /// present (the caller retires it only after this transaction returns), or
    /// the shots an attached effect, a shield or a crit fires. Returns whether
    /// a bridge changed.
    pub fn commit_projectile_detonations(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        detonations: &[crate::sim::projectile::ProjectileDetonation],
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if detonations.is_empty() {
            return false;
        }
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        // One visit's detonations are one bullet's.
        self.projectiles
            .begin_detonation(detonations[0].projectile_id);
        let commit = crate::sim::combat::world_receiver::commit_projectiles(
            self,
            &mut run,
            detonations,
            rules,
            overlay_registry,
        );
        self.projectiles.end_detonation();
        let terrain_navigation_changed_cells = run.finish();

        #[cfg(any(test, feature = "test-support"))]
        if let Some(fixture) = self.receiver_fixture.as_mut() {
            let changed = commit.effects.bridge_state_changed;
            fixture
                .tail_effects
                .push((commit.effects, commit.under_attack_events));
            return changed;
        }
        damage_consequences::DamageConsequences::immediate(
            commit.effects,
            commit.under_attack_events,
            terrain_navigation_changed_cells,
        )
        .commit(self, rules, frame_effects)
        .bridge_state_changed
    }
}

/// `weapon_index` is FireAt's own argument; `overlay_registry` reaches
/// the constructor's immediate update.
pub(crate) fn commit_fired_wave(
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    terrain_objects: &mut crate::sim::terrain_object::TerrainObjectStore,
    session: &ScenarioSession,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    waves: &mut WaveStore,
    active_wave_links: &mut ActiveWaveLinks,
    houses: &Houses,
    map: &WorldMap,
    power_states: &PowerStates,
    rules: &RuleSet,
    event: &SimFireEvent,
    wave_type: u8,
    weapon_index: i32,
) {
    if let Some(wave) = prepare_fired_wave(
        &substrate.entities,
        interner,
        &*terrain_objects,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        rules,
        event,
        wave_type,
        weapon_index,
    ) {
        // Ares CreateWave (Ares.dll 10055160) stores the BYTE weapon index
        // in the owner's TechnoExt before the constructor runs.
        if rules.ares()
            && let Some(owner) = substrate.entities.get_mut(event.attacker_id)
        {
            owner.record_ares_wave_weapon_slot(weapon_index as u8);
        }
        admit_fired_wave(
            substrate,
            bombs,
            interner,
            terrain_objects,
            session,
            native_unique_ids_slot,
            fog,
            alliances,
            lifecycle_test_events,
            waves,
            active_wave_links,
            houses,
            map,
            power_states,
            event.attacker_id,
            wave,
            rules,
        );
    }
}

/// Read the firing transaction directly; construction never installs a second
/// entity, map, house or RNG authority into the world.
pub(super) fn prepare_fired_wave(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    event: &SimFireEvent,
    wave_type: u8,
    weapon_index: i32,
) -> Option<crate::sim::wave::Wave> {
    // Only Ares (TechnoClass_Fire_OtherWaves 10056E60) creates the TS
    // laser types 1 and 2.
    debug_assert!(matches!(wave_type, 0 | 3) || (rules.ares() && wave_type < 3));
    let target = match event.target {
        // FireAt aims at the target's vt+0xA4 (`0x006FE1EE`), including
        // a Building's TargetCoordOffset. Wave AI later reads +58 instead.
        crate::sim::combat::TargetKind::Entity(_) => {
            crate::sim::combat::fire_coord::effect_target_coordinate(
                entities,
                interner,
                terrain_objects,
                terrain,
                shared_cell_dummy,
                rules,
                crate::sim::combat::target_projectile_target(
                    event.target,
                    terrain_objects,
                    terrain,
                ),
            )?
        }
        crate::sim::combat::TargetKind::Cell(rx, ry) => {
            wave_cell_target_position(terrain, shared_cell_dummy, rx, ry)
        }
    };
    let wave = if rules.ares() {
        // Ares TechnoClass_Fire_SonicWave/OtherWaves (Ares.dll 10056EF0/
        // 10056E60, hooks 0x6FF449/0x6FF5F5) build both through CreateWave
        // 10055160, which passes &[ESP+0x44] first and &[ESP+0x88] second,
        // and registers the firing weapon in WaveExt.
        crate::sim::wave::Wave::new_owned(
            wave_type,
            event.attacker_id,
            event.target,
            event.fire_coord,
            target,
        )
        .with_ares_weapon(event.weapon_id)
    } else {
        // Sonic 0x006FF465 and Magnetic 0x006FF63C pass the constructor
        // &[ESP+0x88], this target coordinate (0x006FE204), first and
        // &[ESP+0x44], the launch source (`event.fire_coord`: GetFLH or a
        // Dropping projectile's GetCoords), second.
        crate::sim::wave::Wave::new_owned(
            wave_type,
            event.attacker_id,
            event.target,
            target,
            event.fire_coord,
        )
    };
    // NPatch item 14 (#2944): the wave carries FireAt's weapon index so its
    // geometry and sonic damage do not fall back to slot 0. Stock keeps
    // `None`, so the hardcoded primary and the state hash stand.
    let wave = if rules.waves_follow_emitting_weapon() {
        wave.with_emitting_weapon_index(weapon_index)
    } else {
        wave
    };
    Some(wave)
}

/// Commit identity, constructor cleanup and immediate Logic admission in their
/// original order. The receiver keeps ownership of all combat/map state.
pub(super) fn admit_fired_wave(
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    terrain_objects: &mut crate::sim::terrain_object::TerrainObjectStore,
    session: &ScenarioSession,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    waves: &mut WaveStore,
    active_wave_links: &mut ActiveWaveLinks,
    houses: &Houses,
    map: &WorldMap,
    power_states: &PowerStates,
    attacker_id: u64,
    mut wave: crate::sim::wave::Wave,
    rules: &RuleSet,
) {
    let stable_id = substrate.allocate_stable_id();
    if !wave.constructor_distance_is_live(session.map_exceeds_original_size()) {
        // Constructor UnInit precedes registration and unique identity,
        // but FireAt stores the returned dead pointer. The stable id only
        // represents that same-frame deferred cleanup window.
        waves.spawn(stable_id, wave);
        active_wave_links.link(attacker_id, stable_id);
        substrate
            .call_follow_ups
            .push(CallFollowUp::Teardown(Teardown::Retire { id: stable_id }));
        return;
    }
    // 75EAA4 calls Create_ID410230 only after the short-distance abort.
    // The Scenario-owned cursor is separate from Rust's stable handle;
    // this chain has no consumer of the Wave's numeric ID itself.
    next_native_runtime_id(&mut *native_unique_ids_slot);
    // Constructor75E950 runs an immediate Update_Wave762AF0, including
    // current target+58 and GetFLH(0), before the first Logic AI visit.
    let context = wave_update_context(
        &substrate.occupancy,
        &substrate.entities,
        &substrate.spawn_managers,
        bombs,
        &substrate.voxel_anims,
        interner,
        &*terrain_objects,
        session,
        fog,
        alliances,
        &*active_wave_links,
        houses,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        map.overlay_grid.as_ref(),
        power_states,
        &wave,
        rules,
    );
    let terminal = wave.initialize(context, map.resolved_terrain.as_ref());
    admit_wave(
        &mut *substrate,
        &mut *lifecycle_test_events,
        &mut *waves,
        stable_id,
        wave,
    );
    active_wave_links.link(attacker_id, stable_id);
    if terminal {
        substrate
            .call_follow_ups
            .push(CallFollowUp::Teardown(Teardown::Retire { id: stable_id }));
    }
}

/// [`commit_fired_wave`] and [`admit_fired_wave`] as their world caller
/// makes them, with the retire they may leave applied right after.
#[cfg(test)]
impl Simulation {
    pub(crate) fn commit_fired_wave(
        &mut self,
        rules: &RuleSet,
        event: &SimFireEvent,
        wave_type: u8,
        weapon_index: i32,
    ) {
        commit_fired_wave(
            &mut self.substrate,
            &self.bombs,
            &self.interner,
            &mut self.terrain_objects,
            &self.session,
            &mut self.native_unique_ids,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.waves,
            &mut self.active_wave_links,
            &self.houses,
            &self.map,
            &self.power_states,
            rules,
            event,
            wave_type,
            weapon_index,
        );
        self.apply_call_follow_ups(rules, &mut FrameEffects::default());
    }

    pub(super) fn admit_fired_wave(
        &mut self,
        attacker_id: u64,
        wave: crate::sim::wave::Wave,
        rules: &RuleSet,
    ) {
        admit_fired_wave(
            &mut self.substrate,
            &self.bombs,
            &self.interner,
            &mut self.terrain_objects,
            &self.session,
            &mut self.native_unique_ids,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.waves,
            &mut self.active_wave_links,
            &self.houses,
            &self.map,
            &self.power_states,
            attacker_id,
            wave,
            rules,
        );
        self.apply_call_follow_ups(rules, &mut FrameEffects::default());
    }
}

impl Simulation {
    /// Visit the non-Techno Logic objects from `first_tail_id` on, for
    /// fixtures that run without the live object pass (the receiver fixture's
    /// combat pass, a bullet's flight frames). FireAt appends each bullet,
    /// muzzle anim and wave to the Logic vector as it fires, and
    /// `LogicClass::PerTickUpdate` re-reads the vector's length after every AI
    /// call (`0x0055B613`), so those objects take their first AI later in the
    /// same pass, in append order; an Inviso bullet detonates on that visit.
    /// Anything they append in turn (explosion anims) follows. A detonated
    /// bullet leaves the vector (`LogicClass::Remove @ 0x0055BAE0`), which
    /// shifts the next entry into its slot, and the cursor moves past it: that
    /// entry waits a frame. Production firers append inside the live pass.
    #[cfg(any(test, feature = "test-support"))]
    pub fn visit_combat_tail(
        &mut self,
        first_tail_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let mut bridge_state_changed = false;
        let mut index = 0;
        let prev_deferred = self.substrate.logic.is_deferred_removals();
        self.substrate.logic.flush_deferred_removals();
        while index < self.substrate.logic.len() {
            let stable_id = self.substrate.logic.as_slice()[index];
            if stable_id >= first_tail_id && !self.substrate.entities.contains(stable_id) {
                bridge_state_changed |= self
                    .object_ai_visit_one_with_effects(
                        stable_id,
                        rules,
                        &mut techno_ai::ObjectAiCtx {
                            effects: frame_effects.reborrow(),
                            overlay_registry,
                            ..techno_ai::ObjectAiCtx::default()
                        },
                    )
                    .bridge_state_changed;
            }
            index += 1;
        }
        if prev_deferred {
            self.substrate.logic.begin_deferred_removals();
        }
        bridge_state_changed
    }

    /// Walk one Wave damage request in recorded-cell and current Cell-list
    /// order. Each receiver commits before the next occupant is selected, so
    /// fatal UnInit and nested effects are visible to the remaining walk.
    /// This is the receiver walk of `WaveClass::DamageArea` (`0x0075F330`).
    pub(super) fn commit_logic_wave_damage_request(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        request: &crate::sim::wave::WaveDamageRequest,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        // DamageArea reads WaveClass+0x1D4 at the call boundary. Health and
        // Rust death-animation state do not null that pointer; only the exact
        // PointerExpired callback does. Revalidate the buffered fixture path
        // against the live Wave so an intervening owner UnInit still aborts.
        if self
            .waves
            .get(request.wave_id)
            .and_then(|wave| wave.owner_id())
            != Some(request.firer_id)
        {
            return;
        }

        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        // Wave's synchronous receiver (0x0075F42C) can detonate a DeathWeapon
        // at 0x0070D782. Zero-delay/default-Start impact Anim construction
        // (0x00469C93 -> 0x00422702/0x00424D5A) accesses the live smudge map
        // before returning. Keep that authority resident through recursion.
        // Evidence: active gamemd.exe bodies and caller instructions.
        let mut effects = crate::sim::combat::DeathEffects::default();
        let mut under_attack_events = Vec::new();

        for recorded in &request.recorded_cells {
            let cell = recorded.current_cell(self.map.resolved_terrain.as_ref());
            let Some(hit) = wave_cell_hit(
                &self.waves,
                &self.substrate.entities,
                &mut self.interner,
                rules,
                request,
            ) else {
                break;
            };
            // The shared dummy is still a native CellClass entry, so the
            // GetWeapon(0) call above belongs to it too. Its final stamped
            // coordinate cannot own a real cell list, wall, or cliff.
            if !cell.real {
                continue;
            }
            let (Ok(rx), Ok(ry)) = (u16::try_from(cell.rx), u16::try_from(cell.ry)) else {
                continue;
            };
            let layer = if crate::sim::cell_kernel::selects_infantry_bridge_layer(
                cell.structural_bridge,
                cell.level as u8,
                request.wave_z,
            ) {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            let mut shared_damage = hit.ambient_damage;
            let mut current = wave_cell_objects(
                &self.substrate.occupancy,
                &self.terrain_objects,
                (rx, ry),
                layer,
            )
            .first()
            .copied();
            while let Some(object) = current {
                if let Some(receiver) = wave_cell_receiver(
                    &self.waves,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    request.wave_id,
                    &hit,
                    object,
                    (rx, ry),
                    shared_damage,
                ) {
                    #[cfg(any(test, feature = "test-support"))]
                    self.trace_lifecycle_for_test(LifecycleTestEvent::WaveDamageReceiverSelected {
                        wave_id: request.wave_id,
                        target_id: match object {
                            CellObjectMember::Entity(id) | CellObjectMember::Terrain(id) => id,
                        },
                        scenario_rng_state: self.scenario_rng.state(),
                    });
                    let (nested, damage) = crate::sim::combat::world_receiver::commit_receiver(
                        self,
                        &mut run,
                        receiver,
                        rules,
                        overlay_registry,
                        &mut under_attack_events,
                    );
                    shared_damage = damage;
                    effects.append(nested);
                }

                // Native loads current->NextObject only after its callback.
                // If UnInit unlinked the current object, its represented
                // list link is gone and this walk terminates; a casualty its
                // predecessor links past keeps it.
                current = self.substrate.occupancy.next_member(
                    rx,
                    ry,
                    layer,
                    self.terrain_objects.members_at((rx, ry)),
                    object,
                );
            }

            // ChainReaction's Wave-tail callee (75F44A..75F45F) is a bare
            // RET; Ares 3.0 fills it with CellChainReact (10050DD0). Wall
            // damage follows receivers and reloads raw AmbientDamage,
            // ignoring the shared mutable occupant value.
            if rules.ares()
                && overlay_chain_reacts(self.map.overlay_grid.as_ref(), (rx, ry), overlay_registry)
            {
                self.ares_cell_chain_react((rx, ry), rules, overlay_registry, run.effects());
            }
            let wall = damage_wave_cell_wall(
                self.playfield_bounds,
                &self.substrate,
                &self.interner,
                &mut self.scenario_rng,
                &mut self.map,
                &mut self.dirty_cells,
                rules,
                overlay_registry,
                &hit,
                (rx, ry),
            )
            .unwrap_or_default();
            #[cfg(any(test, feature = "test-support"))]
            effects.wall_mutations.extend(wall.mutations);
            // Fix Original Gameplay Bugs: the wave's wall damage
            // (480CB0 at 75F46E) has no detach sweep, so whoever
            // force-fires the wall keeps firing at the ground (Phobos
            // 0x480EF6, 0x4808A9).
            if rules.detaches_destroyed_wall_targets() {
                for (wall_x, wall_y) in wall.destroyed_cells {
                    self.stop_all_targeting_target(
                        TargetKind::Cell(wall_x, wall_y),
                        rules,
                        run.effects(),
                    );
                }
            }

            // The cliff tail is independent of damage magnitude and
            // Warhead.
            self.roll_cliff_collapse(rx, ry, rules, overlay_registry, run.effects(), &mut effects);
        }

        let terrain_navigation_changed_cells = run.finish();
        if let Some(terrain) = self.map.resolved_terrain.as_ref() {
            self.map.real_cell_bridge_flags_0x1180 =
                terrain.capture_real_cell_bridge_flags_0x1180();
        }
        damage_consequences::DamageConsequences::immediate(
            effects,
            under_attack_events,
            terrain_navigation_changed_cells,
        )
        .commit(self, rules, frame_effects);
    }

    /// The destroyable-cliff roll Wave `DamageArea` and the railgun line
    /// (`0x0070CAE9..0x0070CB2B` at the ground hit, `0x0070CC05..0x0070CC39`
    /// on a Cell target) share. A cell whose tile is a destroyable cliff
    /// (`CellClass::Tile_Is_DestroyableCliff @ 0x00486900`) spends one Scenario
    /// `RandomRanged(0, 99)` draw, including signed chances outside 0..=100,
    /// and collapses (`MapClass::CollapseCliff @ 0x00581140`) when the draw is
    /// below `[CombatDamage] CollapseChance`.
    pub(crate) fn roll_cliff_collapse(
        &mut self,
        rx: u16,
        ry: u16,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        #[cfg_attr(
            not(any(test, feature = "test-support")),
            allow(
                unused_variables,
                reason = "only the test-support receiver records into it"
            )
        )]
        effects: &mut crate::sim::combat::DeathEffects,
    ) {
        let playfield_bounds = self.playfield_bounds();
        let Some(collapse) = collapse_rolled_cliff(
            playfield_bounds,
            &self.substrate.entities,
            &self.interner,
            &mut self.scenario_rng,
            &mut self.lighting_sources,
            &mut self.map,
            rules,
            overlay_registry,
            (rx, ry),
        ) else {
            return;
        };
        // Pass three's externally represented effects remain
        // strictly interleaved: detach this CellClass target,
        // then dirty this radar cell, in old-TMP row order.
        for &coord in &collapse.original_footprint {
            // Map5814D4/581BE6:70D4A0 then radar, per old footprint cell.
            let _receipt = self.stop_all_targeting_target(
                TargetKind::Cell(coord.0, coord.1),
                rules,
                frame_effects,
            );
            #[cfg(any(test, feature = "test-support"))]
            effects.cell_target_detaches.extend(_receipt.cell_detaches);
            self.dirty_cells.mark_radar([coord]);
        }
        for &coord in &collapse.original_footprint {
            self.dirty_cells.mark_tactical_once(coord);
        }

        // Resolve the three types in native order, then make
        // two row-major attempts at each of the 15 grid cells.
        // Every representable allocation is successful, so
        // each attempt consumes type, X, Y, and delay draws.
        let anim_types = crate::rules::effect_asset_catalog::CLIFF_COLLAPSE_ANIMS
            .map(|name| self.interner.intern(name));
        for &cell in &collapse.animation_cells {
            for _ in 0..2 {
                let (descriptor, world_coord) = cliff_collapse_anim(
                    &mut self.scenario_rng,
                    self.map.resolved_terrain.as_ref(),
                    anim_types,
                    cell,
                );
                // AnimClass construction completes before the
                // next attempt selects its type. This matters
                // when the selected AnimType consumes Scenario
                // RNG for RandomRate during construction.
                let _ = self.spawn_anim_at_world(rules, descriptor, world_coord);
            }
        }
        let terrain = self
            .map
            .resolved_terrain
            .as_ref()
            .expect("collapse terrain retained");
        for &(cell_x, cell_y) in &collapse.changed_cells {
            if let Some(cell) = terrain.cell(cell_x, cell_y) {
                self.map.dynamic_terrain_cells.record(cell);
            }
        }
    }

    /// Complete one direct object ReceiveDamage call before its caller resumes:
    /// a Techno's or a Terrain object's, whose `ignore_defenses` argument its
    /// event carries. Unlike Apply_area_damage, a direct call has no collected
    /// area or area-wide Iron Curtain isolation decision. Nested deaths, world
    /// mutations and their publication finish before a live cell-list caller
    /// reads its successor.
    pub fn commit_direct_damage_receiver(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        receiver: impl Into<crate::sim::combat::combat_aoe::AreaDamageReceiver>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> damage_consequences::DamageCommitReceipt {
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        let mut under_attack_events = Vec::new();
        let (effects, _) = crate::sim::combat::world_receiver::commit_receiver(
            self,
            &mut run,
            receiver.into(),
            rules,
            overlay_registry,
            &mut under_attack_events,
        );
        damage_consequences::DamageConsequences::immediate(
            effects,
            under_attack_events,
            run.finish(),
        )
        .commit(self, rules, frame_effects)
    }

    /// `ReceiveDamage(&Health, 0, C4Warhead=, NULL, 1, 1, NULL)` (vt+0x16C):
    /// the self-destruct that ends a locomotor's owner when it has nowhere
    /// to go, in Fly's Stop_Moving (`0x004CD0CD`) and landing retry
    /// (`0x004CEBC7`), Jumpjet's Stop_Moving (`0x0054B6B6`), and Tunnel's
    /// Stop_Moving (`0x00728C00`) and ProcessDigging (`0x00729580`). Native
    /// passes the Health field itself; this uses the shared bridge_ground stock
    /// C4Warhead=Super fatal-path quotient, not general aliased packet
    /// support: override-only early damage-pointer writes remain outside it.
    /// Tests only: it leaves the damage for
    /// [`Simulation::apply_call_follow_ups_for_test`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn receive_own_health_c4(&mut self, id: u64, rules: &RuleSet) {
        receive_own_health_c4(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &mut self.interner,
            id,
            rules,
        )
    }
}

/// What a collapsed cliff leaves for its detach, dirty and animation passes.
struct CliffCollapse {
    original_footprint: Vec<(u16, u16)>,
    animation_cells: Vec<(i16, i16)>,
    changed_cells: Vec<(u16, u16)>,
}

/// The terrain half of [`Simulation::roll_cliff_collapse`]: the draw, then the
/// collapse's two sparse stamps and everything they publish before any detach.
/// `None` when the cell is no destroyable cliff or the draw spares it.
fn collapse_rolled_cliff(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    map: &mut WorldMap,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    (rx, ry): (u16, u16),
) -> Option<CliffCollapse> {
    let terrain = map
        .resolved_terrain
        .as_mut()
        .filter(|terrain| terrain.is_destroyable_cliff(rx, ry))?;
    let chance_draw = rng.next_range_u32_inclusive(0, 99) as i32;
    if chance_draw >= rules.combat_damage.collapse_chance {
        return None;
    }
    let mutation = terrain.collapse_destroyable_cliff_terrain(
        rx,
        ry,
        overlay_registry.and_then(|registry| registry.cliff_back_rock()),
        |cell_x, cell_y| {
            if let Some(grid) = map.overlay_grid.as_mut() {
                let _ = grid.clear_overlay(cell_x, cell_y);
            }
            if let Some(grid) = map.smudge_grid.as_mut() {
                let _ = grid.clear_cell_slot(cell_x, cell_y);
            }
        },
    )?;
    // Cliff stamps change Cell+11B without refreshing
    // retained lighting; publish geometry before any later
    // ordered source/owner callback samples these cells.
    publish_cell_lighting_levels(
        lighting_sources,
        map.resolved_terrain.as_ref(),
        mutation
            .original_footprint
            .iter()
            .chain(&mutation.changed_cells)
            .copied(),
    );
    // Native performs one complete zone rebuild after the
    // two sparse stamps and before its three footprint
    // passes. The Rust navigation owner rebuilds all
    // movement zones as the corresponding single unit.
    if let (Some(zones), Some(terrain)) = (map.zone_grid.as_mut(), map.resolved_terrain.as_ref()) {
        for &(rx, ry) in &mutation.recalculated_cells {
            let _ = zones.refresh_base_cell_attributes_at(terrain, rx, ry);
        }
    }
    rebuild_dynamic_navigation_full(
        playfield_bounds,
        entities,
        interner,
        &mut map.zone_grid,
        &mut map.path_grid,
        &mut map.structure_navigation_cells,
        map.resolved_terrain.as_ref(),
        map.bridge_state.as_ref(),
        map.overlay_grid.as_ref(),
        rules,
    );
    Some(CliffCollapse {
        original_footprint: mutation.original_footprint,
        animation_cells: mutation.animation_cells,
        changed_cells: mutation.changed_cells,
    })
}

/// One attempt of a cliff collapse's debris: its type, Y, X and delay draws,
/// and the anim they make at `cell`.
fn cliff_collapse_anim(
    rng: &mut SimRng,
    terrain: Option<&ResolvedTerrainGrid>,
    anim_types: [InternedId; 3],
    (cell_x, cell_y): (i16, i16),
) -> (
    crate::sim::components::AnimClassSpawnDescriptor,
    crate::sim::anim_class::AnimWorldCoord,
) {
    let type_index = rng.next_range_u32_inclusive(0, 2) as usize;
    // 0x0058173A..0x005817C1, 0x00581E40..0x00581EC7: the
    // first draw offsets Y, the second X.
    let jitter_y = rng.next_range_u32_inclusive(0, 16) as i32 - 8;
    let jitter_x = rng.next_range_u32_inclusive(0, 24) as i32 - 12;
    let level = terrain
        .expect("collapse terrain retained")
        .collapse_animation_level(cell_x, cell_y);
    let delay = rng.next_range_u32_inclusive(0, 2) as u16;
    let world_coord = crate::sim::anim_class::AnimWorldCoord {
        x: i32::from(cell_x)
            .wrapping_mul(256)
            .wrapping_add(128)
            .wrapping_add(jitter_x),
        y: i32::from(cell_y)
            .wrapping_mul(256)
            .wrapping_add(128)
            .wrapping_add(jitter_y),
        z: i32::from(level).wrapping_mul(104),
    };
    let mut descriptor = crate::sim::components::AnimClassSpawnDescriptor::new(
        anim_types[type_index],
        cell_x as u16,
        cell_y as u16,
        SimFixed::from_num(128 + jitter_x),
        SimFixed::from_num(128 + jitter_y),
        level as u8,
    );
    descriptor.delay = delay;
    descriptor.loop_count = 1;
    descriptor.draw_flags = 0x600;
    descriptor.z_adjust = 0;
    descriptor.reverse = false;
    (descriptor, world_coord)
}

/// What the wave's weapon does to one recorded cell.
struct WaveCellHit<'r> {
    ambient_damage: i32,
    /// `AmbientDamage.Warhead`, else `Warhead=`: every receiver and the wall
    /// check of the cell take it.
    warhead_name: &'r str,
    warhead_ref: InternedId,
    /// The wave's own target is not hurt.
    ignore_target: bool,
}

/// GetWeapon(0) is re-entered exactly once per cell, with the owner's current
/// rank. `None` for a null owner, weapon or warhead, which aborts DamageArea
/// before any receiver, wall, cliff, or RNG work.
fn wave_cell_hit<'r>(
    waves: &WaveStore,
    entities: &EntityStore,
    interner: &mut StringInterner,
    rules: &'r RuleSet,
    request: &crate::sim::wave::WaveDamageRequest,
) -> Option<WaveCellHit<'r>> {
    let wave = waves.get(request.wave_id)?;
    let firer = entities.get(wave.owner_id()?)?;
    let object_type = interner.object_type(firer.type_ref(), rules)?;
    // Ares WaveClass_DamageCell (Ares.dll 10056FA0, hook
    // 0x75F38F) skips GetWeapon(0) for the wave's own weapon.
    // NPatch item 14 (#2944) re-selects the emitting FireAt slot;
    // a slot with no weapon aborts the area like a null
    // GetWeapon result, without falling back to the primary.
    let emitting = || {
        rules
            .waves_follow_emitting_weapon()
            .then(|| wave.emitting_weapon_index())
            .flatten()
    };
    let weapon_name = if let Some(weapon) = request.ares_weapon {
        Some(interner.resolve(weapon))
    } else if let Some(index) = emitting() {
        crate::sim::combat::combat_weapon::own_weapon(firer, object_type, index, rules)
            .and_then(|record| record.weapon_id)
    } else {
        crate::sim::combat::combat_weapon::own_weapon(firer, object_type, 0, rules)
            .and_then(|record| record.weapon_id)
    };
    let weapon = rules.weapon(weapon_name?)?;
    // Phobos `WaveClass_DamageAI_AmbientDamageWarhead` (0x75F39D):
    // `AmbientDamage.Warhead` takes the place of `Warhead=` for
    // every receiver and the wall check of this cell.
    let warhead_name = weapon.ambient_damage_warhead(rules)?;
    Some(WaveCellHit {
        ambient_damage: weapon.ambient_damage,
        warhead_name,
        warhead_ref: interner.intern(warhead_name),
        // Phobos `WaveClass_DamageAI_AmbientDamageIgnoreTarget`
        // (0x75F415): the per-weapon answer 0x75F39D stored for the
        // owner's weapon skips the wave's own target.
        ignore_target: weapon.ambient_damage_ignore_target(
            rules.phobos(),
            rules.phobos_globals.ambient_damage_ignore_target,
        ),
    })
}

/// The cell's object list `WaveClass::DamageArea @ 0x0075F330` walks (the
/// bridge layer's when its height test picks it), in its current order.
fn wave_cell_objects(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    cell: (u16, u16),
    layer: MovementLayer,
) -> Vec<CellObjectMember> {
    occupancy
        .cell_objects(cell.0, cell.1, layer, terrain_objects.members_at(cell))
        .collect()
}

/// The hit on one object of the cell's list, or `None` for one the wave
/// passes: its firer, an object no longer live there, or its ignored target.
/// Wave75F3E9 reads its current owner again for the comparison and arg4. A
/// prior callback can have cleared it; arg7 is always null.
fn wave_cell_receiver(
    waves: &WaveStore,
    entities: &EntityStore,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    wave_id: u64,
    hit: &WaveCellHit<'_>,
    object: CellObjectMember,
    (rx, ry): (u16, u16),
    damage: i32,
) -> Option<AreaDamageReceiver> {
    let wave = waves.get(wave_id);
    let firer = wave.and_then(|wave| wave.owner_id());
    let (CellObjectMember::Entity(id) | CellObjectMember::Terrain(id)) = object;
    let reached = match object {
        CellObjectMember::Entity(_) => Some(id) != firer && entities.is_live_on_map(id),
        CellObjectMember::Terrain(_) => terrain_objects
            .get(id)
            .is_some_and(|tree| tree.is_live() && tree.health() > 0),
    };
    // Wave75F415 compares WaveClass+0xBC Target with the
    // receiver's ObjectClass* for every object, terrain
    // included.
    let ignored = hit.ignore_target
        && wave.and_then(|wave| wave.target_ref()) == Some(TargetKind::Entity(id));
    (reached && !ignored).then(|| match object {
        CellObjectMember::Entity(_) => crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            damage,
            0,
            firer.unwrap_or(crate::sim::combat::RAD_NO_ATTACKER),
            None,
            hit.warhead_ref,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        )
        .into(),
        CellObjectMember::Terrain(_) => crate::sim::combat::TerrainDamageEvent {
            stable_id: id,
            rx,
            ry,
            damage,
            distance_leptons: 0,
            warhead_ref: hit.warhead_ref,
            near_center_ic_isolation_eligible: false,
            ignore_defenses: false,
            damage_writeback: None,
        }
        .into(),
    })
}

/// The cell's wall, hurt after the receivers with the raw AmbientDamage: the
/// shared mutable occupant value is ignored.
fn damage_wave_cell_wall(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    rng: &mut SimRng,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    hit: &WaveCellHit<'_>,
    (rx, ry): (u16, u16),
) -> Option<crate::sim::overlay_grid::WallDamageResult> {
    let grid = map.overlay_grid.as_mut()?;
    let registry = overlay_registry?;
    let flags = registry.flags(grid.cell(rx, ry).overlay_id?)?;
    // Ares 3.0 WaveClass_DamageCell_Wall (1005D7A0, hook
    // 0x75F46E): only a weapon whose Warhead is `Wall=yes`
    // damages the wall.
    if !flags.wall
        || rules.wave_wall_needs_wall_warhead()
            && !rules
                .warhead(hit.warhead_name)
                .is_some_and(|warhead| warhead.wall)
    {
        return None;
    }
    let mut host = SimulationWallRuntimeHost {
        buildings: substrate.wall_buildings(interner, rules),
        dirty_cells,
        zone_grid: &mut map.zone_grid,
        path_grid: &mut map.path_grid,
        bridge_state: map.bridge_state.as_ref(),
        playfield_bounds,
    };
    Some(
        crate::sim::overlay_grid::damage_wall_overlay_with_runtime_host(
            grid,
            registry,
            map.resolved_terrain.as_mut(),
            crate::sim::overlay_grid::WallPointerTarget::Real(rx, ry),
            hit.ambient_damage,
            rules.adjacent_wall_damage(),
            rng,
            Some(&mut host),
            rules.general.collapse_isolated_fences,
        ),
    )
}

/// `ReceiveDamage(&Health, 0, C4Warhead=, NULL, 1, 1, NULL)` (vt+0x16C):
/// the self-destruct that ends a locomotor's owner when it has nowhere
/// to go, in Fly's Stop_Moving (`0x004CD0CD`) and landing retry
/// (`0x004CEBC7`), Jumpjet's Stop_Moving (`0x0054B6B6`), and Tunnel's
/// Stop_Moving (`0x00728C00`) and ProcessDigging (`0x00729580`). Native
/// passes the Health field itself; this uses the shared bridge_ground stock
/// C4Warhead=Super fatal-path quotient, not general aliased packet
/// support: override-only early damage-pointer writes remain outside it.
pub fn receive_own_health_c4(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    id: u64,
    rules: &RuleSet,
) {
    let Some(health) = entities.health(id).map(|h| h.current()) else {
        return;
    };
    let warhead = interner.intern(&rules.bridge_warheads.c4_name);
    // The damage is this call's only act: left for the world caller
    // ([`super::CallFollowUp::Damage`]), which commits it when its
    // call returns.
    call_follow_ups.damage(super::DamageNote::Object(
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            health,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        ),
    ));
}

impl Simulation {
    /// For tests: commit one non-combat Apply_area_damage hit list through the
    /// ordinary ReceiveDamage -> death transaction
    /// ([`Self::commit_noncombat_aoe_receivers`]). `hits` remains in
    /// CellClass/object-list order; the combat helper enters a nested
    /// DeathWeapon before advancing to the next hit.
    #[cfg(any(test, feature = "test-support"))]
    pub fn commit_noncombat_aoe_hits(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        hits: &[crate::sim::combat::EntityDamageEvent],
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let receivers = hits
            .iter()
            .copied()
            .map(crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity)
            .collect::<Vec<_>>();
        self.commit_noncombat_aoe_receivers(rules, overlay_registry, &receivers, frame_effects);
    }

    /// World-owned entry for a complete non-combat Apply_area_damage receiver
    /// vector, including TerrainClass records in captured object-list order.
    pub fn commit_noncombat_aoe_receivers(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        receivers: &[crate::sim::combat::combat_aoe::AreaDamageReceiver],
        frame_effects: &mut FrameEffects<'_>,
    ) -> damage_consequences::DamageCommitReceipt {
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        let mut under_attack_events = Vec::new();
        let mut effects = crate::sim::combat::DeathEffects::default();
        crate::sim::combat::world_receiver::commit_area_with_dispatch_into(
            self,
            &mut run,
            receivers,
            None,
            rules,
            overlay_registry,
            &mut effects,
            &mut under_attack_events,
        );
        damage_consequences::DamageConsequences::immediate(
            effects,
            under_attack_events,
            run.finish(),
        )
        .commit(self, rules, frame_effects)
    }
}

/// HouseClass::NotifyUnderAttack4F93E0 submits its radar/EVA/Voc before
/// the dynamic House Tag walk4F95D4. Callbacks may change alliances or
/// client admission state, so both selection and delivery precede them.
/// The walk ends the call: left for the world caller
/// ([`crate::sim::trigger_runtime::TagNote::HouseAttacked`]), which raises
/// it when its call returns.
pub(crate) fn notify_house_under_attack(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    event: crate::sim::combat::UnderAttackEvent,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    submit_under_attack_warning(
        entities,
        interner,
        session,
        fog,
        alliances,
        &mut *sounds,
        houses,
        terrain,
        super_weapons,
        event,
        rules,
        effects,
    );
    call_follow_ups.tag(crate::sim::trigger_runtime::TagNote::HouseAttacked(
        event.owner,
    ));
}

/// Unit73851D/738530 and Temporal71B04C/71B05F submit radar/EVA before
/// returning to their caller. House4F93E0 reaches the same boundary before
/// its Tags. A later AoE receiver must not overtake this warning.
pub(crate) fn submit_under_attack_warning(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    event: crate::sim::combat::UnderAttackEvent,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    crate::sim::world::Simulation::dispatch_under_attack_events(
        interner,
        session,
        alliances,
        &mut *sounds,
        houses,
        &[event],
        rules,
    );
    // Unit7384D8 and Temporal71B009 compare Owner with PlayerPtr before
    // entering their radar/EVA block. Keep all-owner producer facts for
    // replay, but only the reached local Unit call consumes this prefix.
    // HouseNotify can also warn a local ally of a nonlocal building.
    let building_warning = matches!(
        event.line,
        crate::sim::combat::UnderAttackLine::House { .. }
    );
    if building_warning || session.current_house() == Some(event.owner) {
        effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
}

impl Simulation {
    /// `HouseClass::NotifyUnderAttack @ 0x004F93E0` for a building warning,
    /// plus the ore-miner pings ([`crate::sim::combat::UnderAttackLine`]).
    ///
    /// The victim's own line: the radar diamond (type 4 miner / type 3 base,
    /// `0x004F94E4`/`0x004F9544`) is requested for the victim house; the app
    /// keeps the local-player filter and admits it there. The ally line (`0x004F955D..0x004F95B3`,
    /// a House line reached on every client): every *other* human house that the victim house
    /// lists in its own ally bitfield (`House+0x5788`, read at `0x004F9450`
    /// through `IsAlliedWith`'s one-way rule) hears
    /// `EVA_OurAllyIsUnderAttack` behind `CreateRadarEvent(0x10, cell)`,
    /// unless the victim's country is `MultiplayPassive=` in a non-campaign
    /// mode (`0x004F945D..0x004F9472`). Native has no other rate limit.
    /// `sound_events` is written only for an event it takes (`util::forked`).
    pub(crate) fn dispatch_under_attack_events(
        interner: &StringInterner,
        session: &ScenarioSession,
        house_alliances: &HouseAlliances,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        houses: &Houses,
        events: &[crate::sim::combat::UnderAttackEvent],
        rules: &RuleSet,
    ) {
        let game_mode_nonzero = session.game_mode_nonzero();
        for event in events {
            let Some(object) = interner.object_type(event.victim_type, rules) else {
                continue;
            };
            // House4F9491..4F94A3: a deployed miner needs both predicates.
            // OreMiner producers have already admitted their own victims.
            // Native corpus: tools/spatial_oracle/temporal_house_notice.json.
            let (miner, allies) = match event.line {
                crate::sim::combat::UnderAttackLine::OreMiner => (true, false),
                crate::sim::combat::UnderAttackLine::House { allies } => (
                    object.undeploys_into.is_some() && object.resource_gatherer,
                    allies,
                ),
            };
            let event_type = if miner {
                RadarEventType::HarvesterUnderAttack
            } else {
                RadarEventType::BaseUnderAttack
            };
            if event.own_alert {
                sound_events.emit(SimSoundEvent::UnderAttack {
                    rx: event.rx,
                    ry: event.ry,
                    owner: event.owner,
                    miner,
                    radar: RadarEventRequest::new(event_type, event.rx, event.ry),
                });
            }
            if !allies {
                continue;
            }
            let victim_passive = houses
                .get(&event.owner)
                .is_some_and(|house| house.multiplay_passive());
            if game_mode_nonzero && victim_passive {
                continue;
            }
            let listeners: Vec<InternedId> = houses
                .order()
                .iter()
                .copied()
                .filter(|&listener| {
                    listener != event.owner
                        && houses.get(&listener).is_some_and(|house| house.is_human())
                        && house_alliances.is_allied(interner, event.owner, listener)
                })
                .collect();
            for listener in listeners {
                sound_events.emit(SimSoundEvent::AllyUnderAttack {
                    owner: listener,
                    radar: RadarEventRequest::new(
                        RadarEventType::AllyUnderAttack,
                        event.rx,
                        event.ry,
                    ),
                });
            }
        }
    }
}

/// `TechnoClass::Death_Announcement @ 0x004D98C0` for damage kills
/// and the living-hull Squid cull: owner passes `HouseClass::IsHumanPlayer @ 0x0050B6F0`
/// (`0x004D98CA`; the local player natively, every human house here with
/// the app filtering), then `CreateRadarEvent(7, cell)` (`0x004D98FE`,
/// 8-cell dedupe, admitted client-side) gates `EVA_UnitLost`
/// (`0x004D9911`).
pub(crate) fn dispatch_unit_lost_events(
    interner: &mut StringInterner,
    session: &ScenarioSession,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    events: &[crate::sim::combat::UnitLostEvent],
) {
    for event in events {
        if !owner_is_human(session, houses, event.owner) {
            continue;
        }
        // Only the Ares event interns its line. A game without Ares must
        // not intern one here: a new ID changes later hashes.
        let ares = event.ares.as_ref().map(|ares| AresUnitLostLine {
            eva: interner.intern(&ares.eva),
            radar_event: ares.radar_event,
        });
        sounds.emit(SimSoundEvent::UnitLost {
            owner: event.owner,
            radar: RadarEventRequest::new(RadarEventType::UnitLost, event.rx, event.ry),
            type_id: event.type_id,
            ares,
        });
    }
}

/// Only targets acquired through a scan use the owner's sensors when
/// checking whether a cloaked object can be hit.
pub enum DirectFireTarget {
    Commanded(TargetKind),
    Acquired(TargetKind),
}

impl From<TargetKind> for DirectFireTarget {
    fn from(target: TargetKind) -> Self {
        Self::Commanded(target)
    }
}

impl Simulation {
    /// Fire immediately if the shooter and target are eligible. A module's
    /// `FireWeapon` supplies a plain target and retains its usual sight rules.
    pub fn fire_weapon_now(
        &mut self,
        id: u64,
        target: impl Into<DirectFireTarget>,
        weapon_index: i32,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        use crate::sim::combat::fire_error::FireError;
        use crate::sim::combat::fire_error_world::FireSubject;
        let sim = &*self;
        let (target, fog) = match target.into() {
            DirectFireTarget::Commanded(target) => (target, None),
            DirectFireTarget::Acquired(target) => {
                (target, Some(sim.fog.fire_view(&sim.house_alliances)))
            }
        };
        let ready = sim
            .substrate
            .entities
            .get_with_status(id)
            .is_some_and(|(firer, status)| {
                status.is_object_alive()
                    && !status.in_limbo()
                    && sim.object_type(firer.type_ref(), rules).is_some_and(|obj| {
                        FireSubject {
                            occupancy: &sim.substrate.occupancy,
                            entities: &sim.substrate.entities,
                            spawn_managers: &sim.substrate.spawn_managers,
                            bombs: &sim.bombs,
                            voxel_anims: &sim.substrate.voxel_anims,
                            interner: &sim.interner,
                            terrain_objects: &sim.terrain_objects,
                            session: &sim.session,
                            alliances: &sim.house_alliances,
                            active_wave_links: &sim.active_wave_links,
                            houses: &sim.houses,
                            terrain: sim.map.resolved_terrain.as_ref(),
                            overlays: sim.map.overlay_grid.as_ref(),
                            power_states: &sim.power_states,
                            rules,
                            fog,
                            firer,
                            obj,
                            target: Some(target),
                            weapon_index,
                        }
                        .fire_error(true)
                            == FireError::Ok
                    })
            });
        if !ready {
            return false;
        }
        let receipt = self.commit_fire_visit(
            crate::sim::combat::world_fire::FireVisit::Direct {
                id,
                target,
                weapon_index,
            },
            rules,
            overlay_registry,
            frame_effects,
        );
        if receipt.bridge_state_changed() {
            self.publish_trigger_effects([
                crate::sim::trigger_runtime::TriggerEffect::BridgeStateChanged,
            ]);
        }
        true
    }

    /// Kratos `AttachFire::FireCustomWeapon(weaponId)` (`AttachFire.cpp:122`):
    /// fire an arbitrary weapon section without FireError/ROF/ammo changes.
    /// Range and target validity fail this call rather than consuming the
    /// caller's one-shot trigger.
    pub fn fire_custom_weapon_now(
        &mut self,
        id: u64,
        target: TargetKind,
        weapon_name: &str,
        weapon_index: i32,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.fire_custom_weapon_now_with_range(
            id,
            target,
            weapon_name,
            weapon_index,
            true,
            None,
            None,
            None,
            None,
            rules,
            overlay_registry,
            frame_effects,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fire_custom_weapon_now_with_range(
        &mut self,
        id: u64,
        target: TargetKind,
        weapon_name: &str,
        weapon_index: i32,
        check_range: bool,
        attacker_override: Option<u64>,
        owner_override: Option<crate::sim::intern::InternedId>,
        launch: Option<crate::sim::combat::fire_coord::CustomFireLaunch>,
        target_point: Option<[i32; 3]>,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let ready = self
            .substrate
            .entities
            .get_with_status(id)
            .is_some_and(|(_, status)| status.is_object_alive() && !status.in_limbo());
        let target_present = match target {
            TargetKind::Entity(target_id) => {
                self.substrate.entities.get(target_id).is_some()
                    || self.terrain_objects.objects().contains_key(&target_id)
            }
            TargetKind::Cell(..) => true,
        };
        let Some(weapon) = rules.weapon(weapon_name) else {
            return false;
        };
        if !ready || !target_present || rules.weapon_warhead(weapon).is_none() {
            return false;
        }
        let target_in_air = rules.kratos()
            && crate::sim::kratos_attach_effect::kratos_attach_fire_target_in_air(
                &self.substrate.entities,
                self.map.resolved_terrain.as_ref(),
                &target,
            );
        if rules.kratos()
            && !crate::sim::kratos_attach_effect::kratos_attach_fire_allows_target(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                &self.house_alliances,
                &self.terrain_objects,
                rules,
                id,
                attacker_override,
                owner_override,
                &target,
                target_in_air,
                weapon,
                &weapon.kratos_attach_effect.attach_fire,
            )
        {
            return false;
        }
        if check_range {
            let air_range_bonus = if target_in_air {
                self.substrate
                    .entities
                    .get(id)
                    .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                    .and_then(|object| object.air_range_bonus)
                    .map_or(0, |cells| (i64::from(cells.to_bits()) * 256) >> 16)
            } else {
                0
            };
            let max_range = i64::from(weapon.range_leptons) + air_range_bonus;
            let distance = match target_point {
                Some(point) => crate::sim::combat::object_distance_to_point(
                    id,
                    point,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    &self.projectiles,
                    self.map.resolved_terrain.as_ref(),
                ),
                None => crate::sim::combat::object_distance_to(
                    id,
                    &target,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    &self.projectiles,
                    self.map.resolved_terrain.as_ref(),
                ),
            };
            let in_range = distance.is_some_and(|distance| {
                i64::from(distance) <= max_range
                    && i64::from(distance) >= i64::from(weapon.minimum_range_leptons)
            });
            if !in_range {
                return false;
            }
        }
        let attach_fire = &weapon.kratos_attach_effect.attach_fire;
        let burst = weapon.burst.max(1);
        if rules.kratos() && burst > 1 && attach_fire.simulate_burst {
            let mode = attach_fire.simulate_burst_mode;
            let delay = attach_fire.simulate_burst_delay.max(0);
            if mode == 3 {
                self.commit_custom_weapon_shot(
                    id,
                    target,
                    weapon_name,
                    weapon_index,
                    check_range,
                    attacker_override,
                    owner_override,
                    launch,
                    target_point,
                    Some(crate::sim::combat::world_fire::KratosCustomBurstShot {
                        index: 0,
                        flip_y: -1,
                    }),
                    rules,
                    overlay_registry,
                    frame_effects,
                );
                self.commit_custom_weapon_shot(
                    id,
                    target,
                    weapon_name,
                    weapon_index,
                    check_range,
                    attacker_override,
                    owner_override,
                    launch,
                    target_point,
                    Some(crate::sim::combat::world_fire::KratosCustomBurstShot {
                        index: 0,
                        flip_y: 1,
                    }),
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            } else {
                self.commit_custom_weapon_shot(
                    id,
                    target,
                    weapon_name,
                    weapon_index,
                    check_range,
                    attacker_override,
                    owner_override,
                    launch,
                    target_point,
                    Some(crate::sim::combat::world_fire::KratosCustomBurstShot {
                        index: 0,
                        flip_y: 1,
                    }),
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }
            let mut entry = crate::sim::kratos_attach_effect::KratosAeSimulateBurst {
                target,
                target_point,
                attacker_override,
                owner_override,
                weapon: weapon_name.to_owned(),
                weapon_index,
                check_range,
                launch,
                burst,
                index: 0,
                flip_y: 1,
                delay,
                remaining: delay,
                mode,
            };
            entry.advance();
            if entry.index < burst
                && let Some(entity) = self.substrate.entities.get_mut(id)
            {
                let mut state = entity.take_kratos_attach_effects();
                state.simulate_bursts.push(entry);
                entity.set_kratos_attach_effects(state);
            }
            return true;
        }
        self.commit_custom_weapon_shot(
            id,
            target,
            weapon_name,
            weapon_index,
            check_range,
            attacker_override,
            owner_override,
            launch,
            target_point,
            None,
            rules,
            overlay_registry,
            frame_effects,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_custom_weapon_shot(
        &mut self,
        id: u64,
        target: TargetKind,
        weapon_name: &str,
        weapon_index: i32,
        check_range: bool,
        attacker_override: Option<u64>,
        owner_override: Option<crate::sim::intern::InternedId>,
        launch: Option<crate::sim::combat::fire_coord::CustomFireLaunch>,
        target_point: Option<[i32; 3]>,
        kratos_shot: Option<crate::sim::combat::world_fire::KratosCustomBurstShot>,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let weapon_id = self
            .interner
            .get(weapon_name)
            .unwrap_or_else(|| self.intern(weapon_name));
        let receipt = self.commit_fire_visit(
            crate::sim::combat::world_fire::FireVisit::CustomWeapon {
                id,
                target,
                target_point,
                weapon: weapon_id,
                weapon_index,
                check_range,
                attacker_override,
                owner_override,
                launch,
                kratos_shot,
            },
            rules,
            overlay_registry,
            frame_effects,
        );
        if receipt.bridge_state_changed() {
            self.publish_trigger_effects([
                crate::sim::trigger_runtime::TriggerEffect::BridgeStateChanged,
            ]);
        }
        true
    }
}
