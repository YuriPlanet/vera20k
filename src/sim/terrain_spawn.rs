//! TIBTRE-style terrain object ore spawning.
//!
//! Per-object retained animation state for terrain objects with `IsAnimated=yes`.
//! Idle animations roll `AnimationProbability`; a hit starts the native timer.
//! `SpawnsTiberium=yes` resets the animation and emits ore at its midpoint.
//! Under the Phobos capability, `SpawnsTiberium.CellsPerAnim/Type/Range/
//! GrowthStage/Particle` replace that single emission; see
//! [docs/phobos-ore-spawners.md](../../docs/phobos-ore-spawners.md).
//!
//! ## Animation model
//! Two-phase: roll succeeds -> start at frame 0 -> advance one frame every
//! `AnimationRate` ticks -> reset to idle at midpoint -> forced tiberium spread.
//!
//! ## Dependency rules
//! - Part of sim/ - depends on rules data, sim/overlay_grid, sim/tiberium and
//!   sim/rng.
//! - Per-object animation config is baked into TerrainAnimationState at seed time
//!   (mirrors OreGrowthConfig pattern); live placement gates still read entity
//!   and rules state for building exceptions.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

#[cfg(test)]
use std::collections::BTreeMap;

use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::light_sources::LightingSources;
use crate::sim::native_identity::next_native_load_id;
#[cfg(test)]
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::overlay_mark_host::RuntimeOverlayError;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_fire::ares_spread_forest_fire;
use crate::sim::terrain_object::TerrainObjectState;
use crate::sim::terrain_object::TerrainObjectStore;
#[cfg(feature = "phobos")]
use crate::sim::tiberium::SpawnerSpread;
use crate::sim::tiberium::spread_tiberium;
use crate::sim::timer::CdTimer;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::publish_tiberium_cells;
use crate::sim::world::unregister_non_entity_object;
use crate::util::native_x87::{MaskedX87Chop53, MaskedX87Ordering, NativeF32Bits, NativeF64Bits};

/// Native Terrain AI71C745..71C796: signed abs/remainder, PC53/chop
/// multiply by the original1e-6 double, then FCOM/SAHF/JNC. This preserves
/// stock .003's admitted sample3000 and INT_MIN's negative remainder.
/// Original execution: tools/spatial_oracle/tibtre.json.
fn probability_accepts_raw(probability: NativeF32Bits, raw: u32) -> bool {
    let remainder = (raw as i32).wrapping_abs() % 1_000_000;
    let sample = MaskedX87Chop53::mul(
        MaskedX87Chop53::load_i32(remainder),
        MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(0x3eb0_c6f7_a0b5_ed8d)),
    );
    matches!(
        MaskedX87Chop53::compare(sample, MaskedX87Chop53::load_f32(probability)),
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
    )
}

/// One live TerrainClass animation, retained by the terrain animation owner.
/// Type data is immutable; frame/rate/timer are mutated only by this module.
/// Terrain removal/limbo removes only that instance's animation.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TerrainAnimationState {
    type_ref: InternedId,
    animation_probability: NativeF32Bits,
    animation_rate_ticks: i32,
    frame_count: i16,
    current_frame: i32,
    rate: i32,
    timer: CdTimer,
}

impl TerrainAnimationState {
    pub fn new(
        type_ref: InternedId,
        animation_probability: NativeF32Bits,
        animation_rate_ticks: i32,
        frame_count: u16,
        binary_frame: u32,
    ) -> Self {
        Self {
            type_ref,
            animation_probability,
            animation_rate_ticks,
            frame_count: frame_count as i16,
            current_frame: 0,
            rate: 0,
            // Terrain constructor/reset71BB9E..71BBD1,71BC86..71BCA5.
            timer: CdTimer::started(binary_frame as i32, 0),
        }
    }

    pub(crate) fn type_ref(&self) -> InternedId {
        self.type_ref
    }

    /// Terrain DrawIt71C208 reads this retained Stage value directly.
    pub fn current_frame(&self) -> i32 {
        self.current_frame
    }

    pub fn is_active(&self) -> bool {
        self.rate != 0
    }

    /// Terrain AI71C730, including the same-visit timer test after a hit.
    /// Stock resets Stage/rate/timer before its forced spread at midpoint11.
    fn tick(
        &mut self,
        binary_frame: u32,
        is_animated: bool,
        spawns_tiberium: bool,
        rng: &mut SimRng,
    ) -> bool {
        let now = binary_frame as i32;
        if is_animated
            && self.rate == 0
            && probability_accepts_raw(self.animation_probability, rng.next_u32())
        {
            self.current_frame = 0;
            self.rate = self.animation_rate_ticks;
            self.timer.start(now, self.rate);
        }
        if !self.timer.expired(now) || self.rate == 0 {
            return false;
        }
        self.current_frame = self.current_frame.wrapping_add(1);
        self.timer.start(now, self.rate);
        if is_animated && spawns_tiberium && self.current_frame == i32::from(self.frame_count) / 2 {
            self.current_frame = 0;
            self.rate = 0;
            self.timer.start(now, 0);
            return true;
        }
        false
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn advance_for_test(&mut self, binary_frame: u32, rng: &mut SimRng) {
        self.tick(binary_frame, true, true, rng);
    }
}

/// Dispatch one TerrainClass AI slot: the animation and ore emission
/// ([`tick_terrain_animation`]), then under Ares the forest fire.
pub(crate) fn tick_terrain_object_ai(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &crate::sim::ore_growth::OreGrowthConfig,
    ore_growth_state: &mut crate::sim::ore_growth::OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut crate::sim::world::gated::LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut crate::sim::projectile::ProjectileStore,
    waves: &mut crate::sim::wave::WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut crate::sim::world::AlphaShapes,
    stable_id: u64,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Result<(), RuntimeOverlayError> {
    let live = rules.ares_form()
        && terrain_objects
            .objects()
            .get(&stable_id)
            .is_some_and(|terrain| terrain.is_live());
    tick_terrain_animation(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        debug_tools,
        rng,
        native_unique_ids_slot,
        load_objects,
        lifecycle_test_events,
        sounds,
        lighting_sources,
        projectiles,
        waves,
        houses,
        map,
        dirty_cells,
        alpha_shapes,
        stable_id,
        rules,
        overlay_registry,
    )?;
    // Ares 3.0 TerrainClass_Update_ForestFire (1004F530, hook 0x71C7C2)
    // follows the IsAnimated draw. VERA runs it after the whole stage step:
    // the order differs only for an animated flammable non-spawner tree
    // whose stage reaches its midpoint the same frame (none in retail).
    if live {
        ares_spread_forest_fire(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            stable_id,
            rules,
        );
    }
    Ok(())
}

/// TerrainClass::AI71C730's IsAnimated draw, stage step and ore emission.
/// The retained Stage/rate/timer and any probability draw change before the
/// midpoint's forced spread. Release the animation borrow before entering
/// Overlay5FC380/Mark5FC570, whose CellAnim callbacks require the full live
/// Simulation and its existing owners.
fn tick_terrain_animation(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &crate::sim::ore_growth::OreGrowthConfig,
    ore_growth_state: &mut crate::sim::ore_growth::OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut crate::sim::world::gated::LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut crate::sim::projectile::ProjectileStore,
    waves: &mut crate::sim::wave::WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut crate::sim::world::AlphaShapes,
    stable_id: u64,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Result<(), RuntimeOverlayError> {
    let Some(cell) = terrain_objects
        .objects()
        .get(&stable_id)
        .filter(|terrain| terrain.is_live())
        .map(TerrainObjectState::cell)
    else {
        return Ok(());
    };
    let Some(type_ref) = terrain_objects
        .animations()
        .get(&stable_id)
        .map(TerrainAnimationState::type_ref)
    else {
        return Ok(());
    };
    let terrain_type = rules.terrain_object_type_case_insensitive(interner.resolve(type_ref));
    let is_animated = terrain_type.is_none_or(|ty| ty.is_animated);
    let spawns_tiberium = terrain_type.map_or_else(
        || terrain_objects.spawning_cells().contains(&cell),
        |ty| ty.spawns_tiberium,
    );
    let fired = {
        let Some((spawner, _, _)) = terrain_objects.animation_with_indexes_mut(stable_id) else {
            return Ok(());
        };
        spawner.tick(
            session.binary_frame(),
            is_animated,
            spawns_tiberium,
            &mut *rng,
        )
    };
    if !fired {
        return Ok(());
    }
    let Some(registry) = overlay_registry else {
        return Ok(());
    };
    if map.overlay_grid.is_none() || map.resolved_terrain.is_none() {
        return Ok(());
    }
    #[cfg(feature = "phobos")]
    let ext = terrain_type.map(|ty| &ty.spawns_tiberium_ext);
    // TerrainTypeExt::GetCellsPerAnim draws once after the native midpoint
    // reset. Single-valued/reversed ranges draw nothing, including zero attempts.
    #[cfg(feature = "phobos")]
    let cells = ext.map_or(1, |ext| {
        let range = ext.cells_per_anim;
        if range.is_single() {
            range.low
        } else {
            rng.next_range_i32_inclusive(range.low, range.high)
        }
    });
    #[cfg(not(feature = "phobos"))]
    let cells = 1;
    #[cfg(feature = "phobos")]
    let spread_context = ext.map(|ext| SpawnerSpread {
        tiberium_type: ext.tiberium_type,
        range: ext.range,
        growth_stage: ext.growth_stage,
    });
    #[cfg(not(feature = "phobos"))]
    let spread_context = None;
    let mut placed_cells = Vec::new();
    let mut result = Ok(());
    for _ in 0..cells.max(0) {
        match spread_tiberium(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            debug_tools,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *load_objects,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *lighting_sources,
            &mut *projectiles,
            &mut *waves,
            houses,
            &mut *map,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            registry,
            cell,
            true,
            spread_context,
        ) {
            Ok(Some(emitted)) => placed_cells.push(emitted.cell()),
            Ok(None) => break,
            Err(error) => {
                result = Err(error);
                break;
            }
        }
    }
    // Keep the existing plain-ore Recalc batching, including successful cells
    // preceding an error. Structural and CellAnim callbacks already ran inside
    // the shared constructor; no deferred Overlay identity receipt remains.
    if !placed_cells.is_empty() {
        publish_tiberium_cells(
            playfield_bounds,
            &substrate.entities,
            &*interner,
            object_placement_scope_depth,
            &mut map.zone_grid,
            &mut map.path_grid,
            &mut map.structure_navigation_cells,
            &mut map.resolved_terrain,
            map.bridge_state.as_ref(),
            &mut map.overlay_grid,
            &mut *dirty_cells,
            rules,
            registry,
            &placed_cells,
        );
    }
    result?;
    #[cfg(feature = "phobos")]
    spawn_spawner_particle(
        &mut *substrate,
        &*interner,
        &mut *terrain_objects,
        &mut *rng,
        &mut *native_unique_ids_slot,
        &mut *lifecycle_test_events,
        &mut *projectiles,
        &mut *waves,
        map.resolved_terrain.as_ref(),
        map.smudge_grid.as_ref(),
        &mut *alpha_shapes,
        rules,
        stable_id,
    );
    Ok(())
}

/// Phobos `TerrainTypeExt`'s `SpawnsTiberium.Particle`, emitted after the
/// midpoint's spread loop: `ParticleSystemClass::SpawnParticle @ 0x0062E430`
/// for the named `ParticleTypeClass` on the Scenario's shared system. That
/// system is the global at `0xA8ED78`, which `ScenarioSetup @ 0x00685040` fills
/// with the literal GasCloudSys instance, so the ore spawner shares
/// [`Simulation::spawn_gas_particle`]'s owner rather than a second one.
#[cfg(feature = "phobos")]
fn spawn_spawner_particle(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    lifecycle_test_events: &mut crate::sim::world::gated::LifecycleTestEvents,
    projectiles: &mut crate::sim::projectile::ProjectileStore,
    waves: &mut crate::sim::wave::WaveStore,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    smudge_grid: Option<&crate::sim::smudge_grid::SmudgeGrid>,
    alpha_shapes: &mut crate::sim::world::AlphaShapes,
    rules: &crate::rules::ruleset::RuleSet,
    stable_id: u64,
) {
    let Some((type_ref, location)) = terrain_objects
        .objects()
        .get(&stable_id)
        .filter(|terrain| terrain.is_live())
        .map(|terrain| (terrain.type_ref(), terrain.world_coord()))
    else {
        return;
    };
    let Some(kind) = rules
        .terrain_object_type_case_insensitive(interner.resolve(type_ref))
        .and_then(|terrain| terrain.spawns_tiberium_ext.particle.as_deref())
        .and_then(|name| rules.p_type_id_by_name(name))
    else {
        return;
    };
    crate::sim::particles::gas::spawn_gas_particle(
        substrate,
        interner,
        terrain_objects,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        resolved_terrain,
        smudge_grid,
        alpha_shapes,
        kind,
        glam::IVec3::new(location.x, location.y, location.z),
        rules,
    );
}

/// Compatibility construction without a native fresh-map prefix.
///
/// Admitted authored/generated scenarios use the same constructor below with
/// an explicit mode, retaining every native numeric identity.
pub fn construct_terrain_objects(
    sim: &mut crate::sim::world::Simulation,
    terrain_objects: &[crate::map::overlay::TerrainObject],
    rules: &crate::rules::ruleset::RuleSet,
    snow_theater: bool,
) -> usize {
    construct_terrain_objects_with_rules(
        sim,
        terrain_objects,
        &mut TerrainConstructionRules::Projected(rules),
        snow_theater,
        TerrainConstructionMode::Compatibility,
    )
    .expect("compatibility Terrain construction requires an admitted native footprint")
}

/// Native identity admission is independent of authored Unlimbo resource
/// clearing. RMG5A2C05 constructs a drill before painting its resource, so
/// generated materialization must retain that already-painted cell.
#[derive(Clone, Copy)]
pub enum TerrainConstructionMode<'a> {
    Compatibility,
    Generated,
    Authored(&'a OverlayTypeRegistry),
}

#[derive(Debug, thiserror::Error)]
pub enum TerrainConstructionError {
    #[error(transparent)]
    NativeIdentity(#[from] crate::sim::native_identity::NativeMapTubeConstructionError),
    #[error(transparent)]
    Rules(#[from] crate::rules::error::RulesError),
}

/// Borrowed construction policy, never another Rules registry. Ordinary map
/// reading can mutate its continuing family; generated/compatibility inputs
/// retain the already projected types their earlier construction selected.
pub enum TerrainConstructionRules<'a> {
    Projected(&'a crate::rules::ruleset::RuleSet),
    Authored {
        rules: &'a mut crate::rules::ruleset::RuleSet,
        owner: &'a mut crate::rules::process_owner::NativeRulesProcessOwner,
    },
}

impl TerrainConstructionRules<'_> {
    pub(crate) fn rules(&self) -> &crate::rules::ruleset::RuleSet {
        match self {
            Self::Projected(rules) => rules,
            Self::Authored { rules, .. } => rules,
        }
    }

    fn find_or_allocate(
        &mut self,
        incoming: &str,
    ) -> Result<
        Option<(
            &crate::rules::terrain_object_type::TerrainObjectType,
            Option<crate::rules::native_processing::NativeTypeConstructionEvent>,
        )>,
        crate::rules::error::RulesError,
    > {
        match self {
            Self::Projected(rules) => Ok(rules
                .terrain_object_type_case_insensitive(incoming)
                .map(|terrain| (terrain, None))),
            Self::Authored { rules, owner } => {
                let Some((name, constructor)) =
                    owner.find_or_allocate_map_terrain_type(incoming, rules)?
                else {
                    return Ok(None);
                };
                Ok(Some((
                    rules
                        .terrain_object_type_case_insensitive(&name)
                        .expect("retained map factory result has its typed projection"),
                    constructor,
                )))
            }
        }
    }
}

/// One TerrainCtor71BB90 port for every source. Create_ID at71BC19 precedes
/// zero-cell/Unlimbo admission, including a later failed placement. Authored
/// input completes Recalc then clears a source resource; RMG has already run
/// that suffix before painting. Both spend the same numeric identity.
pub fn construct_terrain_objects_with_rules(
    sim: &mut crate::sim::world::Simulation,
    terrain_objects: &[crate::map::overlay::TerrainObject],
    rules: &mut TerrainConstructionRules<'_>,
    snow_theater: bool,
    mode: TerrainConstructionMode<'_>,
) -> Result<usize, TerrainConstructionError> {
    let old_terrain_ids = sim
        .terrain_objects
        .objects()
        .keys()
        .copied()
        .collect::<Vec<_>>();
    for stable_id in old_terrain_ids {
        unregister_non_entity_object(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.smudge_grid.as_ref(),
            stable_id,
        );
    }
    let cell_grid = crate::sim::world::cell_grid(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.map.resolved_terrain.as_ref(),
    );
    sim.terrain_objects.configure_cell_grid(cell_grid);
    sim.terrain_objects.clear();

    let mut constructed = 0usize;
    for obj in terrain_objects {
        let Some((t, constructor)) = rules.find_or_allocate(&obj.name)? else {
            continue;
        };
        // TerrainReadMap71CA70 at71CAD2 -> TypeCtor71DA80 at71DB11
        // constructs only on a miss, before this instance's71BC19 identity.
        if let Some(_constructor) = constructor {
            next_native_load_id(&mut sim.native_unique_ids)?;
        }
        let type_ref = sim.interner.intern(&t.name);
        // TerrainCtor71BC19 -> AbstractCreate_ID410230 -> Scenario68BCB0,
        // original instructions: one numeric increment, no RNG draw.
        let stable_id = sim.substrate.allocate_stable_id();
        let native_unique_id = match mode {
            TerrainConstructionMode::Compatibility => None,
            TerrainConstructionMode::Generated | TerrainConstructionMode::Authored(_) => {
                Some(next_native_load_id(&mut sim.native_unique_ids)?)
            }
        };
        let terrain_state = TerrainObjectState::new(
            stable_id,
            type_ref,
            (obj.rx, obj.ry),
            t,
            snow_theater,
            sim.map.resolved_terrain.as_ref(),
        )
        .with_native_unique_id(native_unique_id);
        // Query only a reached PlaceDown: the zero sentinel skips Unlimbo
        // entirely, even when its retained type has an unsupported list.
        let cells = if terrain_state.is_live() {
            terrain_state.allocated_footprint_cells(
                &t.occupied_cell_offsets()?,
                sim.map.resolved_terrain.as_ref(),
            )
        } else {
            Vec::new()
        };
        sim.terrain_objects
            .insert_constructed(terrain_state, t.spawns_tiberium);
        constructed += 1;
        // TerrainCtor71BC34..71BC86 (original instructions) retains the
        // zero-cell identity but skips Unlimbo, including resource clearing.
        if !sim.terrain_objects.get(stable_id).unwrap().is_live() {
            continue;
        }
        let terrain_snapshot = sim.terrain_objects.get(stable_id).unwrap().clone();
        // TypeCtor71DAF1 leaves Occupy_List null; MapPlaceDown568432
        // visits no Cell, independently of successful Unlimbo/Display.
        for cell in cells {
            sim.terrain_objects.add_to_cell(stable_id, cell);
            terrain_snapshot.mark_raw_occupation(
                &mut sim.substrate.raw_cell_occupation,
                sim.map.resolved_terrain.as_ref(),
            );
            if let Some(grid) = sim.map.resolved_terrain.as_mut() {
                sim.terrain_objects.project_cell_occupation(grid, cell);
            }
            // PlaceDown5684E1 Recalc belongs to this recipient. Display and
            // Terrain's once-only halo/resource suffix follow the whole list.
            sim.publish_recalculated_cells(rules.rules(), &[cell]);
        }
        let registered = sim.register_terrain_object(stable_id, rules.rules());
        debug_assert!(registered);
        if let TerrainConstructionMode::Authored(overlay_registry) = mode {
            // TerrainUnlimbo71D080..71D097 has eight ordered Cell lookups
            // even when PlaceDown admitted no Cell content. Real counters
            // stay derived; Dummy's wrapping byte is retained process state.
            terrain_snapshot.adjust_dummy_neighbors(sim.map.resolved_terrain.as_ref(), true);
            let source = terrain_snapshot.raw_occupation_cell(sim.map.resolved_terrain.as_ref());
            // 71D0E2..71D12B clears only the selected Cell's literal overlay
            // identity/data fields, without DestroyOverlay, Recalc or RNG.
            let before = match source {
                crate::sim::occupancy::RawCellKey::Real(x, y) => {
                    sim.map.overlay_grid.as_ref().map(|grid| {
                        let source = grid.cell(x, y);
                        (source.overlay_id.map_or(-1, i32::from), source.overlay_data)
                    })
                }
                crate::sim::occupancy::RawCellKey::Dummy => sim
                    .map
                    .resolved_terrain
                    .as_ref()
                    .map(|terrain| terrain.shared_cell_dummy().overlay_identity_state()),
            };
            if let Some(before) = before {
                let after = crate::map::tiberium_cell::terrain_unlimbo_overlay_fields(
                    before.0,
                    before.1,
                    |id| {
                        overlay_registry
                            .flags(id as u8)
                            .is_some_and(|flags| flags.tiberium)
                    },
                );
                if after != before {
                    match source {
                        crate::sim::occupancy::RawCellKey::Real(x, y) => sim
                            .map
                            .overlay_grid
                            .as_mut()
                            .unwrap()
                            .clear_cell_silently(x, y),
                        crate::sim::occupancy::RawCellKey::Dummy => sim
                            .map
                            .resolved_terrain
                            .as_ref()
                            .unwrap()
                            .shared_cell_dummy()
                            .write_overlay_identity_state(after.0, after.1),
                    }
                }
            }
        } else {
            sim.terrain_objects
                .get(stable_id)
                .unwrap()
                .adjust_dummy_neighbors(sim.map.resolved_terrain.as_ref(), true);
        }
    }
    Ok(constructed)
}

/// Attach the terrain animation index to already-constructed terrain objects.
///
/// Split out of construction because the overlay registry that selects the
/// default ore identity is installed later in the current map-load pipeline.
/// The authoritative raw SHP count is already bound on `RuleSet`; the renderer
/// neither supplies nor mutates this state.
///
/// Returns the number of animated live terrain objects indexed.
pub fn seed_terrain_spawner_animation(
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    rules: &crate::rules::ruleset::RuleSet,
) -> usize {
    terrain_objects.clear_animations();

    let candidates: Vec<(u64, InternedId)> = terrain_objects
        .objects()
        .values()
        .filter(|terrain| terrain.is_live())
        .map(|terrain| (terrain.stable_id(), terrain.type_ref()))
        .collect();

    let mut seeded = 0usize;
    for (stable_id, type_ref) in candidates {
        let name = interner.resolve(type_ref);
        let Some(t) = rules.terrain_object_type_case_insensitive(name) else {
            continue;
        };
        if !t.is_animated {
            continue;
        }
        let frame_count = rules.terrain_spawner_frame_count(name).unwrap_or(0);
        terrain_objects.seed_animation(
            stable_id,
            TerrainAnimationState::new(
                type_ref,
                t.animation_probability,
                t.animation_rate,
                frame_count,
                session.binary_frame(),
            ),
        );
        seeded += 1;
    }
    seeded
}

/// Construct terrain objects and seed their spawner index in one call.
///
/// Test convenience. The production load path calls the two halves separately
/// so construction keeps its native position ahead of `[Units]`.
#[cfg(any(test, feature = "test-support"))]
pub fn seed_terrain_animations(
    sim: &mut crate::sim::world::Simulation,
    terrain_objects: &[crate::map::overlay::TerrainObject],
    rules: &crate::rules::ruleset::RuleSet,
    snow_theater: bool,
) -> usize {
    construct_terrain_objects(sim, terrain_objects, rules, snow_theater);
    seed_terrain_spawner_animation(&sim.interner, &mut sim.terrain_objects, &sim.session, rules)
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {

    use super::*;

    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::rules::ini_parser::IniFile;
    use crate::rules::overlay_types::OverlayTypeRegistry;
    use crate::rules::ruleset::RuleSet;

    use crate::sim::intern::StringInterner;

    #[test]
    fn probability_boundaries_match_original_executable_controls() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/tibtre.json",
        ))
        .unwrap();
        for row in native["probability_controls"].as_array().unwrap() {
            let input = &row["input"];
            assert_eq!(
                probability_accepts_raw(
                    NativeF32Bits::from_bits(
                        input["type"]["probability_bits"].as_u64().unwrap() as u32
                    ),
                    input["next_raw"].as_i64().unwrap() as u32
                ),
                row["started"].as_bool().unwrap(),
                "{input}"
            );
        }
    }

    #[test]
    fn animation_constructor_matches_original_frame_anchored_timer() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/tibtre.json",
        ))
        .unwrap();
        for row in native["instance_constructor_controls"].as_array().unwrap() {
            let state = TerrainAnimationState::new(
                StringInterner::default().intern("TIBTRE01"),
                NativeF32Bits::POSITIVE_ZERO,
                0,
                22,
                row["frame"].as_i64().unwrap() as u32,
            );
            assert_eq!(
                i64::from(state.current_frame),
                row["stage"].as_i64().unwrap()
            );
            assert_eq!(i64::from(state.rate), row["rate"].as_i64().unwrap());
            assert_eq!(
                i64::from(state.timer.start_frame()),
                row["timer"][0].as_i64().unwrap()
            );
            assert_eq!(
                i64::from(state.timer.duration()),
                row["timer"][2].as_i64().unwrap()
            );
        }
    }

    const STOCK_FRAME_COUNT: u16 = 22;
    const STOCK_RATE: i32 = 3;

    /// A flat Clear cell that allows tiberium, with the retail `[Clear]` row
    /// whose Track entry the new ore's Mark admission reads (`0x004834A0`).
    fn resolved_cell() -> ResolvedTerrainCell {
        ResolvedTerrainCell {
            allows_tiberium: true,
            ..crate::map::resolved_terrain::test_retail_clear_cell(0, 0)
        }
    }

    fn resolved_grid(width: u16, height: u16) -> ResolvedTerrainGrid {
        let template = resolved_cell();
        let mut cells = Vec::with_capacity(width as usize * height as usize);
        for ry in 0..height {
            for rx in 0..width {
                let mut cell = template.clone();
                cell.rx = rx;
                cell.ry = ry;
                cells.push(cell);
            }
        }
        ResolvedTerrainGrid::from_cells(width, height, cells)
    }

    fn spawner(
        interner: &mut StringInterner,
        name: &str,
        prob_micros: u32,
    ) -> TerrainAnimationState {
        TerrainAnimationState::new(
            interner.intern(name),
            NativeF32Bits::from_bits((prob_micros as f32 / 1_000_000.0).to_bits()),
            STOCK_RATE,
            STOCK_FRAME_COUNT,
            0,
        )
    }

    /// A complete live world: these synthetic animation controls enter the same
    /// TerrainClass AI and Overlay constructor as the runtime.
    struct SpawnWorld {
        binary_frame: u32,
        registry: OverlayTypeRegistry,
        rules: RuleSet,
        sim: crate::sim::world::Simulation,
    }

    impl SpawnWorld {
        fn new() -> Self {
            let text = format!(
                "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
                 [TerrainTypes]\n0=TIBTRE_HALF\n\
                 [TIBTRE_HALF]\nIsAnimated=yes\nSpawnsTiberium=yes\n\
                 {}",
                crate::sim::tiberium::test_support::tiberium_rules_text(),
            );
            let ini = IniFile::from_str(&text);
            let rules = RuleSet::from_ini(&ini).expect("spawn world rules");
            let registry = OverlayTypeRegistry::from_ini(&ini, None);
            let mut sim = crate::sim::world::Simulation::new();
            *sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
            sim.install_resolved_terrain_for_new_map(resolved_grid(32, 32));
            *sim.ore_growth_config =
                crate::sim::ore_growth::OreGrowthConfig::for_test(true, true, false);
            *sim.ore_growth_state = crate::sim::ore_growth::OreGrowthState::new(32, 32);
            sim.ore_growth_state
                .reset_native_tiberium_classes(rules.tiberium_types.len(), 0);
            Self {
                binary_frame: 0,
                registry,
                rules,
                sim,
            }
        }

        fn tick(
            &mut self,
            spawners: &mut BTreeMap<(u16, u16), TerrainAnimationState>,
            rng: &mut SimRng,
        ) {
            if self.sim.terrain_objects.objects().is_empty() {
                let objects = spawners
                    .iter()
                    .map(|(&cell, state)| crate::map::overlay::TerrainObject {
                        rx: cell.0,
                        ry: cell.1,
                        name: self.sim.interner.resolve(state.type_ref()).to_string(),
                    })
                    .collect::<Vec<_>>();
                assert_eq!(
                    construct_terrain_objects(&mut self.sim, &objects, &self.rules, false),
                    objects.len()
                );
            }
            self.sim
                .session
                .set_binary_frame_for_test(self.binary_frame);
            std::mem::swap(&mut *self.sim.scenario_rng, rng);
            for (&cell, state) in spawners {
                let id = self
                    .sim
                    .terrain_objects
                    .id_at(cell)
                    .expect("constructed spawner cell");
                self.sim.terrain_objects.seed_animation(id, state.clone());
                tick_terrain_object_ai(
                    self.sim.playfield_bounds(),
                    self.sim.playfield_size_height(),
                    self.sim.object_placement_scope_depth(),
                    &mut self.sim.substrate,
                    &mut self.sim.interner,
                    &mut self.sim.terrain_objects,
                    &self.sim.ore_growth_config,
                    &mut self.sim.ore_growth_state,
                    &self.sim.session,
                    &self.sim.debug_tools,
                    &mut self.sim.scenario_rng,
                    &mut self.sim.native_unique_ids,
                    &mut self.sim.load_objects,
                    &mut self.sim.lifecycle_test_events,
                    &mut self.sim.sound_events,
                    &mut self.sim.lighting_sources,
                    &mut self.sim.projectiles,
                    &mut self.sim.waves,
                    &self.sim.houses,
                    &mut self.sim.map,
                    &mut self.sim.dirty_cells,
                    &mut self.sim.alpha_shapes,
                    id,
                    &self.rules,
                    Some(&self.registry),
                )
                .unwrap();
                *state = self.sim.terrain_objects.animations()[&id].clone();
            }
            std::mem::swap(&mut *self.sim.scenario_rng, rng);
            self.binary_frame += 1;
        }

        fn placed(&self) -> Vec<((u16, u16), u8)> {
            self.sim
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .iter_occupied()
                .map(|(rx, ry, cell)| ((rx, ry), cell.overlay_data))
                .collect()
        }
    }

    /// `CellClass::PlaceTiberium @ 0x0048728C` reveals a tree's new ore into
    /// `OverlayClass::Mark`, whose ordinary admission
    /// (`CellClass::CheckCellPassability @ 0x004834A0`, called at `0x005FD00C`
    /// or for TIB01 at `0x005FD04F`, Track with both ignores) still refuses a
    /// landed aircraft's bit 0x40.
    #[test]
    fn tree_grows_no_ore_under_a_landed_aircraft() {
        let run = |landed: bool| {
            let mut world = SpawnWorld::new();
            if landed {
                for ry in 0..32 {
                    for rx in 0..32 {
                        world.sim.substrate.raw_cell_occupation.mark_ground(
                            rx,
                            ry,
                            crate::sim::occupancy::OBJECT_OCCUPATION_BIT,
                        );
                    }
                }
            }
            let mut spawners = BTreeMap::new();
            spawners.insert(
                (10, 10),
                spawner(&mut world.sim.interner, "TIBTRE_HALF", 500_000),
            );
            let mut rng = SimRng::new(42);
            for _ in 0..200 {
                world.tick(&mut spawners, &mut rng);
            }
            world.placed()
        };

        assert!(!run(false).is_empty(), "the open control grows ore");
        assert!(
            run(true).is_empty(),
            "no ore identity under a landed aircraft"
        );
    }

    #[test]
    fn deterministic_same_seed_same_pattern() {
        fn run(seed: u64) -> Vec<((u16, u16), u8)> {
            let mut world = SpawnWorld::new();
            let mut spawners = BTreeMap::new();
            spawners.insert(
                (10, 10),
                spawner(&mut world.sim.interner, "TIBTRE_HALF", 500_000),
            );
            let mut rng = SimRng::new(seed);
            for _ in 0..200 {
                world.tick(&mut spawners, &mut rng);
            }
            world.placed()
        }

        let a = run(42);
        let b = run(42);
        assert_eq!(a, b, "same seed must produce identical state");
    }

    fn retail_terrain_scene(
        names: &[&str],
    ) -> Option<(
        crate::sim::world::Simulation,
        RuleSet,
        OverlayTypeRegistry,
        ResolvedTerrainGrid,
    )> {
        use crate::map::overlay::TerrainObject;
        let battle = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
            &IniFile::from_str(
                "[TIBTRE01]\nAnimationProbability=1\nAnimationRate=1\n\
                 [TIBTRE02]\nAnimationProbability=1\nAnimationRate=2\n",
            ),
        )?;
        let (_, mut assets) = crate::rules::retail_ini_fixture::retail_scenario_assets()?;
        let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let mut rules = battle.rules;
        rules.bind_terrain_assets(
            &assets,
            theater.extension,
            crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Fresh,
        );
        assert!(rules.terrain_spawner_frame_count("TIBTRE01").is_some());
        let registry =
            OverlayTypeRegistry::from_ini(&battle.processed_rules, Some(&battle.fixed_art));
        let mut sim = crate::sim::world::Simulation::new();
        sim.session_mut_for_test().set_map_width_for_test(8);
        sim.session_mut_for_test().set_map_height_for_test(8);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let template = resolved_grid(8, 8);
        sim.install_resolved_terrain_for_new_map(template.clone());
        *sim.map.overlay_grid = Some(OverlayGrid::new(8, 8));
        let objects: Vec<_> = names
            .iter()
            .map(|name| TerrainObject {
                rx: 2,
                ry: 2,
                name: (*name).into(),
            })
            .collect();
        assert_eq!(
            construct_terrain_objects(&mut sim, &objects, &rules, false),
            names.len()
        );
        seed_terrain_spawner_animation(
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &rules,
        );
        // The generated constructor funnel receives an already materialized
        // grid; the ordinary fixture supplies that same derived projection.
        for &id in sim.terrain_objects.cell_index().values() {
            crate::sim::terrain_object::mark_terrain_occupation(
                sim.terrain_objects.get(id).unwrap(),
                sim.map.resolved_terrain.as_mut(),
            );
        }
        Some((sim, rules, registry, template))
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn overlapping_retail_drills_keep_independent_ai_and_snapshot_continuations() {
        use crate::sim::snapshot::GameSnapshot;
        use crate::sim::world::Simulation;
        let Some((mut sim, rules, registry, template)) =
            retail_terrain_scene(&["TIBTRE01", "TIBTRE02"])
        else {
            return;
        };
        assert_eq!(
            sim.terrain_objects.animations().len(),
            2,
            "Terrain ctor71BB90 and AI71C730 retain one Stage/timer per object"
        );
        let mut expected_rng = sim.scenario_rng.clone();
        expected_rng.next_u32();
        expected_rng.next_u32();
        sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
        assert_eq!(
            sim.scenario_rng.logical_state(),
            expected_rng.logical_state()
        );
        for _ in 0..2 {
            sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
        }
        let stages = |world: &Simulation| {
            world
                .terrain_objects
                .objects()
                .values()
                .map(|object| {
                    (
                        world.interner.resolve(object.type_ref()).to_owned(),
                        world.terrain_objects.animations()[&object.stable_id()].current_frame(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            stages(&sim),
            [("TIBTRE01".into(), 2), ("TIBTRE02".into(), 1)]
        );
        *sim.scenario_rng = SimRng::new(0);
        let bytes = GameSnapshot::save_validated(
            &sim,
            1,
            rules.simulation_config_hash(),
            "overlapping drills",
            0,
        );
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        restored.rebuild_caches_after_load(template, Default::default(), &rules);
        restored
            .restore_map_authority_after_snapshot_load(&rules, &registry, None)
            .unwrap();
        for _ in 0..8 {
            sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
            restored.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
            assert_eq!(stages(&sim), stages(&restored));
            assert_eq!(
                sim.scenario_rng.logical_state(),
                restored.scenario_rng.logical_state()
            );
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn overlapping_terrain_uninit_preserves_successors_and_native_cell_projections() {
        use crate::sim::occupancy::CellObjectMember::Terrain;
        use crate::sim::snapshot::GameSnapshot;
        use crate::sim::world::{Simulation, UninitContext};
        let Some((mut sim, rules, registry, template)) =
            retail_terrain_scene(&["TIBTRE01", "TIBTRE02", "TREE01"])
        else {
            return;
        };
        let ids: Vec<_> = sim.terrain_objects.objects().keys().copied().collect();
        let (older, middle, head) = (ids[0], ids[1], ids[2]);
        let count = |sim: &mut Simulation| {
            let grid = crate::sim::pathfinding::PathGrid::new(8, 8);
            sim.movement_pass_cache
                .blocker_plane(
                    &mut sim.substrate.entities,
                    &grid,
                    sim.map.resolved_terrain.as_ref(),
                    &sim.terrain_objects,
                    sim.map.overlay_grid.as_ref(),
                    &sim.interner,
                    &rules,
                )
                .count_at(1, 2)
        };
        assert_eq!(count(&mut sim), 3);
        assert_eq!(
            crate::sim::world::cell_objects(
                &sim.substrate.occupancy,
                &sim.terrain_objects,
                (2, 2),
                crate::sim::movement::locomotor::MovementLayer::Ground
            )
            .collect::<Vec<_>>(),
            [Terrain(head), Terrain(middle), Terrain(older)]
        );
        assert!(
            !sim.terrain_objects.spawning_cells().contains(&(2, 2)),
            "CanPlaceTiberium4838E0 reads the first Terrain type"
        );
        // Controlled inherited UnInit, not a claim that stock immune drills
        // can be killed by a weapon. Expiry bypasses the non-head middle ID.
        sim.uninit_with_context(middle, UninitContext::new(&rules));
        assert_eq!(
            sim.terrain_objects.members_at((2, 2)).collect::<Vec<_>>(),
            [head, older]
        );
        assert_eq!(
            sim.terrain_objects.next_in_cell(middle),
            Some(older),
            "RemoveContent47EAF7 retains Next on the already-bypassed arm"
        );
        assert_eq!(
            crate::sim::world::next_cell_object(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                Terrain(head)
            ),
            Some(Terrain(older))
        );
        assert_eq!(
            crate::sim::world::next_cell_object(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                Terrain(middle)
            ),
            Some(Terrain(older))
        );
        assert!(!sim.terrain_objects.animations().contains_key(&middle));
        assert!(sim.substrate.pending_delete.contains_object(&middle));
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(2, 2),
            0,
            "Unmark literally AND-clears bits, without overlap reference counts"
        );
        assert!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(2, 2)
                .unwrap()
                .terrain_object_occupation
                .is_some()
        );
        assert_eq!(count(&mut sim), 2);
        let bytes = GameSnapshot::save_validated(
            &sim,
            1,
            rules.simulation_config_hash(),
            "Terrain successor",
            0,
        );
        let mut sim = GameSnapshot::load(&bytes).unwrap().sim;
        sim.restore_after_snapshot_load().unwrap();
        sim.rebuild_caches_after_load(template, Default::default(), &rules);
        sim.restore_map_authority_after_snapshot_load(&rules, &registry, None)
            .unwrap();
        assert_eq!(
            sim.terrain_objects.members_at((2, 2)).collect::<Vec<_>>(),
            [head, older]
        );
        assert_eq!(count(&mut sim), 2);
        sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
        assert!(
            sim.terrain_objects.get(middle).is_none(),
            "common late drain removes only the retired instance"
        );
        let retained_stage = sim.terrain_objects.animations()[&older].clone();
        sim.uninit_with_context(head, UninitContext::new(&rules));
        assert_eq!(sim.terrain_objects.id_at((2, 2)), Some(older));
        assert!(sim.terrain_objects.spawning_cells().contains(&(2, 2)));
        assert_eq!(sim.terrain_objects.animations()[&older], retained_stage);
        assert!(sim.terrain_objects.get(older).unwrap().in_logic_vector());
        assert!(sim.substrate.display.layer_of(older).is_some());
        assert_eq!(count(&mut sim), 1);
        sim.uninit_with_context(older, UninitContext::new(&rules));
        assert_eq!(sim.terrain_objects.id_at((2, 2)), None);
        assert!(sim.terrain_objects.spawning_cells().is_empty());
        assert_eq!(count(&mut sim), 0);
        sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
        assert!(sim.terrain_objects.objects().is_empty());
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn destructible_retail_drill_constructs_its_c4_anim_and_restores_until_cleanup() {
        use crate::map::overlay::TerrainObject;
        use crate::sim::snapshot::GameSnapshot;
        use crate::sim::world::SimSoundEvent;

        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "XMP03T4.MAP",
            &IniFile::from_str("[TIBTRE01]\nImmune=no\n"),
        ) else {
            return;
        };
        let (_, mut assets) = crate::rules::retail_ini_fixture::retail_scenario_assets().unwrap();
        let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let mut rules = battle.rules;
        rules.bind_terrain_assets(
            &assets,
            theater.extension,
            crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Fresh,
        );
        let roots = crate::rules::effect_asset_catalog::anim_class_roots(&rules);
        rules.bind_anim_class_assets(&roots, &assets, theater.extension, "TEMPERATE");
        let registry =
            OverlayTypeRegistry::from_ini(&battle.processed_rules, Some(&battle.fixed_art));
        let mut sim = crate::sim::world::Simulation::with_seed(0);
        sim.session.set_map_width_for_test(8);
        sim.session.set_map_height_for_test(8);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let template = resolved_grid(8, 8);
        sim.install_resolved_terrain_for_new_map(template.clone());
        *sim.map.overlay_grid = Some(OverlayGrid::new(8, 8));
        let objects = [
            TerrainObject {
                rx: 2,
                ry: 2,
                name: "TIBTRE01".into(),
            },
            TerrainObject {
                rx: 4,
                ry: 2,
                name: "TIBTRE02".into(),
            },
        ];
        assert_eq!(
            construct_terrain_objects(&mut sim, &objects, &rules, false),
            2
        );
        let doomed = sim.terrain_objects.id_at((2, 2)).unwrap();
        let immune = sim.terrain_objects.id_at((4, 2)).unwrap();
        let impact = sim.terrain_objects.get(doomed).unwrap().world_coord();
        let he = rules.warhead("HE").unwrap();
        let he_ref = sim.interner.intern("HE");
        for id in [immune, doomed] {
            let at = sim.terrain_objects.get(id).unwrap().world_coord();
            crate::sim::combat::world_receiver::apply_area_damage(
                &mut sim,
                &rules,
                Some(&registry),
                at,
                10000,
                he,
                true,
                (crate::sim::combat::RAD_NO_ATTACKER, None, he_ref),
                &mut crate::sim::world::FrameEffects::default(),
            );
            if id == immune {
                assert_eq!(sim.terrain_objects.get(id).unwrap().health(), 200);
                assert_eq!(
                    sim.anims().count(),
                    0,
                    "stock immunity must not construct an explosion"
                );
            }
        }
        let (anim_id, anim) = sim
            .anims()
            .next()
            .expect("Terrain71BA85 constructs before nested C4");
        let anim_id = *anim_id;
        // SelectAnim48A5EB..48A615: damage100 picks slot4 of the retail Super list.
        assert_eq!(sim.interner.resolve(anim.type_id()), "XGRYMED2");
        assert_eq!(
            [
                anim.world_coord().x,
                anim.world_coord().y,
                anim.world_coord().z
            ],
            [impact.x, impact.y, impact.z]
        );
        assert_eq!((anim.draw_flags(), anim.z_adjust()), (0x2600, -15));
        assert!(sim.sound_events.iter().any(|event| matches!(event,
            SimSoundEvent::AnimationStarted { anim_id: id, sound_id, .. }
                if *id == anim_id && sound_id.name_in(&rules) == "EXPLOSION12"
        )));
        assert!(!sim.terrain_objects.get(doomed).unwrap().is_live());
        *sim.scenario_rng = SimRng::new(0); // Native load resets this stream.
        let saved = GameSnapshot::save_validated(
            &sim,
            1,
            rules.simulation_config_hash(),
            "drill explosion",
            0,
        );
        let mut restored = GameSnapshot::load(&saved).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        restored.rebuild_caches_after_load(template, Default::default(), &rules);
        restored
            .restore_map_authority_after_snapshot_load(&rules, &registry, None)
            .unwrap();
        assert_eq!(sim.anim(anim_id), restored.anim(anim_id));
        for _ in 0..200 {
            sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
            restored.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
            assert_eq!(sim.anim(anim_id), restored.anim(anim_id));
            if sim.anim(anim_id).is_none() {
                break;
            }
        }
        assert!(
            sim.anim(anim_id).is_none(),
            "the normal Anim lifecycle must retire the explosion"
        );
        assert!(sim.terrain_objects.get(doomed).is_none());
        assert!(restored.terrain_objects.get(doomed).is_none());
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn wood_splash_reaches_both_overlapping_retail_trees_before_lethal_cleanup() {
        let Some((mut sim, rules, registry, _)) = retail_terrain_scene(&["TREE01", "TREE01"])
        else {
            return;
        };
        let ids: Vec<_> = sim.terrain_objects.members_at((2, 2)).collect();
        let impact = sim.terrain_objects.get(ids[0]).unwrap().world_coord();
        let warhead = rules.warhead("HE").unwrap();
        let warhead_ref = sim.interner.intern("HE");
        crate::sim::combat::world_receiver::apply_area_damage(
            &mut sim,
            &rules,
            Some(&registry),
            impact,
            10,
            warhead,
            true,
            (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
            &mut crate::sim::world::FrameEffects::default(),
        );
        for &id in &ids {
            let tree = sim.terrain_objects.get(id).unwrap();
            assert!(
                tree.health() > 0 && tree.health() < tree.max_health(),
                "the non-head receiver must not be skipped"
            );
        }
        crate::sim::combat::world_receiver::apply_area_damage(
            &mut sim,
            &rules,
            Some(&registry),
            impact,
            10000,
            warhead,
            true,
            (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(sim.terrain_objects.id_at((2, 2)), None);
        assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(2, 2), 0);
        sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
        assert!(sim.terrain_objects.objects().is_empty());
    }

    fn retail_terrain_foundation_scene(
        template: ResolvedTerrainGrid,
    ) -> Option<(
        crate::sim::world::Simulation,
        RuleSet,
        OverlayTypeRegistry,
        ResolvedTerrainGrid,
    )> {
        use crate::rules::process_owner::NativeScenarioRulesPrefix;
        use crate::rules::retail_sources::RetailRulesSources;

        let (_, startup_assets) = crate::rules::retail_ini_fixture::retail_assets()?;
        let mut sources = RetailRulesSources::select(&startup_assets).unwrap();
        sources
            .artmd
            .ini
            .merge(&IniFile::from_str("[TREE01]\nFoundation=2x2\n"));
        let audio = crate::rules::audio_sources::AudioDefinitions::select(&startup_assets);
        let mut owner = sources
            .into_owner(audio.sounds().clone(), audio.eva().clone())
            .unwrap();
        let (root, mut assets) = crate::rules::retail_ini_fixture::retail_scenario_assets()?;
        let map =
            crate::map::source::load_map_by_name_or_path_with_assets(&root, "XMP03T4.MAP", &assets)
                .unwrap();
        let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let mode =
            crate::rules::retail_sources::select_mode_ini(&assets, Some("MPBattleMD.INI")).unwrap();
        let (mut rules, _, _, _) = owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(mode.as_ref()),
                &map.map.ini,
            )
            .unwrap()
            .into_parts();
        rules.bind_terrain_assets(
            &assets,
            theater.extension,
            crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Fresh,
        );
        let registry = rules.overlay_registry().clone();
        let mut sim = crate::sim::world::Simulation::with_seed(31);
        sim.session_mut_for_test()
            .set_map_width_for_test(template.width());
        sim.session_mut_for_test()
            .set_map_height_for_test(template.height());
        // This fixture starts at the real Terrain constructor phase; the
        // normal app launch captures exercise the complete Scenario prefix.
        *sim.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        *sim.map.overlay_grid = Some(OverlayGrid::new(template.width(), template.height()));
        sim.install_resolved_terrain_for_new_map(template.clone());
        Some((sim, rules, registry, template))
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn terrain_foundation_cells_receive_nonanchor_damage_and_leave_through_common_cleanup() {
        use crate::map::overlay::{OverlayEntry, TerrainObject};
        use crate::sim::combat::combat_aoe::AreaDamageReceiver;
        use crate::sim::combat::world_receiver::{apply_area_damage, collect_area};
        use crate::sim::world::FrameEffects;

        let Some((mut sim, rules, registry, _)) =
            retail_terrain_foundation_scene(resolved_grid(8, 8))
        else {
            return;
        };
        let ore = registry.id_for_name("TIB01").unwrap();
        *sim.map.overlay_grid = Some(OverlayGrid::from_overlay_entries(
            &[
                OverlayEntry {
                    rx: 2,
                    ry: 2,
                    overlay_id: ore,
                    frame: 7,
                },
                OverlayEntry {
                    rx: 3,
                    ry: 2,
                    overlay_id: ore,
                    frame: 7,
                },
            ],
            8,
            8,
        ));
        let before_rng = sim.scenario_rng.logical_state();
        let before_cursor =
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref())
                .unwrap();
        construct_terrain_objects_with_rules(
            &mut sim,
            &[TerrainObject {
                rx: 2,
                ry: 2,
                name: "TREE01".into(),
            }],
            &mut TerrainConstructionRules::Projected(&rules),
            false,
            TerrainConstructionMode::Authored(&registry),
        )
        .unwrap();
        let id = sim.terrain_objects.id_at((2, 2)).unwrap();
        let cells = [(2, 2), (3, 2), (2, 3), (3, 3)];
        // TerrainMark71BFF8 -> PlaceDown5683C0 visits selector3's four
        // initialized offsets71D69F..71D734, with one shared Object+30.
        assert_eq!(sim.terrain_objects.cell_index().len(), 4);
        assert_eq!(sim.scenario_rng.logical_state(), before_rng);
        assert_eq!(
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref()),
            Some(before_cursor.wrapping_add(1))
        );
        assert!(sim.rebuild_dynamic_navigation(&rules));
        for cell in cells {
            assert_eq!(sim.terrain_objects.id_at(cell), Some(id));
            assert!(
                !crate::sim::world::path_grid_snapshot(&sim.map.path_grid)
                    .unwrap()
                    .is_walkable(cell.0, cell.1)
            );
        }
        assert_ne!(
            sim.substrate.raw_cell_occupation.ground_bits(2, 2) & 0x1C,
            0
        );
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(3, 2) & 0x1C,
            0
        );
        assert_eq!(
            sim.map.overlay_grid.as_ref().unwrap().cell(2, 2).overlay_id,
            None
        );
        assert_eq!(
            sim.map.overlay_grid.as_ref().unwrap().cell(3, 2).overlay_id,
            Some(ore)
        );

        let he = rules.warhead("HE").unwrap();
        let he_ref = sim.interner.intern("HE");
        let origin = (crate::sim::combat::RAD_NO_ATTACKER, None, he_ref);
        let collected = collect_area(
            &mut sim,
            &rules,
            Some(&registry),
            (2, 2),
            10,
            he,
            true,
            origin,
            None,
            0,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let records: Vec<_> = collected
            .receivers
            .iter()
            .filter_map(|receiver| match receiver {
                AreaDamageReceiver::Terrain(event) => Some(*event),
                _ => None,
            })
            .collect();
        assert_eq!(
            records.len(),
            4,
            "AreaDamage489280 retains every visited Cell record"
        );
        let secondary = *records
            .iter()
            .find(|event| (event.rx, event.ry) == (3, 2))
            .unwrap();
        sim.commit_noncombat_aoe_receivers(
            &rules,
            Some(&registry),
            &collected.receivers,
            &mut FrameEffects::default(),
        );
        let health = sim.terrain_objects.get(id).unwrap().health();
        assert!(health > 0 && health < sim.terrain_objects.get(id).unwrap().max_health());
        // TakeDamage71B920 has no Cell argument: this actual collected
        // non-anchor record must reach the same retained receiver.
        sim.commit_direct_terrain_damage_receiver(
            &rules,
            Some(&registry),
            secondary,
            false,
            &mut FrameEffects::default(),
        );
        assert!(sim.terrain_objects.get(id).unwrap().health() < health);
        let impact = sim.terrain_objects.get(id).unwrap().world_coord();
        apply_area_damage(
            &mut sim,
            &rules,
            Some(&registry),
            impact,
            10000,
            he,
            true,
            origin,
            &mut FrameEffects::default(),
        );
        for cell in cells {
            assert_eq!(sim.terrain_objects.id_at(cell), None);
            assert!(
                crate::sim::world::path_grid_snapshot(&sim.map.path_grid)
                    .unwrap()
                    .is_walkable(cell.0, cell.1)
            );
        }
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(2, 2) & 0x1C,
            0
        );
        assert!(sim.substrate.pending_delete.contains_object(&id));
        sim.process_pending_delete_with(&rules, &mut FrameEffects::default(), 1, true);
        assert!(sim.terrain_objects.get(id).is_none());
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn terrain_foundation_cells_restore_shared_live_heads_and_pick_up_in_native_order() {
        use crate::map::overlay::TerrainObject;
        use crate::sim::snapshot::GameSnapshot;
        use crate::sim::world::UninitContext;

        let Some((mut sim, rules, registry, template)) =
            retail_terrain_foundation_scene(resolved_grid(8, 8))
        else {
            return;
        };
        construct_terrain_objects_with_rules(
            &mut sim,
            &[
                TerrainObject {
                    rx: 2,
                    ry: 2,
                    name: "TREE01".into(),
                },
                TerrainObject {
                    rx: 1,
                    ry: 1,
                    name: "TREE01".into(),
                },
            ],
            &mut TerrainConstructionRules::Projected(&rules),
            false,
            TerrainConstructionMode::Authored(&registry),
        )
        .unwrap();
        let ids: Vec<_> = sim.terrain_objects.objects().keys().copied().collect();
        let (older, newer) = (ids[0], ids[1]);
        // The last new recipient2,2 overwrites the ONE Next with older.
        // Therefore1,1 exposes older despite lying outside its own list.
        assert_eq!(
            sim.terrain_objects.members_at((1, 1)).collect::<Vec<_>>(),
            [newer, older]
        );
        assert_eq!(
            sim.terrain_objects.members_at((3, 3)).collect::<Vec<_>>(),
            [older]
        );
        let saved_heads = sim.terrain_objects.cell_index().clone();
        let bytes =
            GameSnapshot::save_validated(&sim, 0, rules.simulation_config_hash(), "Terrain2x2", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        restored.rebuild_caches_after_load(template, Default::default(), &rules);
        restored
            .restore_map_authority_after_snapshot_load(&rules, &registry, None)
            .unwrap();
        assert_eq!(restored.terrain_objects.cell_index(), &saved_heads);
        assert_eq!(
            restored
                .terrain_objects
                .members_at((1, 1))
                .collect::<Vec<_>>(),
            [newer, older]
        );
        assert!(
            restored
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(2, 1)
                .unwrap()
                .terrain_object_occupation
                .is_some()
        );
        restored.uninit_with_context(newer, UninitContext::new(&rules));
        // RemoveContent47EAF0 clears shared Next only when found: the first
        // recipient keeps older, the later heads receive the now-null Next.
        assert_eq!(restored.terrain_objects.id_at((1, 1)), Some(older));
        for cell in [(2, 1), (1, 2), (2, 2)] {
            assert_eq!(restored.terrain_objects.id_at(cell), None);
        }
        assert_eq!(restored.terrain_objects.id_at((3, 3)), Some(older));
        assert!(restored.terrain_objects.get(older).unwrap().is_live());
        restored.process_pending_delete_with(&rules, &mut Default::default(), 1, true);
        assert!(restored.terrain_objects.get(newer).is_none());
        // Keep the exposed older object live; later native destruction of a
        // foreign direct head is a separate dangling-pointer boundary.
        let bytes = GameSnapshot::save_validated(
            &restored,
            0,
            rules.simulation_config_hash(),
            "Terrain2x2 survivor",
            0,
        );
        GameSnapshot::load(&bytes)
            .unwrap()
            .sim
            .restore_after_snapshot_load()
            .unwrap();
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn terrain_foundation_cells_mark_dummy_source_for_allocated_secondary_recipients() {
        use crate::map::overlay::TerrainObject;
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::RawCellKey;
        use crate::sim::world::UninitContext;

        let mut template = resolved_grid(4, 4);
        template.test_set_native_allocated_cells(&[(2, 1), (1, 2), (2, 2)]);
        assert!(template.native_fixed_cell_index(1, 1).is_none());
        assert!(
            [(2, 1), (1, 2), (2, 2)]
                .into_iter()
                .all(|(x, y)| template.native_fixed_cell_index(x, y).is_some())
        );
        let Some((mut sim, rules, registry, _)) = retail_terrain_foundation_scene(template) else {
            return;
        };
        let infantry_owner = sim.interner.intern("Americans");
        sim.substrate.raw_cell_occupation.write_occupant(
            RawCellKey::Dummy,
            MovementLayer::Ground,
            0x03,
            Some(infantry_owner),
            true,
        );
        construct_terrain_objects_with_rules(
            &mut sim,
            &[TerrainObject {
                rx: 1,
                ry: 1,
                name: "TREE01".into(),
            }],
            &mut TerrainConstructionRules::Projected(&rules),
            false,
            TerrainConstructionMode::Authored(&registry),
        )
        .unwrap();
        let id = *sim.terrain_objects.objects().keys().next().unwrap();
        // PlaceDown568471 checks each allocation; CellAddContent47EA52
        // still passes retained Object.Location to TerrainMarkOccupation.
        assert_eq!(sim.terrain_objects.cell_index().len(), 3);
        assert_eq!(sim.terrain_objects.id_at((1, 1)), None);
        assert_ne!(
            sim.substrate
                .raw_cell_occupation
                .bits_at(RawCellKey::Dummy, MovementLayer::Ground)
                & 0x1C,
            0
        );
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .occupant_at(RawCellKey::Dummy, MovementLayer::Ground)
                .1,
            Some(infantry_owner)
        );
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(1, 1) & 0x1C,
            0
        );
        assert!(sim.rebuild_dynamic_navigation(&rules));
        sim.uninit_with_context(id, UninitContext::new(&rules));
        assert!(sim.terrain_objects.cell_index().is_empty());
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .occupant_at(RawCellKey::Dummy, MovementLayer::Ground),
            (0x03, Some(infantry_owner))
        );
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .bits_at(RawCellKey::Dummy, MovementLayer::Ground)
                & 0x1C,
            0
        );
        for cell in [(2, 1), (1, 2), (2, 2)] {
            assert!(
                crate::sim::world::path_grid_snapshot(&sim.map.path_grid)
                    .unwrap()
                    .is_walkable(cell.0, cell.1)
            );
        }
    }

    /// A map entry becomes a live force-fire target through the real weapon.
    #[test]
    fn gsi_17_01_map_terrain_entry_becomes_a_force_fireable_object() {
        use crate::map::overlay::parse_terrain_objects;
        use crate::sim::combat::Health;
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::game_entity::GameEntity;
        use crate::sim::pathfinding::PathGrid;
        use crate::sim::terrain_object::TerrainObjectLifecycle;
        use crate::sim::world::Simulation;

        // Stock-shaped rules: TREE01 declares no Strength, so it resolves
        // through `[General] TreeStrength`, and no Immune/LegalTarget keys —
        // exactly as `ini/rulesmd.ini` writes it. `Wood=yes` on the warhead is
        // what lets a shot reach a terrain object at all.
        let rules_ini = IniFile::from_str(
            "[General]\nTreeStrength=200\n\
             [InfantryTypes]\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [VehicleTypes]\n0=MTNK\n\
             [TerrainTypes]\n0=TREE01\n\
             [TREE01]\nName=Tree\nTemperateOccupationBits=4\nSnowOccupationBits=6\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=105mm\n\
             [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\
             [AP]\nWood=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
        );
        let rules = RuleSet::from_ini(&rules_ini).expect("rules");

        // Real map syntax: the `[Terrain]` key is `ry * 1000 + rx`.
        let map_ini = IniFile::from_str("[Terrain]\n5010=TREE01\n");
        let terrain_objects = parse_terrain_objects(&map_ini, 4);
        assert_eq!(terrain_objects.len(), 1);
        assert_eq!((terrain_objects[0].rx, terrain_objects[0].ry), (10, 5));

        let mut sim = Simulation::new();
        let attacker_id = sim.substrate.allocate_stable_id();
        let mut attacker = GameEntity::test_default(attacker_id, "MTNK", "Americans", 5, 5);
        attacker.health = Health::new(300);
        let owner_id = attacker.owner();
        // `test_default` interns both owner and type through the shared test
        // interner. Snapshot it only after constructing the entity so those
        // handles resolve through the Simulation that will execute the order.
        *sim.interner = crate::sim::intern::test_interner();

        sim.set_input_delay_ticks(0);
        *sim.map.resolved_terrain = Some(resolved_grid(64, 64));
        sim.substrate.entities.insert(attacker);
        assert!(matches!(
            sim.reveal(attacker_id),
            crate::sim::world::RevealOutcome::Revealed { .. }
        ));

        let constructed = construct_terrain_objects(&mut sim, &terrain_objects, &rules, false);
        assert_eq!(
            constructed, 1,
            "the [Terrain] entry constructs a live object"
        );
        let stable_id = sim.terrain_objects.cell_index()[&(10, 5)];
        assert_eq!(sim.terrain_objects.objects()[&stable_id].health(), 200);
        assert_eq!(
            sim.terrain_objects.objects()[&stable_id].occupation_bits(),
            4
        );

        let grid = PathGrid::test_all_passable(64, 64);
        sim.queue_command(CommandEnvelope::new(
            owner_id,
            sim.session.tick() + 1,
            Command::ForceAttackCell {
                attacker_id,
                target_rx: 10,
                target_ry: 5,
            },
        ));

        let mut damaged = false;
        let mut destroyed = false;
        let mut shots = 0usize;
        let mut targeted = false;
        let mut last_health = 200;
        for _ in 0..600 {
            let pending = sim.take_due_commands();
            sim.advance_tick(&pending, Some(&rules), Some(&grid), None, 100);
            shots += sim.fire_events.len();
            targeted |= sim
                .substrate
                .entities
                .get(attacker_id)
                .is_some_and(|e| e.attack_target.target().is_some());
            match sim.terrain_objects.objects().get(&stable_id) {
                Some(terrain) => {
                    last_health = terrain.health();
                    damaged |= terrain.health() < 200;
                    if terrain.lifecycle() == TerrainObjectLifecycle::Destroyed {
                        destroyed = true;
                        break;
                    }
                }
                None => {
                    // Terminal Terrain follows ObjectClass UnInit: it remains
                    // resolvable until the common post-frame delete drain, then
                    // its physical record is finalized in this same advance.
                    destroyed = true;
                    break;
                }
            }
        }

        assert!(
            damaged,
            "force-fire on the tree cell must damage the tree \
             (targeted={targeted}, shots={shots}, health={})",
            last_health
        );
        assert!(destroyed, "sustained force-fire must destroy the tree");
        assert!(
            !sim.terrain_objects.cell_index().contains_key(&(10, 5)),
            "a destroyed tree releases its cell"
        );
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(10, 5) & 0x1C,
            0,
            "a destroyed tree releases its raw occupation bits"
        );
    }

    #[test]
    fn gsi_04_12_terrain_raw_occupation_seed_maps_theater_masks_at_source_cell() {
        use crate::map::overlay::TerrainObject;
        use crate::sim::terrain_object::TerrainObjectLifecycle;
        use crate::sim::world::Simulation;

        let ini = IniFile::from_str(
            "[InfantryTypes]\n\
             [VehicleTypes]\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [TerrainTypes]\n0=TERR0\n1=TERR1\n2=TERR2\n3=TERR4\n4=TERR7\n\
             [TERR0]\nTemperateOccupationBits=0\nSnowOccupationBits=7\n\
             [TERR1]\nTemperateOccupationBits=1\nSnowOccupationBits=4\n\
             [TERR2]\nTemperateOccupationBits=2\nSnowOccupationBits=2\n\
             [TERR4]\nTemperateOccupationBits=4\nSnowOccupationBits=1\n\
             [TERR7]\nTemperateOccupationBits=7\nSnowOccupationBits=0\n",
        );
        let mut rules = RuleSet::from_ini(&ini).expect("terrain raw rules");
        rules
            .terrain_object_types
            .get_mut("TERR7")
            .expect("TERR7")
            .merge_art_foundation("2x2");
        let objects = [
            TerrainObject {
                rx: 2,
                ry: 2,
                name: "TERR0".to_string(),
            },
            TerrainObject {
                rx: 6,
                ry: 2,
                name: "TERR1".to_string(),
            },
            TerrainObject {
                rx: 10,
                ry: 2,
                name: "TERR2".to_string(),
            },
            TerrainObject {
                rx: 14,
                ry: 2,
                name: "TERR4".to_string(),
            },
            TerrainObject {
                rx: 18,
                ry: 2,
                name: "TERR7".to_string(),
            },
        ];
        let source_masks = [[0u8, 1, 2, 4, 7], [7u8, 4, 2, 1, 0]];

        for (snow_theater, selected_masks) in [(false, source_masks[0]), (true, source_masks[1])] {
            let mut sim = Simulation::new();
            for object in &objects {
                sim.substrate
                    .raw_cell_occupation
                    .mark_deck(object.rx, object.ry, 0x5A);
            }

            let seeded = seed_terrain_animations(&mut sim, &objects, &rules, snow_theater);

            assert_eq!(seeded, 0, "all fixtures are recognized non-spawners");
            assert!(sim.terrain_objects.animations().is_empty());
            assert_eq!(sim.terrain_objects.objects().len(), objects.len());
            for (object, source_mask) in objects.iter().zip(selected_masks) {
                let expected_raw = match source_mask {
                    0 => 0x00,
                    1 => 0x04,
                    2 => 0x08,
                    4 => 0x10,
                    7 => 0x1C,
                    other => panic!("unexpected fixture source mask {other}"),
                };
                assert_eq!(
                    sim.substrate
                        .raw_cell_occupation
                        .ground_bits(object.rx, object.ry),
                    expected_raw,
                    "snow={snow_theater} type={} source={source_mask}",
                    object.name
                );
                assert_eq!(
                    sim.substrate
                        .raw_cell_occupation
                        .deck_bits(object.rx, object.ry),
                    0x5A,
                    "terrain raw producer is ground-only"
                );
                let stable_id = sim.terrain_objects.cell_index()[&(object.rx, object.ry)];
                let terrain = &sim.terrain_objects.objects()[&stable_id];
                assert_eq!(terrain.occupation_bits(), i32::from(source_mask));
                assert_eq!(terrain.lifecycle(), TerrainObjectLifecycle::Live);
            }

            for foundation_only_cell in [(19, 2), (18, 3), (19, 3)] {
                assert_eq!(
                    sim.substrate
                        .raw_cell_occupation
                        .ground_bits(foundation_only_cell.0, foundation_only_cell.1),
                    0,
                    "2x2 TERR7 foundation must repeatedly target only its source cell"
                );
                assert_eq!(
                    sim.substrate
                        .raw_cell_occupation
                        .deck_bits(foundation_only_cell.0, foundation_only_cell.1),
                    0
                );
            }
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_tree_signed_masks_survive_authored_mark_restore_and_limbo() {
        use crate::sim::world::Simulation;
        let assert_movement_zone = |sim: &Simulation| {
            let zone = crate::sim::pathfinding::zone_build::movement_class_for_cell(
                sim.map.resolved_terrain.as_ref().unwrap(),
                2,
                2,
            );
            // CellClass::RecalcZoneType483DFB/483E12 compares the full
            // selected dword with exactly7, independently of occupation.
            assert_eq!(zone, crate::map::resolved_terrain::zone_class::BUILDING);
            use crate::rules::locomotor_type::MovementZone;
            use crate::sim::pathfinding::passability::is_passable_for_zone;
            assert!(is_passable_for_zone(zone, MovementZone::Infantry));
            assert!(!is_passable_for_zone(zone, MovementZone::Destroyer));
        };
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
            &IniFile::from_str("[TREE01]\nTemperateOccupationBits=8\nSnowOccupationBits=-1\n"),
        ) else {
            return;
        };
        let rules = battle.rules;
        let registry = OverlayTypeRegistry::empty();
        let objects = crate::map::overlay::parse_terrain_objects(
            &IniFile::from_str("[Terrain]\n2002=TREE01\n"),
            4,
        );
        // Native Mark_Occupation71C17B..71C199 tests only bits1/2/4.
        // These two authored boundaries distinguish both old clamp errors.
        for (snow, mask, marked) in [(false, 8, 0xA3), (true, -1, 0xBF)] {
            let template = resolved_grid(4, 4);
            let mut sim = Simulation::new();
            sim.session_mut_for_test().set_map_width_for_test(4);
            sim.session_mut_for_test().set_map_height_for_test(4);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            sim.install_resolved_terrain_for_new_map(template.clone());
            *sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(4, 4));
            *sim.native_unique_ids = Some(
                crate::sim::native_identity::build_noncampaign_fresh_id_prefix(
                    0, 0, 0, 0, 0, 0, 1, 1,
                )
                .into_cursor(),
            );
            sim.substrate.raw_cell_occupation.mark_ground(2, 2, 0xA3);
            assert_eq!(
                construct_terrain_objects_with_rules(
                    &mut sim,
                    &objects,
                    &mut TerrainConstructionRules::Projected(&rules),
                    snow,
                    TerrainConstructionMode::Authored(&registry),
                )
                .unwrap(),
                1
            );
            let id = sim.terrain_objects.cell_index()[&(2, 2)];
            assert_eq!(sim.terrain_objects.objects()[&id].occupation_bits(), mask);
            assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(2, 2), marked);
            assert_eq!(
                sim.map
                    .resolved_terrain
                    .as_ref()
                    .unwrap()
                    .cell(2, 2)
                    .unwrap()
                    .terrain_object_occupation,
                Some(mask)
            );
            assert_movement_zone(&sim);

            let bytes = crate::sim::snapshot::GameSnapshot::save_validated(
                &sim,
                1,
                rules.simulation_config_hash(),
                "terrain mask",
                0,
            );
            let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
                .unwrap()
                .sim;
            restored.restore_after_snapshot_load().unwrap();
            restored.rebuild_caches_after_load(template, Default::default(), &rules);
            restored
                .restore_map_authority_after_snapshot_load(&rules, &registry, None)
                .unwrap();
            restored.resolve_type_handles(&rules);
            assert_eq!(
                restored.substrate.raw_cell_occupation.ground_bits(2, 2),
                marked
            );
            assert_eq!(
                restored.terrain_objects.objects()[&id].occupation_bits(),
                mask
            );
            assert_eq!(
                restored
                    .map
                    .resolved_terrain
                    .as_ref()
                    .unwrap()
                    .cell(2, 2)
                    .unwrap()
                    .terrain_object_occupation,
                Some(mask)
            );
            assert_movement_zone(&restored);
            // Stock HE takes the real area receiver through Terrain's lethal
            // owner, whose Limbo clears the selected occupation bits.
            let impact = restored.terrain_objects.objects()[&id].world_coord();
            let warhead = rules.warhead("HE").unwrap();
            let warhead_ref = restored.intern("HE");
            crate::sim::combat::world_receiver::apply_area_damage(
                &mut restored,
                &rules,
                Some(&registry),
                impact,
                10000,
                warhead,
                true,
                (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
                &mut crate::sim::world::FrameEffects::default(),
            );
            assert_eq!(
                restored.substrate.raw_cell_occupation.ground_bits(2, 2),
                0xA3
            );
            assert!(!restored.terrain_objects.cell_index().contains_key(&(2, 2)));
            assert_eq!(
                restored
                    .map
                    .resolved_terrain
                    .as_ref()
                    .unwrap()
                    .cell(2, 2)
                    .unwrap()
                    .terrain_object_occupation,
                None
            );
        }
    }

    #[test]
    fn retail_zero_cell_terrain_retains_limbo_identity_through_restore_and_cleanup() {
        use crate::map::overlay::OverlayEntry;
        use crate::sim::snapshot::GameSnapshot;
        use crate::sim::world::{LifecycleTestEvent, Simulation, UninitContext};

        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = battle.rules;
        let registry =
            OverlayTypeRegistry::from_ini(&battle.processed_rules, Some(&battle.fixed_art));
        let ore = registry.id_for_name("TIB01").unwrap();
        let objects = crate::map::overlay::parse_terrain_objects(
            &IniFile::from_str("[Terrain]\n0=TIBTRE01\n2002=TREE01\n"),
            4,
        );
        let mut sim = Simulation::with_seed(31);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let mut grid = resolved_grid(4, 4);
        // Resize565C10 never allocates cell0 in a legal authored map.
        grid.test_set_native_allocated_cells(&[(2, 2)]);
        sim.install_resolved_terrain_for_new_map(grid.clone());
        *sim.map.overlay_grid = Some(OverlayGrid::from_overlay_entries(
            &[OverlayEntry {
                rx: 0,
                ry: 0,
                overlay_id: ore,
                frame: 7,
            }],
            4,
            4,
        ));
        sim.substrate.raw_cell_occupation.mark_ground(0, 0, 0xE0);
        *sim.native_unique_ids = Some(
            crate::sim::native_identity::build_noncampaign_fresh_id_prefix(0, 0, 0, 0, 0, 0, 1, 1)
                .into_cursor(),
        );
        let before_id = sim.native_unique_ids.as_ref().unwrap().current_raw();
        let rng = sim.scenario_rng.native_state_hex();
        assert_eq!(
            construct_terrain_objects_with_rules(
                &mut sim,
                &objects,
                &mut TerrainConstructionRules::Projected(&rules),
                false,
                TerrainConstructionMode::Authored(&registry),
            )
            .unwrap(),
            2
        );
        let zero = sim
            .terrain_objects
            .objects()
            .values()
            .find(|object| object.cell() == (0, 0))
            .unwrap();
        let id = zero.stable_id();
        assert_eq!(
            zero.world_coord(),
            crate::sim::projectile::ProjectileCoord::new(0, 0, 0)
        );
        assert_eq!(
            zero.native_unique_id(),
            Some(before_id.wrapping_add(1) as i32)
        );
        assert!(zero.object_alive() && !zero.is_live() && !zero.in_logic_vector());
        assert_eq!(
            zero.health(),
            rules
                .terrain_object_type_case_insensitive("TIBTRE01")
                .unwrap()
                .strength
        );
        assert_eq!(sim.terrain_objects.cell_index().len(), 1);
        assert!(sim.terrain_objects.id_at((0, 0)).is_none());
        assert!(sim.substrate.display.layer_of(id).is_none());
        seed_terrain_spawner_animation(
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &rules,
        );
        assert!(sim.terrain_objects.animations().is_empty());
        assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(0, 0), 0xE0);
        assert_eq!(
            sim.map.overlay_grid.as_ref().unwrap().cell(0, 0).overlay_id,
            Some(ore)
        );
        assert_eq!(sim.scenario_rng.native_state_hex(), rng);

        let bytes = GameSnapshot::save(&sim, 0, 0, "zero terrain", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        restored.rebuild_caches_after_load(grid.clone(), Default::default(), &rules);
        assert!(restored.rebuild_dynamic_navigation(&rules));
        // Bare simulations have other load-time timer resets; compare the
        // retained Terrain owner rather than that unrelated whole-world hash.
        assert_eq!(
            restored.terrain_objects.objects(),
            sim.terrain_objects.objects()
        );
        assert!(restored.terrain_objects.get(id).unwrap().object_alive());
        let mut world = GameSnapshot::load(&bytes).unwrap().sim;
        world.restore_after_snapshot_load().unwrap();
        world.rebuild_caches_after_load(grid.clone(), Default::default(), &rules);
        assert!(world.rebuild_dynamic_navigation(&rules));
        let path = crate::sim::world::path_grid_snapshot(&world.map.path_grid).unwrap();
        world.with_object_placement_scope(|sim| {
            sim.uninit_with_context(id, UninitContext::new(&rules));
        });
        assert!(world.dirty_cells.radar().is_empty());
        assert!(std::sync::Arc::ptr_eq(
            &path,
            &crate::sim::world::path_grid_snapshot(&world.map.path_grid).unwrap()
        ));
        restored.clear_lifecycle_test_events_for_test();
        restored.dirty_cells.clear_radar_for_test();
        restored
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .native_cell_identity((9, 9));
        let path = crate::sim::world::path_grid_snapshot(&restored.map.path_grid).unwrap();
        restored.uninit_with_context(id, UninitContext::new(&rules));
        assert!(std::sync::Arc::ptr_eq(
            &path,
            &crate::sim::world::path_grid_snapshot(&restored.map.path_grid).unwrap()
        ));
        let dead = restored.terrain_objects.get(id).unwrap();
        assert!(!dead.object_alive());
        assert_eq!(
            dead.world_coord(),
            crate::sim::projectile::ProjectileCoord::new(0, 0, 0)
        );
        assert_eq!(
            restored.substrate.raw_cell_occupation.ground_bits(0, 0),
            0xE0
        );
        assert_eq!(restored.lifecycle_test_events_for_test().iter()
            .filter(|event| matches!(event, LifecycleTestEvent::TerrainExpiryBoundary { stable_id, .. } if *stable_id == id)).count(), 1);
        assert_eq!(restored.dirty_cells.radar(), vec![(0, 0)]);
        assert_eq!(
            restored
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .shared_cell_dummy()
                .snapshot()
                .coord,
            (0, 0)
        );
        let bytes = GameSnapshot::save(&restored, 0, 0, "dead zero terrain", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        restored.rebuild_caches_after_load(grid, Default::default(), &rules);
        assert!(restored.rebuild_dynamic_navigation(&rules));
        assert_eq!(
            restored.terrain_objects.get(id).unwrap().world_coord(),
            crate::sim::projectile::ProjectileCoord::new(0, 0, 0)
        );
        restored.dirty_cells.clear_radar_for_test();
        let path = crate::sim::world::path_grid_snapshot(&restored.map.path_grid).unwrap();
        restored.process_pending_delete_with(&rules, &mut Default::default(), 1, true);
        assert!(std::sync::Arc::ptr_eq(
            &path,
            &crate::sim::world::path_grid_snapshot(&restored.map.path_grid).unwrap()
        ));
        assert!(restored.terrain_objects.get(id).is_none());
        assert_eq!(restored.terrain_objects.cell_index().len(), 1);
        assert_eq!(restored.dirty_cells.radar(), vec![(0, 0)]);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn unknown_terrain_restores_type_binding_without_rebuilding_cell_membership_before_pickup() {
        use crate::rules::native_processing::ProcessedRulesLayers;
        use crate::rules::process_owner::NativeScenarioRulesPrefix;
        use crate::sim::native_identity::NativeUniqueIdCursor;
        use crate::sim::snapshot::GameSnapshot;
        use crate::sim::world::{Simulation, UninitContext};

        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mut owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
        let map = IniFile::from_str(
            "[Map]\nTheater=TEMPERATE\n[Terrain]\n2002=sMoKeY\n02002=TREE01\n\
             [sMoKeY]\nStrength=9000\n",
        );
        let mode =
            crate::rules::retail_sources::select_mode_ini(&assets, Some("MPBattleMD.INI")).unwrap();
        let (mut rules, _, _, _) = owner
            .load_scenario(NativeScenarioRulesPrefix::NonCampaign(mode.as_ref()), &map)
            .unwrap()
            .into_parts();
        let overlays = rules.overlay_registry().clone();
        let mut sim = Simulation::with_seed(31);
        sim.session_mut_for_test().set_map_width_for_test(4);
        sim.session_mut_for_test().set_map_height_for_test(4);
        // This phase fixture deliberately omits the full Scenario prefix;
        // the headless regression exercises it through actual retail loading.
        *sim.native_unique_ids = Some(NativeUniqueIdCursor::for_synthetic_simulation());
        let grid = resolved_grid(4, 4);
        sim.install_resolved_terrain_for_new_map(grid.clone());
        *sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(4, 4));
        let americans = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                americans, 0, None, true, 0, 10,
            ));
        construct_terrain_objects_with_rules(
            &mut sim,
            &crate::map::overlay::parse_terrain_objects(&map, 4),
            &mut TerrainConstructionRules::Authored {
                rules: &mut rules,
                owner: &mut owner,
            },
            false,
            TerrainConstructionMode::Authored(&overlays),
        )
        .unwrap();
        let unknown = sim
            .terrain_objects
            .objects()
            .values()
            .find(|object| sim.interner.resolve(object.type_ref()) == "sMoKeY")
            .unwrap();
        let unknown_id = unknown.stable_id();
        let native_id = unknown.native_unique_id();
        let known_id = sim.terrain_objects.id_at((2, 2)).unwrap();
        let known_raw_bits = sim.substrate.raw_cell_occupation.ground_bits(2, 2) & 0x1C;
        assert_ne!(
            known_raw_bits, 0,
            "retail known member must mark occupation"
        );
        let cursor =
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref());
        let bytes = GameSnapshot::save_validated(
            &sim,
            0,
            rules.simulation_config_hash(),
            "unknown Terrain",
            0,
        );

        // Older self-describing processed records lack the new cache field.
        // Their actual read history must preserve TREE01's bound footprint
        // while leaving the constructor-only member null.
        let mut legacy = serde_json::to_value(owner.saved_scenario_rules().unwrap()).unwrap();
        let members =
            legacy["native_type_construction_trace"]["registry_state"]["families"]["Terrain"]
                .as_array_mut()
                .unwrap();
        for name in ["TREE01", "sMoKeY"] {
            let member = members
                .iter_mut()
                .find(|member| member["native_stored_id"] == name)
                .unwrap();
            member["terrain_type_read_state"]
                .as_object_mut()
                .unwrap()
                .remove("occupy_list_bound");
        }
        let mut processed: ProcessedRulesLayers = serde_json::from_value(legacy).unwrap();
        let before_load = owner.project_saved_scenario_rules(&processed).unwrap();
        assert!(
            before_load
                .terrain_object_type_case_insensitive("TREE01")
                .unwrap()
                .has_occupy_list()
        );
        assert!(
            !before_load
                .terrain_object_type_case_insensitive("SMOKEY")
                .unwrap()
                .has_occupy_list()
        );

        // Fresh MapPickUp56884C sees the null list and cannot unmark the
        // older Cell member. TerrainLimbo's independent suffix still runs.
        sim.uninit_with_context(unknown_id, UninitContext::new(&rules));
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(2, 2) & 0x1C,
            known_raw_bits
        );
        assert_eq!(sim.terrain_objects.id_at((2, 2)), Some(known_id));

        // TypeLoad71E22D binds table0 (initialized by71D580), while CellLoad
        //483B9F keeps its saved FirstObject. RemoveContent47EAF7 then unmarks
        // even though this restored unknown is absent from that Cell chain.
        processed.restore_object_image_loads("TEMPERATE").unwrap();
        let loaded_rules = owner.project_saved_scenario_rules(&processed).unwrap();
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        restored.rebuild_caches_after_load(grid, Default::default(), &loaded_rules);
        restored
            .restore_map_authority_after_snapshot_load(&loaded_rules, &overlays, None)
            .unwrap();
        restored.resolve_type_handles(&loaded_rules);
        assert_eq!(
            restored
                .terrain_objects
                .members_at((2, 2))
                .collect::<Vec<_>>(),
            [known_id]
        );
        assert_eq!(
            restored
                .terrain_objects
                .get(unknown_id)
                .unwrap()
                .native_unique_id(),
            native_id
        );
        restored.uninit_with_context(unknown_id, UninitContext::new(&loaded_rules));
        assert_eq!(
            restored.substrate.raw_cell_occupation.ground_bits(2, 2) & 0x1C,
            0
        );
        assert_eq!(restored.terrain_objects.id_at((2, 2)), Some(known_id));
        restored.process_pending_delete_with(&loaded_rules, &mut Default::default(), 1, true);
        assert!(restored.terrain_objects.get(unknown_id).is_none());
        assert!(restored.terrain_objects.get(known_id).unwrap().is_live());
        assert_eq!(
            crate::sim::native_identity::native_identity_cursor(
                restored.native_unique_ids.as_ref()
            ),
            cursor,
            "retirement refunds no identity"
        );
        let unit = restored
            .spawn_object_with_overlay_registry(
                "MTNK",
                "Americans",
                1,
                2,
                0,
                &loaded_rules,
                &overlays,
            )
            .expect("later ordinary constructor");
        assert_eq!(
            restored.entities().get(unit).unwrap().native_unique_id(),
            cursor.unwrap().wrapping_add(1) as i32
        );
    }

    #[test]
    fn authored_terrain_retains_native_id_projects_zero_occupation_then_clears_resource() {
        use crate::map::overlay::{OverlayEntry, TerrainObject};
        use crate::sim::world::Simulation;

        let ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [TerrainTypes]\n0=TERR0\n\
             [TERR0]\nTemperateOccupationBits=0\nSnowOccupationBits=7\n\
             [OverlayTypes]\n0=ORE\n[ORE]\nTiberium=yes\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("authored Terrain rules");
        let overlays = OverlayTypeRegistry::from_ini(&ini, None);
        let mut sim = Simulation::new();
        *sim.map.resolved_terrain = Some(resolved_grid(4, 4));
        *sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::from_overlay_entries(
            &[OverlayEntry {
                rx: 2,
                ry: 2,
                overlay_id: 0,
                frame: 7,
            }],
            4,
            4,
        ));
        *sim.native_unique_ids = Some(
            crate::sim::native_identity::build_noncampaign_fresh_id_prefix(0, 0, 0, 0, 0, 0, 1, 1)
                .into_cursor(),
        );
        let before = sim
            .native_unique_ids
            .as_ref()
            .expect("native cursor")
            .current_raw();

        let constructed = construct_terrain_objects_with_rules(
            &mut sim,
            &[TerrainObject {
                rx: 2,
                ry: 2,
                name: "TERR0".to_string(),
            }],
            &mut TerrainConstructionRules::Projected(&rules),
            false,
            TerrainConstructionMode::Authored(&overlays),
        )
        .expect("authored Terrain construction");

        assert_eq!(constructed, 1);
        let stable_id = sim.terrain_objects.cell_index()[&(2, 2)];
        assert_eq!(
            sim.terrain_objects.objects()[&stable_id].native_unique_id(),
            Some(before.wrapping_add(1) as i32)
        );
        assert_eq!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(2, 2)
                .unwrap()
                .terrain_object_occupation,
            Some(0),
            "zero remains a present Terrain receiver for native zone classification"
        );
        assert_eq!(
            sim.map.overlay_grid.as_ref().unwrap().cell(2, 2).overlay_id,
            None,
            "same-cell resource clearing occurs after the immediate Terrain Recalc"
        );
    }
}
