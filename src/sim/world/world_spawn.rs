//! Entity spawning for the Simulation.
//!
//! Handles spawning entities from map data (`spawn_from_map`) and from
//! production (`spawn_object`). All entities are stored in EntityStore only.
//!
//! Dependency rules: same as sim/ (depends on rules/, map/; never render/ui/audio/net).

mod authored_health;
mod construction;
mod create_at;
mod wall_unlimbo;
pub(in crate::sim) use construction::TypeProjectionWrite;
pub(crate) use construction::{CrushableFacts, MoverFacts, TypeFacts};

use crate::sim::house_tracking::HouseTracking;
use crate::sim::miner::{Miner, MinerConfig, miner_kind_for_object};
use crate::sim::world::FrameEffects;
use std::collections::BTreeMap;
use std::fmt;

use super::{
    PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, SimSoundEvent, Simulation,
};
use crate::map::entities::{EntityCategory, MapEntity};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::{Ability, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::base_plan::pack_base_plan_cell;
use crate::sim::base_plan_generation::{preflight_recalc, recalc_base_plan};
use crate::sim::bomb::transfer_ivan_bomb;
use crate::sim::building_art::finish_authored_building_enable;
use crate::sim::building_power::set_building_offline;
use crate::sim::building_power::set_building_online;
use crate::sim::building_upgrades::try_install_building_upgrade;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::Health;
use crate::sim::combat::TargetKind;
use crate::sim::combat::veterancy::{has_weapon_ability, rank_from_u16};
use crate::sim::deploy::can_deploy_slash_unload;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::ext_modules::module_claims;
use crate::sim::factory_owners::transfer_factory_country;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::copy_ares_emp_to_undeployed;
use crate::sim::game_entity::{GameEntity, GeneratedTechnoInit, TechnoConstructorInit};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_diplomacy::computer_paranoid;
use crate::sim::house_tracking::begin_phobos_map_objects;
use crate::sim::house_tracking::finish_phobos_map_objects;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::production;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::attach_object_trigger_tag;
use crate::sim::vision::FogState;
use crate::sim::vision::MAX_SIGHT_RANGE;
use crate::sim::vision::RevealViewers;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::PlanningState;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_content::cell_objects;
use crate::sim::world::follow_ups::has_world_follow_ups;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::house_base::move_ground_forces_to_base;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::discover_techno;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::object_entry::aircraft_can_enter_cell;
use crate::sim::world::object_entry::foot_can_enter;
use crate::sim::world::planning::initialize_planning_token;
use crate::sim::world::sim_combat_commit::terrain_cell_level;
use crate::sim::world::sim_frame_upkeep::move_unit_voice;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::spotlight::set_spotlight_behavior;
use crate::sim::world::world_spawn::construction::construct_resolved_runtime_techno;
use crate::sim::world::world_spawn::construction::construct_runtime_techno;
use crate::sim::world::world_spawn::construction::structure_start_facing_applies;
use crate::util::fixed_math::SimFixed;
pub use construction::entity_object_type;
pub(crate) use construction::is_evacuation_civilian;

/// The direction a ruled structure keeps through Unlimbo: its constructor
/// already holds Phobos' `BuildingStartFacing` value in the body facing, so
/// Unlimbo's `0x006F6D9E` AH is that value instead of the placement caller's
/// direction. `None` leaves the caller's direction in place (a stock game, a
/// laser fence and every non-structure).
fn ruled_structure_facing(
    interner: &StringInterner,
    session: &ScenarioSession,
    entities: &EntityStore,
    stable_id: u64,
    rules: &RuleSet,
) -> Option<u8> {
    let entity = entities.get(stable_id)?;
    let obj = entity_object_type(interner, entity, rules)?;
    structure_start_facing_applies(obj, entity.category(), rules)
        .then(|| entity.body_facing_dir(session.binary_frame()))
}

#[derive(Clone, Copy)]
enum MapEntityOwner {
    Registered(InternedId),
    UnregisteredDiagnostic,
}

/// Exact generated-object constructor handoff. The later RMG lifecycle owner
/// supplies this table after replaying all successful and discarded native
/// constructor events on the launch Scenario cursor.
#[derive(Debug, Clone, Default)]
pub struct GeneratedTechnoInitTable {
    entries: BTreeMap<usize, GeneratedTechnoInit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeneratedTechnoInitError {
    TraceOrdinalMismatch {
        expected: usize,
        found: usize,
    },
    DuplicateEntityIndex(usize),
    MissingEntityIndex(usize),
    UnexpectedEntityIndex(usize),
    IdentityMismatch {
        entity_index: usize,
        expected_type: String,
        found_type: String,
        expected_cell: (u16, u16),
        found_cell: (u16, u16),
    },
    UnresolvableEntity {
        entity_index: usize,
        techno_type: String,
        owner: String,
    },
}

impl fmt::Display for GeneratedTechnoInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TraceOrdinalMismatch { expected, found } => write!(
                f,
                "generated construction trace expected ordinal {expected}, found {found}"
            ),
            Self::DuplicateEntityIndex(index) => {
                write!(
                    f,
                    "duplicate generated Techno binding for entity index {index}"
                )
            }
            Self::MissingEntityIndex(index) => {
                write!(
                    f,
                    "missing generated Techno binding for entity index {index}"
                )
            }
            Self::UnexpectedEntityIndex(index) => {
                write!(
                    f,
                    "unexpected generated Techno binding for entity index {index}"
                )
            }
            Self::IdentityMismatch {
                entity_index,
                expected_type,
                found_type,
                expected_cell,
                found_cell,
            } => write!(
                f,
                "generated Techno binding {entity_index} expected {expected_type} at {expected_cell:?}, found {found_type} at {found_cell:?}"
            ),
            Self::UnresolvableEntity {
                entity_index,
                techno_type,
                owner,
            } => write!(
                f,
                "generated Techno {entity_index} cannot resolve type {techno_type} or owner {owner}"
            ),
        }
    }
}

impl std::error::Error for GeneratedTechnoInitError {}

impl GeneratedTechnoInitTable {
    pub(crate) fn try_new(
        entries: impl IntoIterator<Item = GeneratedTechnoInit>,
    ) -> Result<Self, GeneratedTechnoInitError> {
        let mut by_index = BTreeMap::new();
        for entry in entries {
            let index = entry.entity_index;
            if by_index.insert(index, entry).is_some() {
                return Err(GeneratedTechnoInitError::DuplicateEntityIndex(index));
            }
        }
        Ok(Self { entries: by_index })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn entry(&self, entity_index: usize) -> Option<&GeneratedTechnoInit> {
        self.entries.get(&entity_index)
    }

    fn validate<'a>(
        &'a self,
        entities: &[MapEntity],
    ) -> Result<Vec<&'a GeneratedTechnoInit>, GeneratedTechnoInitError> {
        if let Some((&index, _)) = self
            .entries
            .iter()
            .find(|(index, _)| **index >= entities.len())
        {
            return Err(GeneratedTechnoInitError::UnexpectedEntityIndex(index));
        }
        let mut ordered = Vec::with_capacity(entities.len());
        for (entity_index, entity) in entities.iter().enumerate() {
            let init = self
                .entries
                .get(&entity_index)
                .ok_or(GeneratedTechnoInitError::MissingEntityIndex(entity_index))?;
            if !init.techno_type.eq_ignore_ascii_case(&entity.type_id)
                || init.cell != (entity.cell_x, entity.cell_y)
            {
                return Err(GeneratedTechnoInitError::IdentityMismatch {
                    entity_index,
                    expected_type: init.techno_type.clone(),
                    found_type: entity.type_id.clone(),
                    expected_cell: init.cell,
                    found_cell: (entity.cell_x, entity.cell_y),
                });
            }
            ordered.push(init);
        }
        Ok(ordered)
    }
}

impl Simulation {
    /// Build one deliberately lifecycle-free Techno for diagnostic tools.
    ///
    /// This is not a gameplay spawn: it does not reveal the entity, register
    /// occupancy, or update house ownership. It still owns the two native
    /// constructor invariants that apply to every Techno-shaped object:
    /// Simulation allocates the stable identity and consumes one Scenario RNG
    /// draw stored at `TechnoClass +0x3C8` (`0x006F3259`) before the entity
    /// enters its store.
    #[doc(hidden)]
    pub fn insert_synthetic_techno_for_diagnostics(
        &mut self,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
    ) -> u64 {
        insert_synthetic_techno_for_diagnostics(
            &mut self.substrate,
            &mut self.scenario_rng,
            self.session.binary_frame(),
            rx,
            ry,
            z,
            facing,
            owner,
            health,
            type_ref,
            category,
            veterancy,
            vision_range,
            is_voxel,
        )
    }
}

/// Build one deliberately lifecycle-free Techno for diagnostic tools.
///
/// This is not a gameplay spawn: it does not reveal the entity, register
/// occupancy, or update house ownership. It still owns the two native
/// constructor invariants that apply to every Techno-shaped object:
/// Simulation allocates the stable identity and consumes one Scenario RNG
/// draw stored at `TechnoClass +0x3C8` (`0x006F3259`) before the entity
/// enters its store.
#[doc(hidden)]
pub fn insert_synthetic_techno_for_diagnostics(
    substrate: &mut ObjectSubstrate,
    rng: &mut crate::sim::rng::SimRng,
    binary_frame: u32,
    rx: u16,
    ry: u16,
    z: u8,
    facing: u8,
    owner: InternedId,
    health: Health,
    type_ref: InternedId,
    category: EntityCategory,
    veterancy: u16,
    vision_range: u16,
    is_voxel: bool,
) -> u64 {
    let stable_id = substrate.allocate_stable_id();
    let techno_ctor_random_word =
        resolve_techno_constructor_word(&mut *rng, TechnoConstructorInit::FreshScenario, None)
            .expect("fresh Techno constructor initialization cannot fail");
    let entity = GameEntity::new_at_frame_from_constructor_word(
        stable_id,
        // This deliberately lifecycle-free diagnostic is not a native
        // concrete constructor and must not spend the gameplay cursor.
        0,
        rx,
        ry,
        z,
        facing,
        owner,
        health,
        type_ref,
        category,
        veterancy,
        vision_range,
        is_voxel,
        binary_frame,
        techno_ctor_random_word,
    );
    substrate.entities.insert(entity);
    stable_id
}

impl Simulation {
    /// Moves a diagnostic insert from `insert_synthetic_techno_for_diagnostics`
    /// to `coord` for the telemetry demo's stroll. No simulation system moves
    /// these lifecycle-free inserts; an object in the logic vector moves only
    /// through its locomotor, so it is refused (`false`).
    #[doc(hidden)]
    #[cfg(feature = "telemetry")]
    pub fn place_synthetic_for_diagnostics(
        &mut self,
        stable_id: u64,
        coord: crate::sim::components::DriveCoord,
    ) -> bool {
        place_synthetic_for_diagnostics(&mut self.substrate.entities, stable_id, coord)
    }
}

/// Moves a diagnostic insert from `insert_synthetic_techno_for_diagnostics`
/// to `coord` for the telemetry demo's stroll. No simulation system moves
/// these lifecycle-free inserts; an object in the logic vector moves only
/// through its locomotor, so it is refused (`false`).
#[doc(hidden)]
#[cfg(feature = "telemetry")]
pub fn place_synthetic_for_diagnostics(
    entities: &mut EntityStore,
    stable_id: u64,
    coord: crate::sim::components::DriveCoord,
) -> bool {
    let Some(entity) = entities.get_mut(stable_id) else {
        return false;
    };
    if entity.seldom.in_logic_vector.is_member() {
        return false;
    }
    entity.position.put_location(coord);
    true
}

fn resolve_techno_constructor_word(
    rng: &mut crate::sim::rng::SimRng,
    init: TechnoConstructorInit,
    expected_generated_identity: Option<(usize, &str, (u16, u16))>,
) -> Result<u16, GeneratedTechnoInitError> {
    match init {
        TechnoConstructorInit::FreshScenario => Ok((rng.next_u32() & 0xFFFF) as u16),
        TechnoConstructorInit::PreconsumedGenerated(generated) => {
            let Some((entity_index, techno_type, cell)) = expected_generated_identity else {
                return Err(GeneratedTechnoInitError::UnexpectedEntityIndex(
                    generated.entity_index,
                ));
            };
            if generated.entity_index != entity_index
                || !generated.techno_type.eq_ignore_ascii_case(techno_type)
                || generated.cell != cell
            {
                return Err(GeneratedTechnoInitError::IdentityMismatch {
                    entity_index,
                    expected_type: generated.techno_type,
                    found_type: techno_type.to_string(),
                    expected_cell: generated.cell,
                    found_cell: cell,
                });
            }
            Ok(generated.techno_ctor_random_word)
        }
    }
}

impl Simulation {
    /// Spawn entities from parsed map placements into EntityStore.
    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_from_map(&mut self, entities: &[MapEntity], rules: Option<&RuleSet>) -> u32 {
        self.spawn_from_map_with_resolved(entities, rules, None)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_from_map_with_resolved(
        &mut self,
        entities: &[MapEntity],
        rules: Option<&RuleSet>,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
    ) -> u32 {
        self.spawn_from_map_with_resolved_and_overlay_registry(
            entities,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            resolved_terrain,
            None,
        )
    }

    pub(crate) fn spawn_from_map_with_resolved_and_overlay_registry(
        &mut self,
        entities: &[MapEntity],
        rules: &RuleSet,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> u32 {
        self.spawn_from_map_with_constructor_inits(
            entities,
            rules,
            resolved_terrain,
            overlay_registry,
            None,
        )
        .expect("fresh fixed-map Techno constructor initialization cannot fail")
    }

    /// Project generated-map Technos using constructor words already consumed
    /// by the launch-time generation cursor. The whole identity table is
    /// validated before the first entity mutates the simulation.
    pub(crate) fn spawn_generated_from_map_with_resolved(
        &mut self,
        entities: &[MapEntity],
        rules: &RuleSet,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        constructor_inits: &GeneratedTechnoInitTable,
    ) -> Result<u32, GeneratedTechnoInitError> {
        self.spawn_from_map_with_constructor_inits(
            entities,
            rules,
            resolved_terrain,
            Some(rules.overlay_registry()),
            Some(constructor_inits),
        )
    }

    fn spawn_from_map_with_constructor_inits(
        &mut self,
        entities: &[MapEntity],
        rules: &RuleSet,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        constructor_inits: Option<&GeneratedTechnoInitTable>,
    ) -> Result<u32, GeneratedTechnoInitError> {
        let generated_inits = constructor_inits
            .map(|table| table.validate(entities))
            .transpose()?;
        // Generated rows already contain internal House keys. Diagnostic
        // substrates without scenario House names retain their existing key
        // projection. Fresh admitted scenarios instead resolve the original
        // narrow name.
        let authored_names = generated_inits.is_none()
            && self
                .houses
                .values()
                .any(|house| house.native_scenario_name().is_some());

        if generated_inits.is_some() {
            for (entity_index, entity) in entities.iter().enumerate() {
                if map_entity_owner_before_constructor(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    entity,
                    rules,
                    true,
                    authored_names,
                )
                .is_none()
                {
                    return Err(GeneratedTechnoInitError::UnresolvableEntity {
                        entity_index,
                        techno_type: entity.type_id.clone(),
                        owner: entity.owner.clone(),
                    });
                }
            }
        }

        // ReadScenario684685 / FullInit686B4F retain nonzero A8E7AC
        // through the authored readers (Unit743270 called at687AA7).
        // PostMapInit68691C clears that context for starting-unit callbacks,
        // which use the separate runtime spawn path. This projection retains
        // the same admission context through all constructor/Unlimbo callbacks.
        begin_phobos_map_objects(
            &mut self.substrate.phobos_limbo_control,
            &mut self.houses,
            rules.phobos(),
        );
        let bracket = self.object_placement_scope.open();
        let result = 'placement: {
            let mut count: u32 = 0;
            let mut follows = Vec::new();
            let mut unit_reader_finished = false;
            // ReadScenarioBuildings sets its three upgrade slots to -1 once,
            // before the loop (`0x0044F838..0x0044F846`): a line that stops
            // short of a token keeps the slot the previous admitted line wrote.
            // Residual: native also writes them for a line whose Unlimbo then
            // fails off-map; the map reader drops a negative cell line first,
            // so its tokens never reach these slots (custom maps only).
            let mut upgrade_slots: [Option<String>; 3] = Default::default();

            for (entity_index, map_ent) in entities.iter().enumerate() {
                // Full_Init687AA7 completes UnitReadINI743664 before entering
                // Aircraft41B110. Generated rows preconsume construction and
                // do not run this authored Unit reader a second time.
                if generated_inits.is_none()
                    && !unit_reader_finished
                    && map_ent.category != EntityCategory::Unit
                {
                    link_authored_unit_followers(&mut self.substrate.entities, &follows);
                    unit_reader_finished = true;
                }
                let Some(owner) = map_entity_owner_before_constructor(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    map_ent,
                    rules,
                    generated_inits.is_some(),
                    authored_names,
                ) else {
                    log::warn!(
                        "Skipping map Techno {} owned by {} before constructor resolution",
                        map_ent.type_id,
                        map_ent.owner
                    );
                    continue;
                };
                // Each present token goes through BuildingTypeClass's
                // FindIndexByName (`0x0045E7B0`) into its slot after the House
                // and Type admission and before the constructor
                // (`0x0044FA82..0x0044FAAB`); an unknown name or `None` is -1.
                if map_ent.category == EntityCategory::Structure {
                    for (slot, token) in upgrade_slots
                        .iter_mut()
                        .zip(&map_ent.structure_columns.upgrade_tokens)
                    {
                        let Some(token) = token.as_deref() else {
                            continue;
                        };
                        *slot = rules
                            .object(token)
                            .is_some_and(|object| object.category == ObjectCategory::Building)
                            .then(|| token.to_owned());
                    }
                }
                // Unit ReadUnits7434F3 writes OnBridge from HIGH itself; its
                // 7434FB..743510 supplies Map578080 ground plus B1D0AC in stock.
                // Use the live span elevation for a corrected Cell. HIGH still
                // admits the reader-owned pose independently of bridge flags.
                let unit_high = map_ent.category == EntityCategory::Unit && map_ent.high;
                let authored_terrain = resolved_terrain.or(self.map.resolved_terrain.as_ref());
                let corrected_deck = if map_ent.high
                    && matches!(
                        map_ent.category,
                        EntityCategory::Unit | EntityCategory::Infantry
                    ) {
                    authored_terrain.and_then(|terrain| {
                        terrain.corrected_high_bridge_deck_level((map_ent.cell_x, map_ent.cell_y))
                    })
                } else {
                    None
                };
                let bridge_spawn = if unit_high {
                    Some(corrected_deck.map_or_else(
                        || {
                            authored_terrain
                                .and_then(|terrain| terrain.cell(map_ent.cell_x, map_ent.cell_y))
                                .map_or(0, |cell| cell.level)
                                .wrapping_add(4)
                        },
                        |deck| deck as u8,
                    ))
                } else if map_ent.high {
                    let bridge_terrain = if corrected_deck.is_some() {
                        authored_terrain
                    } else {
                        resolved_terrain
                    };
                    bridge_terrain
                        .and_then(|terrain| terrain.cell(map_ent.cell_x, map_ent.cell_y))
                        .filter(|cell| cell.bridge_walkable)
                        .map(|cell| {
                            corrected_deck.map_or(cell.bridge_deck_level, |deck| deck as u8)
                        })
                } else {
                    None
                };
                if map_ent.high && bridge_spawn.is_none() {
                    log::warn!(
                        "Map entity {} at ({},{}) requested HIGH spawn but no bridge deck was resolved; falling back to ground",
                        map_ent.type_id,
                        map_ent.cell_x,
                        map_ent.cell_y
                    );
                }
                let z: u8 = bridge_spawn.unwrap_or_else(|| {
                    resolved_terrain
                        .or(self.map.resolved_terrain.as_ref())
                        .and_then(|terrain| terrain.cell(map_ent.cell_x, map_ent.cell_y))
                        .map_or(0, |cell| cell.level)
                });

                // Typed production admission has already resolved the class type.
                let strength =
                    authored_health::map_object_type(map_ent.category, &map_ent.type_id, rules)
                        .expect("resolved map type")
                        .strength;
                let health = Health::new(strength);

                let uses_voxel_default: bool = match map_ent.category {
                    EntityCategory::Unit | EntityCategory::Aircraft => true,
                    EntityCategory::Infantry | EntityCategory::Structure => false,
                };
                let uses_voxel: bool = {
                    authored_health::map_object_type(map_ent.category, &map_ent.type_id, rules).map(
                        |object| GameEntity::object_uses_voxel(&map_ent.type_id, object, rules),
                    )
                }
                .unwrap_or(uses_voxel_default);

                let sight_range =
                    authored_health::map_object_type(map_ent.category, &map_ent.type_id, rules)
                        .map(|obj| (obj.sight.max(0) as u16).min(MAX_SIGHT_RANGE))
                        .unwrap_or_else(|| {
                            Self::default_vision_range_for_category(map_ent.category)
                        });

                let stable_id = self.substrate.allocate_stable_id();
                let owner_id = match owner {
                    MapEntityOwner::Registered(owner) => owner,
                    MapEntityOwner::UnregisteredDiagnostic => self.interner.intern(&map_ent.owner),
                };
                let type_id = self.interner.intern(&map_ent.type_id);
                let constructor_init = generated_inits.as_ref().map_or(
                    TechnoConstructorInit::FreshScenario,
                    |inits| {
                        TechnoConstructorInit::PreconsumedGenerated((*inits[entity_index]).clone())
                    },
                );
                let techno_ctor_random_word = match resolve_techno_constructor_word(
                    &mut self.scenario_rng,
                    constructor_init,
                    generated_inits.as_ref().map(|_| {
                        (
                            entity_index,
                            map_ent.type_id.as_str(),
                            (map_ent.cell_x, map_ent.cell_y),
                        )
                    }),
                ) {
                    Ok(word) => word,
                    Err(error) => break 'placement Err(error),
                };
                // Concrete constructors assign after the base Techno Scenario word
                // and before Unlimbo. Generated rows already spent both effects at
                // their original construction point; projection must not repeat it.
                let native_unique_id = generated_inits.as_ref().map_or_else(
                    || next_native_runtime_id(&mut self.native_unique_ids),
                    |inits| inits[entity_index].native_unique_id,
                );

                // Build the GameEntity with all required fields.
                let mut ge = GameEntity::new_at_frame_from_constructor_word(
                    stable_id,
                    native_unique_id,
                    map_ent.cell_x,
                    map_ent.cell_y,
                    z,
                    map_ent.facing,
                    owner_id,
                    health,
                    type_id,
                    map_ent.category,
                    0,
                    sight_range,
                    uses_voxel,
                    self.session.binary_frame(),
                    techno_ctor_random_word,
                );
                if map_ent.category == EntityCategory::Unit {
                    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&ge.position);
                    let mut requested = crate::sim::components::DriveCoord { x, y, z: 0 };
                    if unit_high {
                        requested.z = i32::from(z as i8)
                            .wrapping_mul(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS);
                        if let Some(terrain) =
                            resolved_terrain.or(self.map.resolved_terrain.as_ref())
                        {
                            match crate::sim::movement::ground_pose::query_surface_z(
                                &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
                                requested,
                                true,
                            ) {
                                Ok(surface) => requested.z = surface,
                                // Unsupported slope identities retain the prior
                                // coarse adapter; no native height claim for them.
                                Err(cause) => log::warn!("authored Unit HIGH height: {cause}"),
                            }
                        }
                    }
                    // LOW supplies Z0 (743408..743431); ObjectType747EB0 then
                    // clamps it to ground. Retain the legacy level projection
                    // separately from this exact caller coordinate.
                    ge.position.put_location(requested);
                }
                ge.seldom
                    .base_defense_response
                    .author_recruitable(map_ent.recruitable_a, map_ent.recruitable_b);
                // gamemd.exe Unit7434CA/Aircraft41B33D/Infantry51FD89, before Unlimbo.
                ge.assign_object_group(map_ent.group);
                // UnitReadINI74351B..743575 appends before Unlimbo. A failed
                // placement deletes its Unit but retains this vector entry,
                // shifting later Unit-array pairings in the final pass.
                if generated_inits.is_none()
                    && map_ent.category == EntityCategory::Unit
                    && let Some(index) = map_ent.follows
                {
                    follows.push(index);
                }

                Self::install_techno_components(
                    &mut self.interner,
                    &self.session,
                    &self.houses,
                    &mut ge,
                    authored_health::map_object_type(map_ent.category, &map_ent.type_id, rules),
                    rules,
                    construction::ComponentOrigin::Authored {
                        sub_cell: map_ent.sub_cell,
                        bridge_deck: bridge_spawn,
                    },
                );
                if map_ent.category == EntityCategory::Infantry
                    && bridge_spawn.is_some()
                    && corrected_deck.is_some()
                    && let Some(terrain) = resolved_terrain.or(self.map.resolved_terrain.as_ref())
                {
                    // Infantry51E018 compares the incoming raw Z with ground.
                    // Present the deck Z so that placement retains the authored spot.
                    let point =
                        crate::sim::movement::ground_pose::position_world_coord(&ge.position);
                    match crate::sim::movement::ground_pose::query_surface_z(
                        &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
                        point,
                        true,
                    ) {
                        Ok(surface) => ge.position.put_z(surface),
                        Err(cause) => log::warn!("authored Infantry HIGH height: {cause}"),
                    }
                }
                // The line's AI Sellable and AI Repairable, written after the
                // constructor and before the Unlimbo (`BuildingClass::ReadFromINI`
                // `0x0044FB5B`, `0x0044FB70`).
                if map_ent.category == EntityCategory::Structure {
                    ge.seldom.ai_sell_repair.read_map_line(
                        map_ent.structure_ai_sellable,
                        map_ent.structure_ai_repairable,
                    );
                }
                // The map readers apply optional signed percentages after the
                // class constructor (including Init_Managers) and before Unlimbo:
                // Unit7434A9 ->7435D0, Infantry51FD68 ->51FE52,
                // Aircraft41B31C ->41B39B. A missing token preserves whatever
                // the shared constructor installed; explicit zero resets it.
                // Executed setter controls: input_oracle/selection_navigation.
                if let Some(percent) = map_ent.veterancy {
                    ge.veterancy.set_from_percent(percent);
                }
                // Authored ReadFromINI resolves/births the Tag after the
                // concrete constructor and before class Unlimbo. Shared
                // Object5F5B50 attachment state belongs to TriggerRuntime.
                attach_object_trigger_tag(
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.trigger_runtime,
                    ge.stable_id(),
                    map_ent.trigger_tag.as_deref(),
                );
                let (stable_id, outcome) =
                    self.unlimbo_authored_techno(ge, map_ent.health, rules, overlay_registry);
                // What its Unlimbo's sight left for the world lands with it,
                // before the next line's reader, as gamemd runs it inside.
                if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups)
                {
                    self.apply_world_follow_ups(rules, &mut FrameEffects::default());
                }
                if !matches!(
                    outcome,
                    RevealOutcome::Revealed { .. } | RevealOutcome::Consumed
                ) {
                    self.discard_constructed_limbo(stable_id, rules, &mut FrameEffects::default());
                    continue;
                }
                if matches!(outcome, RevealOutcome::Revealed { .. }) {
                    Self::initialize_cloak_after_unlimbo(
                        &self.interner,
                        &self.session,
                        &mut self.substrate,
                        stable_id,
                        rules,
                    );
                    // ReadScenarioBuildings (0x0044F820) makes no sensor call:
                    // a map building stamps only if the first opening its
                    // Unlimbo already ran (0x00440D61 / 0x00440E76) passed
                    // Is_Operational.
                }
                commit_map_placement_mission(
                    &mut self.substrate,
                    &self.interner,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    stable_id,
                    map_ent.mission,
                    rules,
                );
                // ReadINI44FC1B..44FD23: the factory callback is inside
                // an admitted transition, not unconditional after Unlimbo.
                if map_ent.category == EntityCategory::Structure {
                    // `0x0044FC07..0x0044FC16`: field 11 goes to the light
                    // Unlimbo gave a HasSpotlight building, through
                    // BuildingLightClass::SetBehaviour (`0x00436BE0`).
                    if let Some(light) = self
                        .substrate
                        .entities
                        .get(stable_id)
                        .and_then(|entity| entity.building.building_light.light())
                    {
                        set_spotlight_behavior(
                            &self.substrate.occupancy,
                            &self.substrate.entities,
                            &mut self.substrate.spotlights,
                            &self.interner,
                            &self.house_alliances,
                            self.map.resolved_terrain.as_ref(),
                            &self.map.shared_cell_dummy,
                            light,
                            map_ent.structure_columns.light_behaviour,
                        );
                    }
                    if map_ent.structure_online {
                        if set_building_online(
                            &mut self.substrate,
                            &self.interner,
                            &self.session,
                            &mut self.fog,
                            &self.house_alliances,
                            &mut self.lifecycle_outputs,
                            &mut self.lighting_sources,
                            &mut self.houses,
                            &self.map,
                            &mut self.power_states,
                            stable_id,
                            rules,
                        ) {
                            self.apply_call_follow_ups(rules, &mut FrameEffects::default());
                        }
                    } else {
                        if set_building_offline(
                            &mut self.substrate,
                            &self.interner,
                            &self.session,
                            &mut self.fog,
                            &self.house_alliances,
                            &mut self.lifecycle_outputs,
                            &mut self.lighting_sources,
                            &mut self.houses,
                            &self.map,
                            &mut self.power_states,
                            stable_id,
                            rules,
                        ) {
                            self.apply_call_follow_ups(rules, &mut FrameEffects::default());
                        }
                        if map_ent.structure_columns.derelict
                            && let Some(building) = self.substrate.entities.get_mut(stable_id)
                        {
                            building.building.building_online.mark_derelict_if_offline();
                        }
                    }
                }
                finish_authored_building_enable(
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &mut self.lighting_sources,
                    &self.houses,
                    &self.map,
                    &self.power_states,
                    stable_id,
                    rules,
                );
                self.apply_call_follow_ups(rules, &mut FrameEffects::default());
                count += 1;

                if map_ent.category == EntityCategory::Structure {
                    // ReadBuildings44FC31 retains the row's resolved House for
                    // upgrade constructors (`owner_id`) even if a shared
                    // callback changed the parent owner. The raw authored
                    // name is not a key.
                    // `0x0044FD50..0x0044FDC3` walks `count` slots from the
                    // first and skips -1. A count above three reads past
                    // native's slot array into its coordinate locals; Rust
                    // stops at three.
                    let declared = usize::try_from(map_ent.structure_columns.upgrade_count)
                        .unwrap_or(0)
                        .min(3);
                    for upgrade_type in &upgrade_slots[..declared] {
                        let Some(upgrade_type) = upgrade_type.as_deref() else {
                            continue;
                        };
                        if self
                            .spawn_authored_building_upgrade(
                                upgrade_type,
                                owner_id,
                                map_ent.cell_x,
                                map_ent.cell_y,
                                z,
                                map_ent.facing,
                                rules,
                            )
                            .is_some()
                        {
                            count += 1;
                        }
                        if has_world_follow_ups(
                            &self.substrate.anims,
                            &self.substrate.discovery_follow_ups,
                        ) {
                            self.apply_world_follow_ups(rules, &mut FrameEffects::default());
                        }
                    }
                }
            }

            if generated_inits.is_none() && !unit_reader_finished {
                link_authored_unit_followers(&mut self.substrate.entities, &follows);
            }
            log::info!("Spawned {} entities", count);
            Ok(count)
        };
        self.object_placement_scope.close(bracket);
        finish_phobos_map_objects(
            &self.substrate.entities,
            &mut self.substrate.phobos_limbo_control,
            &mut self.houses,
            rules.phobos(),
        );
        result
    }
}

/// UnitClass::ReadINI743664..7436AA (original gamemd instructions): pair
/// initialized operands with the surviving Unit array, not with map keys
/// or successful rows. There are no callbacks inside this post-read pass.
fn link_authored_unit_followers(entities: &mut EntityStore, follows: &[i32]) {
    let units: Vec<_> = entities.unit_registry_ids().collect();
    for (&id, &index) in units.iter().zip(follows) {
        let peer = usize::try_from(index)
            .ok()
            .and_then(|index| units.get(index))
            .copied();
        entities.get_mut(id).unwrap().set_unit_follower(peer);
        if let Some(peer) = peer {
            entities.get_mut(peer).unwrap().set_is_unit_follower(true);
        }
    }
    if follows.len() < units.len() {
        // Native indexes uninitialized backing memory for a short line;
        // keep the unmatched constructor state and report that boundary.
        log::warn!(
            "UnitReadINI743664 has {} Units but only {} initialized FOLLOWS operands; unmatched native reads are unsupported",
            units.len(),
            follows.len()
        );
    }
}

fn map_entity_owner_before_constructor(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    map_ent: &MapEntity,
    rules: &RuleSet,
    require_owner: bool,
    authored_names: bool,
) -> Option<MapEntityOwner> {
    let owner = if authored_names {
        // FromName50C170 is shared by all four original object readers.
        // Only BuildingReadINI44F8CB..44F8DB compares the current House
        // in nonzero modes, before resolving Type or entering its ctor.
        // Native controls: input_oracle/campaign_house_names.
        // VERA network adaptation: PlayerPtr differs per client, so a map
        // owner naming a human ("<human player>" in LAN, a WOL handle)
        // dropped the structure on that human's peer alone. A network game
        // keeps it on every peer, answering as if there were no local
        // player, as HasOccurred53 does. No retail map gives a human one.
        let owner = Simulation::scenario_house_named(houses, &map_ent.owner)?;
        if map_ent.category == EntityCategory::Structure
            && session
                .rule_policy()
                .skips_local_player_authored_buildings()
            && !session.execution_topology().is_lockstep()
            && session.current_house() == Some(owner)
        {
            return None;
        }
        MapEntityOwner::Registered(owner)
    } else if let Some(house) =
        crate::sim::house_state::house_state_for_owner(houses, &map_ent.owner, interner)
    {
        MapEntityOwner::Registered(house.name())
    } else if !require_owner && houses.is_empty() {
        MapEntityOwner::UnregisteredDiagnostic
    } else {
        return None;
    };
    if authored_health::map_object_type(map_ent.category, &map_ent.type_id, rules).is_none() {
        return None;
    }
    Some(owner)
}

/// Building4408C8..4408DF asks Map4AA290/Cell47C5A0 with point(0,0),
/// then requires RTTI Building. GameActive admits the first Aircraft
/// before FindNearest; authored map loading precedes that startup flag.
/// Terrain fallback cannot supply the required Building result.
pub(crate) fn building_upgrade_host_at(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    cell: (u16, u16),
    game_active: bool,
) -> Option<u64> {
    use crate::sim::movement::locomotor::MovementLayer;
    if game_active
        && cell_objects(occupancy, terrain_objects, cell, MovementLayer::Ground).any(|member| {
            matches!(member, crate::sim::occupancy::CellObjectMember::Entity(id)
                if entities.get(id)
                    .is_some_and(|entity| entity.category() == EntityCategory::Aircraft))
        })
    {
        return None;
    }
    nearest_cell_object(occupancy, entities, cell, MovementLayer::Ground, None).filter(|&id| {
        entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
    })
}

/// Building440871..4408DF, Unlimbo's upgrade arm up to its install:
/// `None` when `temporary` is no upgrade Building, otherwise the host
/// Building at its cell, if any. The caller installs it there
/// ([`try_install_building_upgrade`]) and returns before
/// Techno/Object Unlimbo either way (440A2F): neither normal Cell
/// clear-to-build nor Mark may run for an admitted upgrade. Production and
/// authored constructors share the same installation owner.
fn constructed_upgrade_host(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    temporary: u64,
    position: RevealPosition,
    rules: &RuleSet,
    game_active: bool,
) -> Option<Option<u64>> {
    let entity = entities.get(temporary)?;
    if entity.category() != EntityCategory::Structure
        || entity_object_type(interner, entity, rules)?
            .building_upgrade()
            .host()
            .is_none()
    {
        return None;
    }
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&position);
    // Building4405A5 always asks its class receiver. The ordinary upgrade
    // arm does not use that answer to reject, but the lookup must retain
    // its native shared-cell query order before4408C8 selects the host.
    if let Some(terrain) = map.resolved_terrain.as_ref() {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let _ = super::object_entry::classify_object(
            playfield_bounds,
            object_placement_scope.depth(),
            occupancy,
            raw_occupation,
            entities,
            slave_managers,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            ares_firestorm,
            rules,
            crate::sim::occupancy::CellObjectMember::Entity(temporary),
            cells.lookup_world(x, y),
            crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
        );
    }
    Some(
        Simulation::map_coord_cell(&map.resolved_terrain, x, y).and_then(|cell| {
            building_upgrade_host_at(occupancy, entities, terrain_objects, cell, game_active)
        }),
    )
}

impl Simulation {
    fn spawn_authored_building_upgrade(
        &mut self,
        type_id: &str,
        owner: InternedId,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        let stable_id = construct_object_limbo_at_height(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.houses,
            &mut self.planning,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )?;
        // ReadBuildings44FD93..44FDB9 passes the host pose to the usual
        // Building Unlimbo, without assigning a forced slot/level. Successful
        // upgrades are consumed before the common Techno/Object Reveal.
        let position = RevealPosition::new(
            rx,
            ry,
            z,
            None,
            SimFixed::from_num(128),
            SimFixed::from_num(128),
        );
        let (_, outcome) = self.unlimbo_constructed_parent(
            stable_id,
            position,
            rules,
            Some(rules.overlay_registry()),
            true,
            &mut FrameEffects::default(),
        );
        if !matches!(
            outcome,
            RevealOutcome::Revealed { .. } | RevealOutcome::Consumed
        ) {
            self.discard_constructed_limbo(stable_id, rules, &mut FrameEffects::default());
            return None;
        }
        Some(stable_id)
    }
}

/// The `MISSION=` column of a map placement, right after the reader's
/// successful Unlimbo. `UnitClass::Read_INI` queues it (`Queue_Mission(m,
/// 0)`, vt+0x1E8, `0x0074361B..0x00743623`) and commences only when
/// Ready_To_Commence (vt+0x200) answers yes (`0x0074362D..0x0074363B`);
/// `InfantryClass::Read_INI` (`0x0051FEA6..0x0051FEB0`) and
/// `AircraftClass::Read_INI` (`0x0041B3EE..0x0041B3F8`, through the
/// Aircraft Queue filter `0x0041BA90`) queue and commence without asking.
/// Harvesters take the same path, so an authored Sleep miner sleeps. An
/// unrecognised name (`-1`), or the mission Unlimbo already made current,
/// queues nothing, and Commence then promotes only what Unlimbo left
/// queued.
///
/// A building's `[Structures]` line has no mission column. Its existing
/// discovery/GrandOpening and UpdateAnimation owners alone set readiness;
/// the reader must not ready a campaign turret hidden in the shroud.
fn commit_map_placement_mission(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    stable_id: u64,
    authored: Option<crate::sim::mission::MissionType>,
    rules: &RuleSet,
) {
    let Some(category) = substrate.entities.get(stable_id).map(GameEntity::category) else {
        return;
    };
    if category == EntityCategory::Structure {
        return;
    }
    let now = binary_frame;
    let requested = authored.map_or(
        crate::sim::mission::MissionId::NONE,
        crate::sim::mission::MissionId::from_known,
    );
    let readiness = crate::sim::mission::authority::LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.miners,
        interner,
        houses,
        terrain,
        binary_frame,
        stable_id,
        requested,
        0,
        now,
        &readiness,
    );
    if category == EntityCategory::Unit
        && !mission_ready_to_commence(
            &substrate.occupancy,
            &substrate.entities,
            &substrate.miners,
            interner,
            houses,
            terrain,
            binary_frame,
            stable_id,
            rules,
        )
    {
        return;
    }
    let _ = substrate.mission_commence_exact(stable_id, now);
}

impl Simulation {
    /// Tests' entry to [`building_enter_idle_mode`] on the world's owners.
    #[cfg(test)]
    pub(crate) fn building_enter_idle_mode(
        &mut self,
        stable_id: u64,
        initial: bool,
        rules: &RuleSet,
    ) -> bool {
        building_enter_idle_mode(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            self.object_placement_scope.depth(),
            self.buildup_bypass,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            stable_id,
            initial,
            rules,
        )
    }
}

/// `BuildingClass::Enter_Idle_Mode @ 0x0044D6A0` (vt+0x484), shared by
/// every Unlimbo (`TechnoClass::Unlimbo`'s `(1, 1)` at `0x006F6E2A`) and,
/// with `(0, 1)`, owner change (`0x00701849`), factory Unload
/// (`0x0044E25A`) and Gate Open (`0x0044E70C`). An initial call outside
/// the placement scope `0xA8E7AC` and the build-up bypass `0xA8ED6B`
/// begins the Construction body (Begin_Mode(0), `0x00447780`) and queues
/// Construction (`0x0044D6BD..0x0044D6D0`); any other begins the Idle
/// body and queues Guard (`0x0044D6DC..0x0044D6F1`). Neither commences,
/// and native returns false on both arms. Native execution:
/// `tools/spatial_oracle/building_guard_attack.json` (`unlimbo` rows).
pub fn building_enter_idle_mode(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    object_placement_scope_depth: u32,
    buildup_bypass: bool,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    stable_id: u64,
    initial: bool,
    rules: &RuleSet,
) -> bool {
    use crate::sim::building_construction::BuildingBodyMode;
    use crate::sim::mission::MissionType;
    let (body, mission) = if initial
        && !object_placement_scope_active(object_placement_scope_depth)
        && !buildup_bypass
    {
        (BuildingBodyMode::Construction, MissionType::Construction)
    } else {
        (BuildingBodyMode::Idle, MissionType::Guard)
    };
    let now = binary_frame;
    entities.begin_building_body(stable_id, body, now as i32);
    let mission = crate::sim::mission::MissionId::from_known(mission);
    let _ = mission_queue_exact(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        stable_id,
        mission,
        0,
        now,
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    );
    false
}

impl Simulation {
    /// Spawn one object instance, standing finished (tests, tools, debug
    /// spawns).
    /// Returns the stable_id on success.
    pub fn spawn_object<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        let z: u8 = terrain_cell_level(self.map.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
        self.spawn_object_at_height(type_id, owner, rx, ry, facing, z, rules)
    }

    /// Spawn a finished object on the current map, using these rules' overlay
    /// types for class placement and the building's GrandOpening.
    pub fn spawn_object_with_map_overlays<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        let z = terrain_cell_level(self.map.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
        self.spawn_object_at_height_with_overlay_context(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            Some(rules.overlay_registry()),
        )
    }

    /// Place a fixture using its independently supplied overlay-type table.
    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_object_with_overlay_registry<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        rules: &RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) -> Option<u64> {
        let z = terrain_cell_level(self.map.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
        self.spawn_object_at_height_with_overlay_registry(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            overlay_registry,
        )
    }

    pub fn spawn_object_at_height<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        self.spawn_object_at_height_with_overlay_context(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            Some(rules.overlay_registry()),
        )
    }

    pub(crate) fn spawn_object_at_height_with_overlay_context<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Option<u64> {
        let type_id = type_id.into();
        let object = self.interner.key_object_type(type_id, rules)?;
        let owner = self.interner.intern_key(owner.into());
        let type_id = self.interner.intern_key(type_id);
        self.spawn_resolved_object_at_height(
            object,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            overlay_registry,
        )
    }

    /// Place a fixture at an explicit height using its own overlay-type table.
    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_object_at_height_with_overlay_registry<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) -> Option<u64> {
        self.spawn_object_at_height_with_overlay_context(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            Some(overlay_registry),
        )
    }

    /// Place the selected class's object, even when another class shares its ID.
    pub(crate) fn spawn_resolved_object_at_height(
        &mut self,
        object: &ObjectType,
        type_id: InternedId,
        owner: InternedId,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Option<u64> {
        let ge = construct_resolved_runtime_techno(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            self.object_placement_scope.depth(),
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &self.houses,
            object,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            TechnoConstructorInit::FreshScenario,
        )
        .expect("fresh Techno constructor initialization cannot fail")?;
        // This explicit adapter stands finished; authored map placement
        // uses only native discovery and animation readiness.
        let (stable_id, outcome) = self.with_buildup_bypass(|sim| {
            let (stable_id, outcome) = sim.unlimbo_after_constructor_managers(
                ge,
                rules,
                overlay_registry,
                &mut FrameEffects::default(),
            );
            // What the Unlimbo's sight left for the world lands with it: this
            // adapter's callers place objects between frames.
            if has_world_follow_ups(&sim.substrate.anims, &sim.substrate.discovery_follow_ups) {
                sim.apply_world_follow_ups(rules, &mut FrameEffects::default());
            }
            if matches!(outcome, RevealOutcome::Revealed { .. }) {
                // This tests/tools/debug adapter explicitly promises a finished
                // building, independently of native authored-map discovery.
                if sim.substrate.entities.get(stable_id).is_some_and(|entity| {
                    entity.category() == EntityCategory::Structure
                        && !entity.building_up()
                        && sim.houses.get(&entity.owner()).is_some_and(|house| {
                            house.is_controlled_by_human(sim.session.rule_policy())
                        })
                }) {
                    sim.grand_opening(
                        stable_id,
                        false,
                        false,
                        rules,
                        overlay_registry,
                        &mut FrameEffects::default(),
                    );
                }
            }
            (stable_id, outcome)
        });
        if outcome == RevealOutcome::Consumed {
            return Some(stable_id);
        }
        if !matches!(outcome, RevealOutcome::Revealed { .. }) {
            // This convenience path owns its transient constructor result.
            // Held production objects use the separate limbo/retry boundary.
            self.discard_constructed_limbo(stable_id, rules, &mut FrameEffects::default());
            return None;
        }
        Self::initialize_cloak_after_unlimbo(
            &self.interner,
            &self.session,
            &mut self.substrate,
            stable_id,
            rules,
        );
        self.substrate.ready_finished_spawn_adapter(stable_id);
        Some(stable_id)
    }

    /// Create an object in limbo: stored in EntityStore and tracked by its
    /// house (Add_Tracking), but not registered in map occupancy. Used by
    /// paradrop cargo loading, where gamemd creates passengers directly into
    /// CargoClass without Unlimbo.
    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_object_limbo_at_height<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        spawn_object_limbo_at_height(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.houses,
            &mut self.planning,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
        )
    }
}

/// Create an object in limbo: stored in EntityStore and tracked by its
/// house (Add_Tracking), but not registered in map occupancy. Used by
/// paradrop cargo loading, where gamemd creates passengers directly into
/// CargoClass without Unlimbo.
#[cfg(any(test, feature = "test-support"))]
pub fn spawn_object_limbo_at_height<'k>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &mut Houses,
    planning: &mut PlanningState,
    type_id: impl Into<InternKey<'k>>,
    owner: impl Into<InternKey<'k>>,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
    rules: &RuleSet,
) -> Option<u64> {
    spawn_object_limbo_at_height_with_init(
        substrate,
        interner,
        session,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        houses,
        planning,
        type_id,
        owner,
        rx,
        ry,
        facing,
        z,
        rules,
        TechnoConstructorInit::FreshScenario,
        &mut FrameEffects::default(),
    )
    .expect("fresh Techno constructor initialization cannot fail")
}

fn spawn_object_limbo_at_height_with_init<'k>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &mut Houses,
    planning: &mut PlanningState,
    type_id: impl Into<InternKey<'k>>,
    owner: impl Into<InternKey<'k>>,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
    rules: &RuleSet,
    init: TechnoConstructorInit,
    frame_effects: &mut FrameEffects<'_>,
) -> Result<Option<u64>, GeneratedTechnoInitError> {
    let type_id = type_id.into();
    let Some(obj) = interner.key_object_type(type_id, rules) else {
        return Ok(None);
    };
    let owner = interner.intern_key(owner.into());
    let type_id = interner.intern_key(type_id);
    spawn_resolved_object_limbo_at_height_with_init(
        substrate,
        interner,
        session,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        houses,
        planning,
        obj,
        type_id,
        owner,
        rx,
        ry,
        facing,
        z,
        rules,
        init,
        frame_effects,
    )
}

fn spawn_resolved_object_limbo_at_height_with_init(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &mut Houses,
    planning: &mut PlanningState,
    obj: &ObjectType,
    type_id: InternedId,
    owner: InternedId,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
    rules: &RuleSet,
    init: TechnoConstructorInit,
    frame_effects: &mut FrameEffects<'_>,
) -> Result<Option<u64>, GeneratedTechnoInitError> {
    let Some(ge) = construct_resolved_runtime_techno(
        substrate,
        interner,
        session,
        object_placement_scope.depth(),
        rng,
        native_unique_ids_slot,
        houses,
        obj,
        type_id,
        owner,
        rx,
        ry,
        facing,
        z,
        rules,
        init,
    )?
    else {
        return Ok(None);
    };

    let stable_id = Simulation::create_limbo(substrate, houses, ge, Some(obj));
    commit_constructor_owned_techno_children(
        substrate,
        interner,
        session,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        houses,
        planning,
        stable_id,
        rules,
        frame_effects,
    );
    Simulation::register_house_base_building(interner, substrate, houses, stable_id, rules);
    Ok(Some(stable_id))
}

impl Simulation {
    /// Compatibility name for constructing and accounting the Techno identity
    /// held from `FactoryClass::StartProduction @ 0x004C9C70` through delivery.
    /// Production and other limbo constructors share the same manager/child
    /// transaction; later delivery only Unlimbos this retained identity.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn create_production_object_limbo_at_height<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        create_production_object_limbo_at_height(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.houses,
            &mut self.planning,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
        )
    }
}

/// Compatibility name for constructing and accounting the Techno identity
/// held from `FactoryClass::StartProduction @ 0x004C9C70` through delivery.
/// Production and other limbo constructors share the same manager/child
/// transaction; later delivery only Unlimbos this retained identity.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn create_production_object_limbo_at_height<'k>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &mut Houses,
    planning: &mut PlanningState,
    type_id: impl Into<InternKey<'k>>,
    owner: impl Into<InternKey<'k>>,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
    rules: &RuleSet,
) -> Option<u64> {
    construct_object_limbo_at_height(
        substrate,
        interner,
        session,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        houses,
        planning,
        type_id,
        owner,
        rx,
        ry,
        facing,
        z,
        rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
}

impl Simulation {
    /// Construct one fully initialized runtime Techno and retain it in limbo
    /// for one or more placement attempts. Starting-force creation and held
    /// production both use this identity-preserving boundary.
    pub fn construct_object_limbo_at_height<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        construct_object_limbo_at_height(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.houses,
            &mut self.planning,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            frame_effects,
        )
    }
}

/// Construct one fully initialized runtime Techno and retain it in limbo
/// for one or more placement attempts. Starting-force creation and held
/// production both use this identity-preserving boundary.
pub fn construct_object_limbo_at_height<'k>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &mut Houses,
    planning: &mut PlanningState,
    type_id: impl Into<InternKey<'k>>,
    owner: impl Into<InternKey<'k>>,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> Option<u64> {
    spawn_object_limbo_at_height_with_init(
        substrate,
        interner,
        session,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        houses,
        planning,
        type_id,
        owner,
        rx,
        ry,
        facing,
        z,
        rules,
        TechnoConstructorInit::FreshScenario,
        frame_effects,
    )
    .expect("fresh Techno constructor initialization cannot fail")
}

impl Simulation {
    /// Retain the already selected Type::CreateInstance pointer through the
    /// same constructor/store/children/tracking transaction (Factory4C9C70).
    pub fn construct_resolved_object_limbo_at_height<'k>(
        &mut self,
        obj: &ObjectType,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        construct_resolved_object_limbo_at_height(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.houses,
            &mut self.planning,
            obj,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            effects,
        )
    }
}

/// Retain the already selected Type::CreateInstance pointer through the
/// same constructor/store/children/tracking transaction (Factory4C9C70).
pub(crate) fn construct_resolved_object_limbo_at_height<'k>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &mut Houses,
    planning: &mut PlanningState,
    obj: &ObjectType,
    owner: impl Into<InternKey<'k>>,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> Option<u64> {
    let owner = interner.intern_key(owner.into());
    let type_id = interner.intern(&obj.id);
    spawn_resolved_object_limbo_at_height_with_init(
        substrate,
        interner,
        session,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        houses,
        planning,
        obj,
        type_id,
        owner,
        rx,
        ry,
        facing,
        z,
        rules,
        TechnoConstructorInit::FreshScenario,
        effects,
    )
    .expect("fresh Techno constructor initialization cannot fail")
}

impl Simulation {
    /// Place an already constructed limbo Techno, such as a held production
    /// object, without repeating its constructor draw, manager initialization
    /// or Add_Tracking. Failure restores this same identity to limbo so a
    /// caller may try another coordinate.
    pub fn reveal_constructed_object_at_height(
        &mut self,
        stable_id: u64,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        placement: PlacementEvidence,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        self.reveal_constructed_object_at_height_with_overlay_context(
            stable_id,
            rx,
            ry,
            facing,
            z,
            placement,
            rules,
            Some(rules.overlay_registry()),
            frame_effects,
        )
    }

    /// Retain the caller's exact native coordinate until admission succeeds.
    /// Both coordinate and height-level callers use the same Unlimbo body.
    /// `ObjectClass::Unlimbo @ 0x005F4EC0`'s coordinate, put over Location `+0x9C` as the
    /// request its SetLocation (vt+0x1B4 at `0x005F4FA8`) stores.
    pub fn reveal_constructed_object_at_coord_with_overlay_context(
        &mut self,
        stable_id: u64,
        coord: crate::sim::components::DriveCoord,
        facing: u8,
        placement: PlacementEvidence,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let position = self
            .substrate
            .entities
            .get(stable_id)?
            .position
            .at_location_with_level(coord);
        self.reveal_constructed_object(
            stable_id,
            position,
            facing,
            placement,
            rules,
            overlay_registry,
            frame_effects,
        )
    }

    pub(crate) fn reveal_constructed_object_at_height_with_overlay_context(
        &mut self,
        stable_id: u64,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        placement: PlacementEvidence,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let requested_position = RevealPosition::new(
            rx,
            ry,
            z,
            None, // This compatibility API supplies a cell-center coordinate. Held
            // constructor Location is zero; exact-coordinate callers use the
            // coordinate entry point above instead of borrowing that pose.
            SimFixed::from_num(128),
            SimFixed::from_num(128),
        );
        self.reveal_constructed_object(
            stable_id,
            requested_position,
            facing,
            placement,
            rules,
            overlay_registry,
            frame_effects,
        )
    }

    /// Put a UnitDelivery payload (Ares PlaceUnits `10075A60`), retaining the
    /// normal entry, Unlimbo, sensor, tracking and discovery owners. Ares
    /// supplies GetCoordsWithBridge and sets OnBridge before Put; the class
    /// query's local plane is not that store. `facing` is the DirType Put
    /// receives. 3.0 reads no `Deliver.Buildups` (SW+0x4A8, default true), so a
    /// building, which the caller has given a queued Construction, builds up
    /// through the ordinary Unlimbo and is then DiscoveredBy its owner with
    /// its ready byte (`+0x6DD`) set.
    pub(crate) fn reveal_delivered_object_at_coord(
        &mut self,
        stable_id: u64,
        coord: crate::sim::components::DriveCoord,
        facing: u8,
        on_bridge: bool,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let entity = self.substrate.entities.get_mut(stable_id)?;
        entity.on_bridge.store(on_bridge);
        if let Some(locomotor) = entity.locomotor.as_mut() {
            locomotor.store_ground_layer(on_bridge);
        }
        let result = self.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            coord,
            facing,
            PlacementEvidence::EvaluateMark,
            rules,
            registry,
            effects,
        )?;
        let Some((owner, building)) = self.substrate.entities.get(result).map(|entity| {
            (
                entity.owner(),
                entity.category() == EntityCategory::Structure,
            )
        }) else {
            return Some(result);
        };
        if building {
            discover_techno(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.object_placement_scope,
                &mut self.houses,
                &mut self.power_states,
                &self.trigger_runtime,
                result,
                owner,
                super::lifecycle::UninitContext::new(rules).with_effects(effects),
            );
            self.apply_call_follow_ups(rules, effects);
            if let Some(entity) = self.substrate.entities.get_mut(result) {
                entity.mission_leaf.set_building_ready_latch(1);
            }
        }
        Some(result)
    }

    /// Infantry51DFF0 places its requested floor coordinate before the common
    /// Object5F4F1B class query. Rejection retains the constructor-held pose
    /// and facing; a successful Techno snaps facing before its idle callback.
    fn reveal_constructed_object(
        &mut self,
        stable_id: u64,
        requested_position: RevealPosition,
        facing: u8,
        placement: PlacementEvidence,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        if let Some(host) = constructed_upgrade_host(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            stable_id,
            requested_position,
            rules,
            true,
        ) {
            let installed = host.is_some_and(|host| {
                try_install_building_upgrade(
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.building_upgrade_art_names,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &self.object_placement_scope,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.houses,
                    &mut self.expiry_listeners,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &mut self.super_weapons,
                    &mut self.alpha_shapes,
                    stable_id,
                    host,
                    rules,
                )
            });
            if installed {
                self.uninit_with_context(
                    stable_id,
                    super::lifecycle::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            return installed.then_some(stable_id);
        }
        if let Some(outcome) = self.unlimbo_constructed_wall(
            stable_id,
            requested_position,
            rules,
            overlay_registry,
            frame_effects,
            true,
        ) {
            return (outcome == RevealOutcome::Consumed).then_some(stable_id);
        }
        let is_infantry = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Infantry);
        let (requested_position, placement) = unlimbo_class_entry(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities,
            &mut self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            stable_id,
            requested_position,
            placement,
            rules,
        )?;
        if placement == PlacementEvidence::RejectedEarly {
            let _ = self.try_reveal_entity_with_context(
                stable_id,
                RevealRequest {
                    position: requested_position,
                    placement,
                    logic_eligible: true,
                },
                super::lifecycle::UninitContext::new(rules).with_effects(frame_effects),
            );
            return None;
        }

        let unlimbo_facing = ruled_structure_facing(
            &self.interner,
            &self.session,
            &self.substrate.entities,
            stable_id,
            rules,
        )
        .unwrap_or(facing);
        let outcome = self.try_reveal_entity_with_context(
            stable_id,
            RevealRequest {
                position: requested_position,
                placement,
                logic_eligible: true,
            },
            super::lifecycle::UninitContext::new(rules)
                .with_effects(frame_effects)
                .with_unlimbo_facing(Some(unlimbo_facing)),
        );
        if !matches!(outcome, RevealOutcome::Revealed { .. }) {
            return None;
        }
        if let Some(entity) = self.substrate.entities.get_mut(stable_id)
            && is_infantry
        {
            // Infantry51E114 restores its class water sentinel after Foot.
            entity.mission_leaf.reset_infantry_water_state();
        }
        Self::initialize_cloak_after_unlimbo(
            &self.interner,
            &self.session,
            &mut self.substrate,
            stable_id,
            rules,
        );
        Some(stable_id)
    }

    /// Building458A80 (virtual+490), shared by trigger creation/restoration.
    /// This is a clear-site transaction, not ordinary Unlimbo440580: it
    /// removes overlays, temporarily Limbos ground Technos, and restores them
    /// in reverse after the new Building's ordinary +D8 placement returns.
    /// Original body/vtables: ALL01 time-warp-restore-placement-native packet,
    /// Steam gamemd.
    pub(crate) fn place_building_with_cleared_foundation(
        &mut self,
        stable_id: u64,
        coord: crate::sim::components::DriveCoord,
        facing: u8,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        use crate::map::cell_index::NativeCellIdentity;
        let building = self.substrate.entities.get(stable_id)?;
        if building.category() != EntityCategory::Structure {
            return None;
        }
        //458A92 reads Object5F5B90 -> Type45EC20's sentinel list once. The
        // walk changes the world, so the list is copied out of the building.
        let foundation: Vec<_> = building
            .seldom
            .type_facts
            .foundation()
            .cell_offsets()
            .collect();
        let origin = (
            crate::util::lepton::lepton_to_cell_packed(coord.x),
            crate::util::lepton::lepton_to_cell_packed(coord.y),
        );
        let mut context = super::lifecycle::UninitContext::new(rules).with_effects(frame_effects);
        let mut displaced = Vec::new();
        for (dx, dy) in foundation {
            let terrain = self.map.resolved_terrain.as_ref()?;
            let cell = terrain
                .native_cell_identity((origin.0.wrapping_add(dx), origin.1.wrapping_add(dy)));
            let at = terrain.native_cell_coord(cell);
            match cell {
                NativeCellIdentity::Real(_) => {
                    if let (Some(grid), Some(terrain)) = (
                        self.map.overlay_grid.as_mut(),
                        self.map.resolved_terrain.as_mut(),
                    ) {
                        grid.clear_building_placement_fields(terrain, at.0 as u16, at.1 as u16);
                    }
                }
                NativeCellIdentity::Dummy => {
                    // No stored Dummy rubble/object list exists in the current
                    // map model; allocated retail foundation cells take Real.
                    let dummy = self.map.resolved_terrain.as_ref()?.shared_cell_dummy();
                    if dummy.overlay_identity_state().0 != -1 {
                        dummy.write_overlay_identity_state(-1, 0);
                    }
                }
            }
            if !self.clear_mobile_placement_cell(cell, &mut displaced, context.reborrow()) {
                self.restore_displaced_placement_technos(
                    displaced,
                    false,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
                return None;
            }
        }

        let placed = self.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            coord,
            facing,
            PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            context.effects(),
        );
        if placed.is_none() {
            //458C3A internally uninitializes the new Building before rollback.
            // Its caller may subsequently repeatF8 (House50D421/TAction125).
            self.uninit_with_context(stable_id, context);
        }
        self.restore_displaced_placement_technos(
            displaced,
            placed.is_some(),
            rules,
            overlay_registry,
            frame_effects,
        );
        placed
    }

    /// Foot4DF510 (all three Foot-class vtables' +490).
    /// Temporarily Limbo non-Building Technos on the target ground Cell,
    /// then call the concrete ordinary Unlimbo. Refusal restores old Locations;
    /// success restores old objects nearby, bridge cells allowed (4DF729).
    /// Building458A80 owns its separate foundation/overlay prelude.
    pub(crate) fn place_foot_with_cleared_cell(
        &mut self,
        stable_id: u64,
        coord: crate::sim::components::DriveCoord,
        facing: u8,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let foot = self.substrate.entities.get(stable_id)?;
        if !matches!(
            foot.category(),
            EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
        ) {
            return None;
        }
        let at = (
            crate::util::lepton::lepton_to_cell_packed(coord.x),
            crate::util::lepton::lepton_to_cell_packed(coord.y),
        );
        let cell = self.map.resolved_terrain.as_ref()?.native_cell_identity(at);
        let mut context = super::lifecycle::UninitContext::new(rules).with_effects(frame_effects);
        let mut displaced = Vec::new();
        if !self.clear_mobile_placement_cell(cell, &mut displaced, context.reborrow()) {
            self.restore_displaced_placement_technos(
                displaced,
                false,
                rules,
                overlay_registry,
                frame_effects,
            );
            return None;
        }
        let placed = self.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            coord,
            facing,
            PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            context.effects(),
        );
        if placed.is_none() {
            //4DF674: this failure already UnInits the new Foot;50D507 may
            // repeat it. Preserve the existing ordered lifecycle owner.
            self.uninit_with_context(stable_id, context);
        }
        self.restore_displaced_placement_technos(
            displaced,
            placed.is_some(),
            rules,
            overlay_registry,
            frame_effects,
        );
        placed
    }

    /// Common Cell+E4 transaction of458B4B/458BB4 and4DF57E..4DF5F9.
    /// Re-read the same ground head after each concrete Limbo callback.
    /// The current Dummy model has no object-list members (the existing
    /// Building boundary); no deck list, health or Alive filter is substituted.
    fn clear_mobile_placement_cell(
        &mut self,
        cell: crate::map::cell_index::NativeCellIdentity,
        displaced: &mut Vec<u64>,
        mut context: super::lifecycle::UninitContext<'_>,
    ) -> bool {
        use crate::map::cell_index::NativeCellIdentity;
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::CellObjectMember;
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return false;
        };
        let at = terrain.native_cell_coord(cell);
        loop {
            let member = match cell {
                NativeCellIdentity::Real(_) => cell_objects(
                    &self.substrate.occupancy,
                    &self.terrain_objects,
                    (at.0 as u16, at.1 as u16),
                    MovementLayer::Ground,
                )
                .next(),
                NativeCellIdentity::Dummy => None,
            };
            let Some(member) = member else {
                return true;
            };
            let movable = match member {
                CellObjectMember::Entity(id) => self
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|entity| {
                        matches!(
                            entity.category(),
                            EntityCategory::Unit
                                | EntityCategory::Infantry
                                | EntityCategory::Aircraft
                        )
                    })
                    .then_some(id),
                CellObjectMember::Terrain(_) => None,
            };
            let Some(id) = movable else {
                return false;
            };
            displaced.push(id);
            self.techno_limbo_with_context(id, context.reborrow());
        }
    }

    ///458A80 and4DF510 share their reverse ordinary Unlimbo/F8 owner.
    /// Both native nearby callers allow bridge cells. Raw Location is read after
    /// previous callbacks, not captured before Limbo or the new placement.
    fn restore_displaced_placement_technos(
        &mut self,
        displaced: Vec<u64>,
        nearby: bool,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        use crate::rules::locomotor_type::MovementZone;
        use crate::sim::movement::ground_pose;
        for id in displaced.into_iter().rev() {
            let Some(entity) = self.substrate.entities.get(id) else {
                continue;
            };
            let location = ground_pose::position_world_coord(&entity.position);
            let coord = if nearby {
                let Some(object) = self.object_type(entity.type_ref(), rules) else {
                    continue;
                };
                //458D2D/4DF751: raw Type+67C (Winged remains Winged), zone-1,
                // Normal, no bridge-zone,1x1,noheight/nooccupancy.
                // The shared FNPC owner preserves candidate order and frame
                // choice and consumes no RNG. No 703590 getter substitutions.
                let at = nearby_passable_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.map.zone_grid.as_ref(),
                    self.map.path_grid.as_deref(),
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    (
                        i32::from(crate::util::lepton::lepton_to_cell_packed(location.x)),
                        i32::from(crate::util::lepton::lepton_to_cell_packed(location.y)),
                    ),
                    // Both callers push 1 as FNPC's argument 12
                    // (`0x00458CEF`, `0x004DF729`), the bridge filter's
                    // allow flag (`0x0056DE6C`).
                    NearbyArgs::plain(
                        PassabilityArgs {
                            speed_type: object.speed_type,
                            required_zone_id: None,
                            movement_zone: MovementZone::Normal,
                            bridge_aware_zone: false,
                        },
                        NearbyFootprint::SINGLE,
                    ),
                )
                // Original FNPC's failed output is Cell::Empty, and this
                // caller still performs its Map lookup and Unlimbo.
                .unwrap_or((0, 0));
                self.map.resolved_terrain.as_ref().and_then(|terrain| {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                    crate::sim::cell_kernel::native_cell_own_coords(
                        cells.lookup((at.0 as i16, at.1 as i16)),
                        &cells,
                    )
                    .map(|(x, y, z)| crate::sim::components::DriveCoord {
                        x: x as i32,
                        y: y as i32,
                        z: z as i32,
                    })
                })
            } else {
                Some(location)
            };
            let placed = coord.and_then(|coord| {
                self.reveal_constructed_object_at_coord_with_overlay_context(
                    id,
                    coord,
                    0,
                    PlacementEvidence::EvaluateMark,
                    rules,
                    overlay_registry,
                    frame_effects,
                )
            });
            if placed.is_none() {
                self.uninit_with_context(
                    id,
                    super::lifecycle::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
        }
    }

    /// InfantryClass51DFF0 -> CellPlaceInfantry481180, reused by factory,
    /// survivor and slave entry. The class places only at the sampled floor;
    /// airborne exact coordinates keep their XY. Scenario priority/outside
    /// usable-area placement takes the requested quadrant without a draw.
    /// Native frontend/FootXYZ/three-stream controls:
    /// tools/spatial_oracle/_factory_infantry_output, Infantry51DFF0 and
    /// Cell481180 on gamemd; infantry_unlimbo_gate_native.json.
    pub(crate) fn infantry_unlimbo_position(
        &mut self,
        position: RevealPosition,
        rules: &RuleSet,
    ) -> Option<RevealPosition> {
        infantry_unlimbo_position(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            self.object_placement_scope.depth(),
            &mut self.scenario_rng,
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            position,
            rules,
        )
    }
}

/// InfantryClass51DFF0 -> CellPlaceInfantry481180, reused by factory,
/// survivor and slave entry. The class places only at the sampled floor;
/// airborne exact coordinates keep their XY. Scenario priority/outside
/// usable-area placement takes the requested quadrant without a draw.
/// Native frontend/FootXYZ/three-stream controls:
/// tools/spatial_oracle/_factory_infantry_output, Infantry51DFF0 and
/// Cell481180 on gamemd; infantry_unlimbo_gate_native.json.
pub(crate) fn infantry_unlimbo_position(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    object_placement_scope_depth: u32,
    rng: &mut crate::sim::rng::SimRng,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    mut position: RevealPosition,
    rules: &RuleSet,
) -> Option<RevealPosition> {
    use crate::sim::movement::{bump_crush, ground_pose, locomotor::MovementLayer, walk_head};
    use crate::sim::occupancy::RawCellKey;
    let input = ground_pose::position_world_coord(&position);
    let xy = [input.x, input.y];
    let floor = ground_pose::ground_surface_z_at(xy, false, resolved_terrain, path_grid);
    //51E018..021 compares the supplied raw Z, including a coarse caller's
    //signed level representation, before the later Object type clamp.
    let requested_z = input.z;
    if floor.is_some_and(|floor| requested_z != floor) {
        return Some(position);
    }
    let packed_cell = (
        crate::util::lepton::lepton_to_cell_packed(xy[0]),
        crate::util::lepton::lepton_to_cell_packed(xy[1]),
    );
    //51E027..51E02E skips incoming Map578460 when A8E7AC is raised.
    //Membership uses the incoming packed words even when their linear
    //lookup aliases another real Cell; retained Map578540 is different.
    let priority = object_placement_scope_active(object_placement_scope_depth)
        || resolved_terrain
            .zip(playfield_bounds)
            .is_some_and(|(terrain, bounds)| {
                !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (i32::from(packed_cell.0), i32::from(packed_cell.1)),
                    Some(bounds),
                    Some(terrain),
                )
            });
    let key = resolved_terrain.map_or(RawCellKey::Real(position.rx(), position.ry()), |terrain| {
        RawCellKey::from_native(terrain, terrain.native_cell_identity(packed_cell))
    });
    let spot = bump_crush::place_infantry_in_native_cell(
        raw_occupation,
        key,
        MovementLayer::Ground,
        input,
        priority,
        bump_crush::GroundGate::Live {
            occupancy,
            entities,
            rules,
            interner,
        },
        &mut *rng,
    )?;
    //Cell481180 removes each incoming XY low byte before adding the
    //selected slot, including negative positions and real-cell aliases.
    let selected = walk_head::selected_head(input, spot, requested_z, false);
    position.put_world_xy([selected.x, selected.y]);
    Some(position)
}

impl Simulation {
    /// Store a freshly constructed object in native-style limbo and account for
    /// its owner. Placement is a separate, result-bearing Reveal transaction.
    fn store_spawned_limbo(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        mut ge: GameEntity,
        obj: Option<&ObjectType>,
    ) -> u64 {
        let stable_id = ge.stable_id();

        // Object5F3993..5F39C0 copies AC1380's default CoordStruct, whose
        // original CRT initializer5F38A0 writes (0,0,0). Every held Techno
        // constructor reaches it. Immediate placement saves its caller input
        // before this store; later placement or launch supplies its own pose.
        // Evidence: anytown_damage/unit_unlimbo.{json,meta.json,md}.
        ge.position
            .put_location_with_level(crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 });

        // This boundary receives newly constructed objects. Make those constructor
        // facts explicit so storage can never imply cell or logic presence.
        ge.lifecycle.reset_constructed();
        // ObjectClass's constructor clears IsInLogic (`0x005F398D`).
        ge.seldom.in_logic_vector.mark(false);
        ge.seldom.kill_record.reset_constructed();

        let mut hot = crate::sim::entity_store::HotRow::constructed(
            ge.construction_frame_hint(),
            ge.health.current(),
        );
        if let Some(object) = obj {
            hot.stamp_mover_facts(MoverFacts::stamp(object));
        }
        substrate.entities.insert_with_hot(ge, hot);
        substrate.import_capture_manager_cache(stable_id);
        substrate.import_spawn_manager_cache(stable_id);
        substrate.import_cloak_cache(stable_id);
        if let Some(object) = obj
            && let Some(kind) = miner_kind_for_object(object)
        {
            let storage = object.storage.max(0) as u16;
            substrate.install_miner_record(
                stable_id,
                Miner::new(kind, &MinerConfig::default(), storage),
            );
        }
        // Phobos TechnoExt::InitializeState, hook 0x006F42F7: every Foot
        // requests the owner's existing tech-tree tail for Aux/NegTechnos.
        #[cfg(feature = "phobos")]
        if let Some(entity) = substrate.entities.get(stable_id)
            && entity.category().is_foot()
        {
            houses.request_house_tech_tree_recheck(entity.owner());
        }
        // The class constructors and InitFromType call Add_Tracking.
        HouseTracking::register_object(substrate, houses, stable_id);
        stable_id
    }

    /// Delete a constructor-complete object that never successfully left
    /// limbo. The stable ID and constructor RNG draw stay spent, while the
    /// transient store and its tracking are undone exactly once (the
    /// destructor's Remove_Tracking).
    pub fn discard_constructed_limbo(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return false;
        };
        debug_assert!(entity.lifecycle.in_limbo() && !entity.lifecycle.cell_marked());
        let spawn_children = self
            .substrate
            .entities
            .get(stable_id)
            .and_then(|entity| entity.spawn_manager())
            .map(|manager| {
                manager
                    .slots()
                    .iter()
                    .filter_map(|slot| slot.spawn())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let slave_children = self
            .substrate
            .slave_manager(stable_id)
            .map(|manager| manager.slaves().collect::<Vec<_>>())
            .unwrap_or_default();
        // Factory cancel and rejected constructors invoke the same scalar
        // destructor as the late drain, without UnInit or loss bookkeeping.
        // Reuse that owner for Building43BCF0 sound/expiry/Anim/power cleanup
        // and delegated Techno Remove_Tracking, rather than a manual store drop.
        self.finalize_and_remove_common(
            stable_id,
            super::lifecycle::UninitContext::new(rules).with_effects(frame_effects),
            // This scalar entry belongs to the ordinary admitted match. The
            // authored-load deferred owner supplies its distinct GameState0.
            1,
        );
        for child_id in spawn_children.into_iter().chain(slave_children) {
            if self.substrate.entities.contains(child_id) {
                let discarded = self.discard_constructed_limbo(child_id, rules, frame_effects);
                debug_assert!(discarded, "constructor-owned child must remain in limbo");
            }
        }
        true
    }

    /// Spawn an object directly into limbo: stored in EntityStore and tracked by
    /// its house (Add_Tracking) but NOT registered in the active order or map
    /// occupancy. Registration happens later at reveal/landing (e.g. paradrop
    /// drop). Returns the stable id.
    pub(crate) fn create_limbo(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        ge: GameEntity,
        obj: Option<&ObjectType>,
    ) -> u64 {
        Self::store_spawned_limbo(substrate, houses, ge, obj)
    }

    /// Store a new object, then place it through active
    /// `ObjectClass::Reveal @ 0x005F4EC0`: coordinates commit, Mark(PUT)
    /// owns the result, and eligible logic
    /// registration happens last. A failed attempt keeps the constructed
    /// identity in limbo for its caller to retain or discard.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn unlimbo(&mut self, ge: GameEntity) -> (u64, RevealOutcome) {
        let position = ge.position;
        let stable_id = Self::store_spawned_limbo(&mut self.substrate, &mut self.houses, ge, None);
        let outcome = self.try_reveal_entity(
            stable_id,
            RevealRequest {
                position,
                placement: PlacementEvidence::EvaluateMark,
                logic_eligible: true,
            },
        );
        (stable_id, outcome)
    }

    /// Complete `TechnoClass::Init_Managers @ 0x006F3F40` while the freshly
    /// constructed parent is still in limbo, then attempt the parent's first
    /// Unlimbo. Both SpawnManagerClass @ 0x006B6C90 and SlaveManagerClass
    /// @ 0x006AF1A0 construct their child Technos before parent placement.
    fn unlimbo_after_constructor_managers(
        &mut self,
        ge: GameEntity,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> (u64, RevealOutcome) {
        let (stable_id, position) = store_with_constructor_managers(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.houses,
            &mut self.planning,
            ge,
            rules,
            frame_effects,
        );
        self.unlimbo_constructed_parent(
            stable_id,
            position,
            rules,
            overlay_registry,
            false,
            frame_effects,
        )
    }
}

fn store_with_constructor_managers(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &mut Houses,
    planning: &mut PlanningState,
    ge: GameEntity,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> (u64, RevealPosition) {
    let position = ge.position;
    let obj = entity_object_type(interner, &ge, rules);
    let stable_id = Simulation::store_spawned_limbo(substrate, houses, ge, obj);
    commit_constructor_owned_techno_children(
        substrate,
        interner,
        session,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        houses,
        planning,
        stable_id,
        rules,
        frame_effects,
    );
    Simulation::register_house_base_building(interner, substrate, houses, stable_id, rules);
    (stable_id, position)
}

impl Simulation {
    fn unlimbo_constructed_parent(
        &mut self,
        stable_id: u64,
        position: RevealPosition,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        scenario_initialization: bool,
        frame_effects: &mut FrameEffects<'_>,
    ) -> (u64, RevealOutcome) {
        // ScenarioFullInit686B4F raises A8E7AC before InfantryRead51FB00
        // at687ACB, retaining it until687C2B..687C44 after all map objects.
        // This initial-object entry preserves that caller state through the
        // class placement, common admission and downstream idle callbacks.
        if scenario_initialization
            && !object_placement_scope_active(self.object_placement_scope.depth())
        {
            let bracket = self.object_placement_scope.open();
            let result = self.unlimbo_constructed_parent(
                stable_id,
                position,
                rules,
                overlay_registry,
                scenario_initialization,
                frame_effects,
            );
            self.object_placement_scope.close(bracket);
            return result;
        }
        if let Some(host) = constructed_upgrade_host(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            stable_id,
            position,
            rules,
            !scenario_initialization,
        ) {
            let installed = host.is_some_and(|host| {
                try_install_building_upgrade(
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.building_upgrade_art_names,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &self.object_placement_scope,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.houses,
                    &mut self.expiry_listeners,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &mut self.super_weapons,
                    &mut self.alpha_shapes,
                    stable_id,
                    host,
                    rules,
                )
            });
            if installed {
                self.uninit_with_context(
                    stable_id,
                    super::lifecycle::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            let outcome = if installed {
                RevealOutcome::Consumed
            } else {
                RevealOutcome::Failed(super::lifecycle::RevealFailure::RejectedEarly)
            };
            return (stable_id, outcome);
        }
        if let Some(outcome) = self.unlimbo_constructed_wall(
            stable_id,
            position,
            rules,
            overlay_registry,
            frame_effects,
            !scenario_initialization,
        ) {
            return (stable_id, outcome);
        }
        let Some((position, placement)) = unlimbo_class_entry(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities,
            &mut self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            stable_id,
            position,
            PlacementEvidence::EvaluateMark,
            rules,
        ) else {
            return (
                stable_id,
                RevealOutcome::Failed(super::lifecycle::RevealFailure::RejectedEarly),
            );
        };
        let facing = self
            .substrate
            .entities
            .get(stable_id)
            .map(|entity| entity.body_facing_dir(self.session.binary_frame()));
        let outcome = self.try_reveal_entity_with_context(
            stable_id,
            RevealRequest {
                position,
                placement,
                logic_eligible: true,
            },
            super::lifecycle::UninitContext::new(rules)
                .with_effects(frame_effects)
                .with_unlimbo_facing(facing),
        );
        if matches!(outcome, RevealOutcome::Revealed { .. }) {
            if self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| {
                    entity.category() == EntityCategory::Structure && !entity.building_up()
                })
            {
                // RESIDUAL: native Begin_Mode applies a new mode at once while
                // ScenarioInit is set (`0x004477A2..0x004477B0`), and in that
                // arm also starts the type's animations by damage state
                // (`0x004477DB..0x00447853`, `0x00451890`). VERA's Begin_Mode
                // has neither: this applies the Unlimbo's Idle to an authored
                // building that is already idle, whose Begin_Mode only queued
                // it. Trigger: every map building and convenience spawn.
                // Effect on the body: none (same mode, same frame).
                self.substrate
                    .entities
                    .initialize_building_idle_body(stable_id, self.session.binary_frame() as i32);
                // BuildingUnlimbo440D25..440D6C lights a campaign building or
                // discovers it for Player, and 440E5C..440E76 discovers it for
                // an AI owner: the Unlimbo above already ran both through the
                // shared discovery owner. Do not add
                // an eager human opening: GrandOpening4467C9 and
                // UpdateAnimation451145..451218 own readiness, and a hidden
                // turret must keep Guard queued.
            }
        }
        (stable_id, outcome)
    }
}

/// The class half of an Unlimbo whose caller runs the class admission:
/// InfantryClass::Unlimbo's floor-gated PlaceInfantryInCell (`0x0051DFF0`
/// -> `0x00481180`), then, for `EvaluateMark`, ObjectClass::Unlimbo's
/// class +1AC query (`0x005F4F1B..0x005F4F49`). Other evidence passes
/// through. `None` when the placement finds no spot (`0x0051E0A8..0x0051E0C4`).
/// An infantryman the query does not reject takes the selected spot as
/// his sub-cell.
pub(crate) fn unlimbo_class_entry(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut crate::sim::rng::SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    stable_id: u64,
    requested: RevealPosition,
    placement: PlacementEvidence,
    rules: &RuleSet,
) -> Option<(RevealPosition, PlacementEvidence)> {
    let infantry = entities
        .get(stable_id)
        .is_some_and(|entity| entity.category() == EntityCategory::Infantry);
    let position = if infantry {
        infantry_unlimbo_position(
            playfield_bounds,
            occupancy,
            raw_occupation,
            &*entities,
            interner,
            object_placement_scope_depth,
            &mut *rng,
            path_grid,
            terrain,
            requested,
            rules,
        )?
    } else {
        requested
    };
    let placement = match placement {
        PlacementEvidence::EvaluateMark => constructor_unlimbo_placement(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            &*entities,
            slave_managers,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            terrain,
            overlays,
            ares_firestorm,
            stable_id,
            position,
            rules,
        ),
        _ => placement,
    };
    if infantry
        && placement != PlacementEvidence::RejectedEarly
        && let Some(entity) = entities.get_mut(stable_id)
    {
        entity
            .seldom
            .sub_cell
            .hold_offset(position.sub_x(), position.sub_y());
    }
    Some((position, placement))
}

/// Object5F4F1B..5F4F49 shares movement/search's native class receiver.
/// Foot4D9C60 query-local plane outputs do not write OnBridge or Location.
fn constructor_unlimbo_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    stable_id: u64,
    position: RevealPosition,
    rules: &RuleSet,
) -> PlacementEvidence {
    let Some(entity) = entities.get(stable_id) else {
        return PlacementEvidence::RejectedEarly;
    };
    // Map-less fixtures keep Object's generic Mark. Every gameplay world
    // (app, headless, replay, sim-bench) comes from a map load.
    let Some(terrain) = resolved_terrain else {
        return PlacementEvidence::EvaluateMark;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&position);
    if entity.category() == EntityCategory::Aircraft {
        // An Aircraft's +1AC is AircraftClass::Can_Enter_Cell (vtable
        // slot 0x007E2450 -> 0x004196B0), the only admission its Unlimbo
        // chain makes: the admitted Aircraft takes no playfield gate.
        return if object_placement_scope_active(object_placement_scope_depth)
            || aircraft_can_enter_cell(
                playfield_bounds,
                entities,
                session,
                fog,
                teams,
                resolved_terrain,
                stable_id,
                cells.lookup_world(x, y),
            ) == 0
        {
            PlacementEvidence::FootEntryAdmitted
        } else {
            PlacementEvidence::RejectedEarly
        };
    }
    if entity.category() != EntityCategory::Structure
        && object_placement_scope_active(object_placement_scope_depth)
    {
        return PlacementEvidence::FootEntryAdmitted;
    }
    let cell = cells.lookup_world(x, y);
    if entity.category() == EntityCategory::Structure {
        // Building4405A5 performs its own449440 before Techno/Object,
        // even with A8E7AC raised.47C632 supplies the inner scope bypass.
        // Object5F4F22 performs a second +1AC when the scope is clear;
        // retain that second Map lookup and foundation-query order.
        let admitted = super::object_entry::classify_object(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            slave_managers,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            resolved_terrain,
            overlays,
            ares_firestorm,
            rules,
            crate::sim::occupancy::CellObjectMember::Entity(stable_id),
            cell,
            crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
        );
        if !matches!(admitted, Ok(0)) {
            return PlacementEvidence::RejectedEarly;
        }
        if !object_placement_scope_active(object_placement_scope_depth)
            && !matches!(
                super::object_entry::classify_object(
                    playfield_bounds,
                    object_placement_scope_depth,
                    occupancy,
                    raw_occupation,
                    entities,
                    slave_managers,
                    interner,
                    terrain_objects,
                    session,
                    debug_tools,
                    fog,
                    alliances,
                    teams,
                    houses,
                    resolved_terrain,
                    overlays,
                    ares_firestorm,
                    rules,
                    crate::sim::occupancy::CellObjectMember::Entity(stable_id),
                    cells.lookup_world(x, y),
                    crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
                ),
                Ok(0)
            )
        {
            return PlacementEvidence::RejectedEarly;
        }
        // These admissions hold the building's only playfield refusal:
        // CanPlaceAt asks Is_Clear_To_Build (`0x0047C620`) of each
        // foundation cell unless the type is PlaceAnywhere. No later
        // Unlimbo layer asks; Mark(PUT) owns the rest.
        return PlacementEvidence::EvaluateMark;
    }
    match foot_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain,
        overlays,
        ares_firestorm,
        stable_id,
        cell,
        crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
        rules,
    ) {
        Ok(0) => PlacementEvidence::FootEntryAdmitted,
        Ok(_) => PlacementEvidence::RejectedEarly,
        Err(cause) => {
            log::debug!("Foot {stable_id} Unlimbo admission: {cause}");
            PlacementEvidence::RejectedEarly
        }
    }
}

/// Materialize constructor-owned Technos in native manager order. The
/// parent has already consumed its own constructor word; every child uses
/// the same FreshScenario funnel and remains a stable limbo identity.
/// `TechnoClass::Init_Managers @ 0x006F3F40` stores SpawnManager `+0x2D0` (`0x006F3FFD`),
/// then SlaveManager `+0x2D8` (`0x006F4077`), and never reads `+0x2D8` first.
fn commit_constructor_owned_techno_children(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &mut Houses,
    planning: &mut PlanningState,
    parent_id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    // InitManagers6F3F83 registers the typed parent before constructing
    // its Spawn/Slave manager children. Load/NoInit bypasses this owner.
    initialize_planning_token(planning, parent_id);
    crate::sim::spawn_manager::commit_spawn_manager_pool(
        substrate,
        interner,
        session,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        houses,
        planning,
        parent_id,
        rules,
        frame_effects,
    );
    // 0x006F4020..0x006F4077: an `Enslaves=` type's manager, whose
    // constructor (0x006AF1A0) constructs each slave in limbo, in order,
    // before it holds them.
    if let Some(mut plan) = crate::sim::slave_manager::slave_manager_plan(
        &substrate.entities,
        interner,
        session,
        parent_id,
        rules,
    ) {
        for _ in 0..plan.count {
            let slave = construct_resolved_object_limbo_at_height(
                substrate,
                interner,
                session,
                object_placement_scope,
                rng,
                native_unique_ids_slot,
                houses,
                planning,
                plan.slave_type,
                plan.owner,
                plan.cell.0,
                plan.cell.1,
                plan.facing,
                plan.z,
                rules,
                frame_effects,
            );
            plan.add_slave(&mut substrate.entities, slave);
        }
        plan.install(substrate, interner, session);
    }
    Simulation::initialize_airstrike(interner, substrate, parent_id, rules);
}

impl Simulation {
    /// Unit/Infantry constructor cloak ability plus UnitClass::Unlimbo's
    /// exceptional state-2 establishment. Active evidence: constructor copy at
    /// 0x007355B6/0x00517D88 and UnitClass::Unlimbo @ 0x00737BA0.
    fn initialize_cloak_after_unlimbo(
        interner: &StringInterner,
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        stable_id: u64,
        rules: &RuleSet,
    ) {
        let Some((category, veterancy, in_playfield, type_ref, stealth_ability, attached_cloak)) =
            substrate.entities.get(stable_id).map(|entity| {
                (
                    entity.category(),
                    entity.veterancy.rank(),
                    entity.in_playfield(),
                    entity.type_ref(),
                    entity.stealth_ability,
                    entity.cloak_attached(),
                )
            })
        else {
            return;
        };
        if !matches!(category, EntityCategory::Unit | EntityCategory::Infantry) {
            return;
        }
        let Some(object) = interner.object_type_in_category(type_ref, category.into(), rules)
        else {
            return;
        };
        let rank_cloak = has_weapon_ability(rank_from_u16(veterancy), object, Ability::Cloak);
        let intrinsic_cloak = attached_cloak || stealth_ability.active(object.cloakable);
        if !intrinsic_cloak && !rank_cloak {
            return;
        }
        let frame = session.binary_frame() as i32;
        // Only UnitClass owns the direct Unlimbo state write, and it tests the
        // copied runtime Cloakable byte rather than rank-granted CLOAK.
        let fully_cloaked = category == EntityCategory::Unit && intrinsic_cloak && !in_playfield;
        substrate.install_cloak_state(stable_id, frame, fully_cloaked);
    }
}

/// `UnitClass::Deploy @ 0x007393C0`: a stopped unit whose DeploysInto
/// type can stand at its origin turns to the type's `DeployFacing=` or,
/// already facing it, becomes that building. False when it refuses.
///
/// Not carried over to the building: the unit's AttachedTag
/// (`+0x34`, `0x007399EE`), `DiscoveredBy(owner)` (vt+0x198,
/// `0x00739848`) and the turret facing a `+0x16CA`/`+0x16C4` type starts
/// at (`0x007397FB`).
/// Phobos `TechnoExt::SyncInvulnerability` (`Techno/Body.cpp:156`): a
/// deploy or undeploy conversion carries an active curtain to the new
/// object when the source type's `KeptOnDeploy` (else its global) allows
/// it. The copied state keeps the timer, kind and tint stage;
/// `IronTintTimer` restarts, as Phobos copies only those fields.
#[cfg(feature = "phobos")]
fn curtain_to_carry(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    from: u64,
    rules: &RuleSet,
) -> Option<crate::sim::superweapon::invulnerability::InvulnerabilityState> {
    use crate::sim::superweapon::invulnerability::InvulnKind;
    let source = entities.get(from)?;
    let frame = binary_frame as i32;
    let state = source
        .invulnerability
        .as_ref()
        .filter(|state| state.is_active(frame))?;
    let object = interner.object_type(source.type_ref(), rules)?;
    let globals = rules.invulnerability_globals();
    let (kept, fallback) = match state.kind() {
        InvulnKind::IronCurtain => (
            object.phobos_invulnerability.iron_curtain.kept_on_deploy,
            globals.iron_curtain.kept_on_deploy,
        ),
        InvulnKind::ForceShield => (
            object.phobos_invulnerability.force_shield.kept_on_deploy,
            globals.force_shield.kept_on_deploy,
        ),
    };
    kept.unwrap_or(fallback).then(|| state.synced())
}

impl Simulation {
    /// The AI half of a construction yard's arrival for a house no human
    /// controls: `HouseClass::RefreshBuildOptionsAfterDeploy @ 0x00505180`
    /// (Computer_Paranoid in a nonzero game mode, `0x005051AF`, then Recalc
    /// for an empty plan, `0x005051C5..0x005051D1`), then node zero and the
    /// BasePlan center (`+0x5750`) take `cell` and Production,
    /// AITriggersActive and AutoBaseBuilding are set. `UnitClass::Deploy`
    /// (`0x007398D9..0x00739919`) runs it with the yard's origin after its
    /// primary center write; Ares 3.0 MPGameMode_SpawnBaseUnit_BuildConst
    /// (1001F0B0, hook 0x5D7048) with the house's base cell, before the yard
    /// exists. Native indexes Recalc's vectors unchecked; a plan VERA cannot
    /// preflight stays empty.
    pub(crate) fn refresh_ai_base_after_deploy(
        &mut self,
        owner_id: InternedId,
        cell: (u16, u16),
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        refresh_ai_base_after_deploy(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.fog,
            &mut self.house_alliances,
            &mut self.sound_events,
            &self.projectiles,
            &*self.team_script_vm,
            &mut self.houses,
            &mut self.reveal_viewers,
            &self.map,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner_id,
            cell,
            rules,
            registry,
            frame_effects,
        )
    }
}

/// The AI half of a construction yard's arrival for a house no human
/// controls: `HouseClass::RefreshBuildOptionsAfterDeploy @ 0x00505180`
/// (Computer_Paranoid in a nonzero game mode, `0x005051AF`, then Recalc
/// for an empty plan, `0x005051C5..0x005051D1`), then node zero and the
/// BasePlan center (`+0x5750`) take `cell` and Production,
/// AITriggersActive and AutoBaseBuilding are set. `UnitClass::Deploy`
/// (`0x007398D9..0x00739919`) runs it with the yard's origin after its
/// primary center write; Ares 3.0 MPGameMode_SpawnBaseUnit_BuildConst
/// (1001F0B0, hook 0x5D7048) with the house's base cell, before the yard
/// exists. Native indexes Recalc's vectors unchecked; a plan VERA cannot
/// preflight stays empty.
pub(crate) fn refresh_ai_base_after_deploy(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    fog: &mut FogState,
    alliances: &mut HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    map: &WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner_id: InternedId,
    cell: (u16, u16),
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(house) = houses.get(&owner_id) else {
        return;
    };
    // 0x005051AF: the computer's deploy requests Paranoid before base
    // recalculation, independently of [AI] Paranoid.
    if session.rule_policy().permits_paranoid_reactions() && !house.is_human() {
        computer_paranoid(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            session,
            object_placement_scope,
            fog,
            alliances,
            sounds,
            projectiles,
            teams,
            houses,
            reveal_viewers,
            map,
            dirty_cells,
            power_states,
            triggers,
            rules,
            registry,
            frame_effects,
        );
    }
    let house = &houses[&owner_id];
    if house.base_plan().nodes().is_empty() {
        let country_name = house
            .country()
            .map(|country| interner.resolve(country).to_owned());
        let (side_index, difficulty, profile, commander, tech_level) = (
            house.side_index(),
            house.difficulty(),
            house.ai_profile(),
            house.plays_commander(),
            house.tech_level(),
        );
        match country_name {
            Some(country_name)
                if preflight_recalc(
                    rules,
                    &country_name,
                    side_index,
                    difficulty,
                    profile,
                    session.game_options().super_weapons,
                )
                .is_ok() =>
            {
                recalc_base_plan(
                    houses
                        .get_mut(&owner_id)
                        .expect("refreshed owner remains registered")
                        .base_plan_mut(),
                    rules,
                    type_tech_levels,
                    &country_name,
                    side_index,
                    difficulty,
                    profile,
                    commander,
                    tech_level,
                    session.game_options().super_weapons,
                    &mut *rng,
                );
            }
            _ => log::warn!(
                "AI base Recalc skipped: unusable country, difficulty tables or BuildPower/BuildRefinery lists"
            ),
        }
    }
    let house = houses
        .get_mut(&owner_id)
        .expect("refreshed owner remains registered");
    house
        .base_plan_mut()
        .anchor_first_node(pack_base_plan_cell(i32::from(cell.0), i32::from(cell.1)));
    house.anchor_base_plan(cell);
    house.enable_ai_deploy_latches();
}

impl Simulation {
    pub(crate) fn deploy_mcv(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        // Native early exits on a NavCom (0x7393E4) or the locomotor's
        // Is_Moving (vt+0x10 at 0x00739405, 0x73940A) retain runtime +0x68C.
        // They must not attempt placement while stopping.
        let Some(source) = self.substrate.entities.get(stable_id) else {
            return false;
        };
        if source.death.is_dying() || source.lifecycle.in_limbo() {
            return false;
        }
        // Deploy asks CanDeploySlashUnload (vslot +0x314) first (0x007393CC);
        // its refusal clears Unit+0x68C (0x00739AA7).
        if !can_deploy_slash_unload(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            stable_id,
            rules,
        ) {
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.clear();
            }
            return false;
        }
        let Some(source) = self.substrate.entities.get(stable_id) else {
            return false;
        };
        if source.navigation.nav_com().is_some()
            || crate::sim::movement::motion_query::is_moving(source) == Some(true)
        {
            return false;
        }
        // Read deploy data from EntityStore before mutating.
        let deploy_data = self.substrate.entities.get(stable_id).and_then(|entity| {
            let unit_type = self.interner.object_type(entity.type_ref(), rules)?;
            let deploy_sound = if rules.ra2() {
                rules.general.building_drop.as_deref()
            } else {
                unit_type.deploy_sound.as_deref()
            };
            let yard_obj = crate::sim::mcv_deploy::deploys_into(&self.interner, entity, rules)?;
            let origin = deploy_origin_from_unit_cell(
                entity.position.rx(),
                entity.position.ry(),
                &yard_obj.foundation,
            );
            Some((
                entity.owner(),
                origin,
                entity.position.z(),
                yard_obj.id.clone(),
                yard_obj.deploy_facing,
                (
                    entity.seldom.selection.is_selected(),
                    entity.veterancy.clone(),
                    entity.object_group_copy(),
                    entity.attack_target.target(),
                ),
                // Native rounds FacingClass::Current, including wrap at 0xff80.
                entity.body_facing_dir(self.session.binary_frame()),
                yard_obj.construction_yard,
                // Both editions play at the source vehicle's Location.
                deploy_sound.filter(|sound| !sound.is_empty()).map(|sound| {
                    (
                        sound,
                        crate::sim::movement::ground_pose::object_location(
                            entity,
                            self.map.resolved_terrain.as_ref(),
                        ),
                    )
                }),
                unit_type.resource_gatherer,
            ))
        });
        let Some((
            owner_id,
            origin,
            z,
            yard_type,
            deploy_facing,
            (was_selected, veterancy, source_group, source_target),
            source_facing,
            is_construction_yard,
            deploy_cue,
            resource_gatherer,
        )) = deploy_data
        else {
            return false;
        };

        // `0x00739422..0x007394D8`: the unit leaves its cell (Mark(UP),
        // vt+0x124(0); the Drive locomotor's Mark_All_Occupation_Bits(0)
        // clears the same bits for a unit standing still), the DeploysInto
        // type's CanPlaceAt tests the origin for no house, and the unit is put
        // back (`0x0073953B..0x00739565` / `0x0073959C..0x007395B4`) before
        // either outcome acts.
        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            stable_id,
            rules,
            registry,
        );
        locomotor_mark_all_occupation_bits(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            stable_id,
            false,
            rules.ares_form(),
        );
        let yard = rules.object(&yard_type);
        let placeable = yard.is_some_and(|yard| {
            crate::sim::build_site::can_place_building_at(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                rules,
                registry,
                yard,
                origin,
                None,
                None,
                None,
            )
        });
        // `0x0073950F..0x00739536`: refused for an owner no human controls,
        // the site is cleared for that house while the unit is still lifted
        // (`BuildingTypeClass::Flush_For_Placement @ 0x0045EE70`), so its
        // allied blockers make way for the next try.
        if !placeable
            && !owner_is_human(&self.session, &self.houses, owner_id)
            && let Some(yard) = yard
        {
            crate::sim::build_site::flush_for_placement(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.terrain_objects,
                &self.house_alliances,
                &self.houses,
                self.map.overlay_grid.as_ref(),
                rules,
                yard,
                origin,
                owner_id,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        locomotor_mark_all_occupation_bits(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            stable_id,
            true,
            rules.ares_form(),
        );
        foot_mark_put(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            stable_id,
            rules,
            registry,
        );
        if !placeable {
            log::info!("MCV deploy blocked at origin {origin:?}");
            // `0x007394E0..0x0073950A`: EVA CannotDeployHere only for the
            // local player's (`IsHumanPlayer`, carried by the event's owner)
            // non-`ResourceGatherer=` unit; a blocked Slave Miner is silent.
            if !resource_gatherer {
                self.sound_events
                    .emit(SimSoundEvent::CannotDeployHere { owner: owner_id });
            }
            // `0x00739573..0x0073957A`: +0x68C cleared, Queue_Mission(Guard, 0).
            self.substrate
                .entities
                .get_mut(stable_id)
                .unwrap()
                .seldom
                .mcv_deploy_pending
                .clear();
            crate::sim::mcv_deploy::queue_guard(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.miners,
                &self.interner,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                stable_id,
                rules,
            );
            return false;
        }
        // An admitted foundation lies on real cells, so the origin is on the map.
        let (rx, ry) = (origin.0 as u16, origin.1 as u16);

        if source_facing != deploy_facing {
            // `0x007395EF..0x0073965F`: Do_Turn unless already turning, OVER_OUT
            // to radio contact 0, then +0x68C.
            let now = self.session.binary_frame();
            if let Some(entity) = self.substrate.entities.get_mut(stable_id)
                && !crate::sim::movement::motion_query::is_moving_now(
                    entity,
                    crate::sim::movement::SpeedRules::new(rules, &self.interner, &self.houses),
                    now,
                )
            {
                crate::sim::movement::drive_do_turn(entity, u16::from(deploy_facing) << 8, now);
            }
            crate::sim::radio::transmit_object_message_to_contact(
                &mut self.substrate,
                &self.interner,
                &self.house_alliances,
                &self.houses,
                &self.ares_tunnels,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                &mut self.lifecycle_test_events,
                stable_id,
                crate::sim::radio::RadioMessage::Break,
                rules,
            );
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.raise();
            }
            return true;
        }

        // Wasm module `DeployAllowed` (veto, `ext_modules::control`): a
        // refusal ends as a blocked deploy does, without its EVA.
        if crate::sim::ext_modules::deploy_allowed_ask(&self.trigger_runtime, stable_id)
            .is_some_and(|ask| self.decide(rules, ask).refuses())
        {
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.clear();
            }
            crate::sim::mcv_deploy::queue_guard(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.miners,
                &self.interner,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                stable_id,
                rules,
            );
            return false;
        }

        // Native successful deploy transaction:
        // `UnitClass__Deploy @ 0x007393C0`, block `0x00739855..0x00739926`,
        // calls `FUN_00505180 @ 0x00505180` only for a non-controlled
        // ConstructionYard in a nonzero game mode. VERA preflights only the
        // directly indexed Recalc vectors before the destructive MCV removal.
        let policy = self.session.rule_policy();
        let recalc_context = self.houses.get(&owner_id).and_then(|house| {
            (is_construction_yard
                && policy.uses_managed_ai_base()
                && !house.is_controlled_by_human(policy))
            .then(|| {
                let country_name = house
                    .country()
                    .map(|country| self.interner.resolve(country).to_owned());
                (
                    country_name,
                    house.side_index(),
                    house.difficulty(),
                    house.ai_profile(),
                    house.base_plan().nodes().is_empty(),
                )
            })
        });
        if let Some((country_name, side_index, difficulty, profile, true)) = &recalc_context {
            let Some(country_name) = country_name.as_deref() else {
                // Controlled unavailable Rust prerequisite; no native
                // constructor/placement transaction has started here.
                if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                    entity.seldom.mcv_deploy_pending.clear();
                }
                return false;
            };
            if preflight_recalc(
                rules,
                country_name,
                *side_index,
                *difficulty,
                *profile,
                self.session.game_options().super_weapons,
            )
            .is_err()
            {
                log::warn!("MCV deploy refused: no usable AI base plan for {country_name}");
                if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                    entity.seldom.mcv_deploy_pending.clear();
                }
                return false;
            }
        }

        // Native73992B..953 scales actual HP by live source/destination type
        // Strength and resets Object+70; signed storage retains the full result.
        let Some(converted_health) = self.substrate.entities.get(stable_id).and_then(|source| {
            Some(crate::sim::conversion_health::ConversionHealth::capture(
                source,
                self.object_type(source.type_ref(), rules)?,
                rules.object(&yard_type)?,
                crate::sim::conversion_health::ConversionKind::Unit,
            ))
        }) else {
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.clear();
            }
            return false;
        };

        // Unit739660..739692 lifts its source a second time before the
        // Building constructor: Mark(UP), then ILocomotion+9C(0). Keeping
        // the source marked until UnInit makes Building449440 reject its
        // occupied foundation. These existing owners also preserve cell
        // recalculation and raw head occupation; this applies equally to a
        // Slave Miner's DeploysInto transaction. Original Steam739660..739711
        // and failure739A6E..739AA7 are retained in mcv-placement-causality.
        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            stable_id,
            rules,
            registry,
        );
        locomotor_mark_all_occupation_bits(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            stable_id,
            false,
            rules.ares_form(),
        );
        let Some(mut destination) = construct_runtime_techno(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            self.object_placement_scope.depth(),
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &self.houses,
            &yard_type,
            owner_id,
            rx,
            ry,
            0,
            z,
            rules,
            TechnoConstructorInit::FreshScenario,
        )
        .expect("fresh Techno constructor initialization cannot fail") else {
            //739A77..739AA7 restores locomotor head bits before Mark(DOWN).
            locomotor_mark_all_occupation_bits(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                stable_id,
                true,
                rules.ares_form(),
            );
            foot_mark_put(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.map.zone_grid,
                &mut self.map.path_grid,
                &self.map.structure_navigation_cells,
                &mut self.map.resolved_terrain,
                &mut self.map.overlay_grid,
                &mut self.power_states,
                &self.trigger_runtime,
                stable_id,
                rules,
                registry,
            );
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.clear();
            }
            return false;
        };
        // Conversion and construction admission precede Unlimbo's completed-
        // slot initialization. Otherwise full-health animations consume IDs/RNG
        // here and ActuallyPlaced suppresses the real completion callback.
        converted_health.apply_before_store(&mut destination);
        if let Some(source) = self.substrate.entities.get(stable_id) {
            crate::sim::limpet::carry(source, &mut destination);
        }
        #[cfg(feature = "phobos")]
        {
            destination.invulnerability = curtain_to_carry(
                &self.substrate.entities,
                &self.interner,
                self.session.binary_frame(),
                stable_id,
                rules,
            );
        }
        // RESIDUAL: native Selects the placed building (vt+0x14C,
        // `0x007399D4`) after its Unlimbo with the voice latch cleared
        // (`0x007399BD`) and before the MCV's tag moves over (`0x007399F8`),
        // so only its discovery/IsHumanPlayer gate differs from this raw
        // flag; `techno_select` would refuse the still-limboed building here.
        if was_selected {
            destination.seldom.selection.select();
        }
        // Construction is queued before the Unlimbo (0x007396D5), so its
        // cell-put and owner discoveries leave the yard shut while that
        // Unlimbo begins its build-up.
        crate::sim::mission::authority::queue_entity_mission_deferred(
            &mut destination,
            crate::sim::mission::MissionId::from_known(
                crate::sim::mission::MissionType::Construction,
            ),
        );
        let (new_sid, outcome) =
            self.unlimbo_after_constructor_managers(destination, rules, registry, frame_effects);
        if !matches!(
            outcome,
            RevealOutcome::Revealed { .. } | RevealOutcome::Consumed
        ) {
            //739A6E first scalar-deletes the refused constructor-complete
            // Building; only then739A94/+124(1) restore the original Unit.
            self.discard_constructed_limbo(new_sid, rules, frame_effects);
            locomotor_mark_all_occupation_bits(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                stable_id,
                true,
                rules.ares_form(),
            );
            foot_mark_put(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.map.zone_grid,
                &mut self.map.path_grid,
                &self.map.structure_navigation_cells,
                &mut self.map.resolved_terrain,
                &mut self.map.overlay_grid,
                &mut self.power_states,
                &self.trigger_runtime,
                stable_id,
                rules,
                registry,
            );
            //739AA7 clears+68C only after both original restoration calls.
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.clear();
            }
            return false;
        }
        // 0x0073971F: OVER_OUT to radio contact 0.
        crate::sim::radio::transmit_object_message_to_contact(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            stable_id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
        // 0x0073972C..0x007397C0: every live Techno targeting the unit, in
        // TechnoClass::Array order, targets the building instead; a
        // `VehicleThief=` infantryman drops the target when it is a
        // Construction Yard. Each goes through its class's Assign_Target
        // (vt+0x3C8).
        let hijacker_drops = is_construction_yard;
        let targeters: Vec<(u64, bool)> = self
            .substrate
            .entities
            .iter_sorted()
            .filter(|(id, entity)| {
                *id != stable_id
                    && *id != new_sid
                    && entity.lifecycle.object_alive()
                    && entity
                        .attack_target
                        .target()
                        .is_some_and(|target| target == TargetKind::Entity(stable_id))
            })
            .map(|(id, entity)| {
                let drops = hijacker_drops
                    && entity.category() == EntityCategory::Infantry
                    && self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|obj| obj.vehicle_thief);
                (id, drops)
            })
            .collect();
        for (targeter, drops) in targeters {
            let target = (!drops).then_some(TargetKind::Entity(new_sid));
            let _ = self.assign_target_represented(targeter, target, rules, frame_effects);
        }
        // gamemd.exe UnitClass::Deploy7393C0 copies Techno+214 at7397CC.
        if let Some(building) = self.substrate.entities.get_mut(new_sid) {
            building.assign_object_group_copy(source_group);
        }
        // 0x007397D2..0x007397DE: the unit's veterancy (`+0x150`); the rank
        // cache (`+0x13C`) stays the building's own.
        if let Some(building) = self.substrate.entities.get_mut(new_sid) {
            building.veterancy.inherit(&veterancy);
        }
        // RA2 game.exe 6FE393..6FE3BE plays BuildingDrop after the yard
        // inherits veterancy. The positional sound's listener checks the
        // deploying owner (House4F52B0), so peers keep identical simulation state.
        if rules.ra2()
            && let Some((sound, location)) = deploy_cue
        {
            self.sound_events
                .emit(SimSoundEvent::voc_at_world_coord_for(
                    rules.sound_name(sound),
                    location.into(),
                    Some([owner_id; 2]),
                ));
        }
        // UnitClass::Deploy 0x007397E4..0x007397F4 calls House50B6F0 before
        // granting the repairable byte (+0x6CB). VERA uses the shared human
        // classification so the retained byte is the same on every peer.
        // The accompanying rebuildable byte (+0x6CA) has no building reader.
        if !owner_is_human(&self.session, &self.houses, owner_id)
            && let Some(building) = self.substrate.entities.get_mut(new_sid)
        {
            building.seldom.ai_sell_repair.make_repairable();
        }
        // 0x0073982C: the building takes the unit's target.
        let _ = self.assign_target_represented(new_sid, source_target, rules, frame_effects);
        // 0x00739848: DiscoveredBy(owner), which the queued Construction keeps
        // from opening it; 0x0073984E: the ready byte, so its first Update
        // commences Construction.
        discover_techno(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.houses,
            &mut self.power_states,
            &self.trigger_runtime,
            new_sid,
            owner_id,
            super::UninitContext::new(rules).with_effects(frame_effects),
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if let Some(building) = self.substrate.entities.get_mut(new_sid) {
            building.mission_leaf.set_building_ready_latch(1);
        }
        Self::initialize_cloak_after_unlimbo(
            &self.interner,
            &self.session,
            &mut self.substrate,
            new_sid,
            rules,
        );
        self.mission_spawned_entities = true;
        if recalc_context.is_some() {
            // The new Building's committed north-west anchor is the native
            // `+0x9C/+0xA0` source. This bounded write order is load-bearing:
            // primary center, then the shared AI half (Computer_Paranoid,
            // optional Recalc, node zero, BasePlan center, the three
            // independent House AI activation latches), then
            // MoveGroundForcesToBase (`0x00739926`). The block ends before the
            // slave transfer and UnInit below.
            self.houses
                .get_mut(&owner_id)
                .expect("qualifying deploy owner remains registered")
                .set_base_center((rx, ry));
            refresh_ai_base_after_deploy(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.type_tech_levels,
                &self.terrain_objects,
                &self.session,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &mut self.fog,
                &mut self.house_alliances,
                &mut self.sound_events,
                &self.projectiles,
                &*self.team_script_vm,
                &mut self.houses,
                &mut self.reveal_viewers,
                &self.map,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                owner_id,
                (rx, ry),
                rules,
                registry,
                frame_effects,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            // Phobos `[General] GatherWhenMCVDeploy=` skips the native
            // regroup (hook at `0x739920`) while keeping every earlier write.
            let gather = !rules.phobos() || rules.general.gather_when_mcv_deploy;
            // A Wasm module that claims Forces owns this house's unit orders.
            if gather
                && !module_claims(
                    &self.houses,
                    &self.ext_modules,
                    owner_id,
                    vera20k_wasm_ext_abi::DOMAIN_FORCES,
                )
            {
                move_ground_forces_to_base(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    &self.map,
                    owner_id,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
        }

        // 0x00739956: a Slave Miner's manager moves to its refinery (the
        // hand-off 0x006B0D10, then SetOwner 0x006AF580) before the unit
        // leaves; the refinery's own fresh slaves are freed.
        // Ares UnitClass_Deploy_Transfer (10048E90 -> 10045A80): the bomb,
        // then the original owner.
        if rules.ares() {
            transfer_ivan_bomb(
                &mut self.substrate.entities,
                &mut self.sound_events,
                &mut self.bombs,
                stable_id,
                new_sid,
            );
            transfer_factory_country(&mut self.substrate.entities, stable_id, new_sid);
        }
        self.transfer_slave_manager(stable_id, new_sid, true, rules, registry, frame_effects);
        // 0x00739971..0x007399B2: the building takes the unit's voice handle
        // and latch, so a line the unit is speaking plays on.
        move_unit_voice(
            &mut self.unit_voice_visit_interest,
            &mut self.sound_events,
            stable_id,
            new_sid,
        );
        // Wasm module `Deployed` on the unit and `Birth` for the deployed
        // building, the unit as `other`, while the unit is still there to
        // read.
        let deployed = ModuleEvent::deployed(stable_id, Some(new_sid), true);
        self.raise_module_event(rules, frame_effects, deployed);
        let birth = ModuleEvent::birth(new_sid, Some(stable_id));
        self.raise_module_event(rules, frame_effects, birth);
        // Phobos `ShieldClass::SyncShieldToAnother` moves the MCV's shield
        // onto the yard before the source unit is uninitialized.
        self.sync_shield_to_another(self.session.binary_frame() as i32, stable_id, new_sid, rules);
        self.uninit_with_context(
            stable_id,
            super::UninitContext::new(rules).with_effects(frame_effects),
        );

        // UnitClass::Deploy 0x00739A19..0x00739A54 plays Type+0x56C
        // (DeploySound) at the source MCV's location, only after the yard's
        // Unlimbo succeeded. This accompanies build-up; it is not a sound on
        // the turn request or an animation-completion cue. Stock MCVs use
        // PlaceBuilding -> uplace (RULESMD.INI / SOUNDMD.INI).
        if !rules.ra2()
            && let Some((sound, location)) = deploy_cue
        {
            let deploy_sound_id = self.interner.intern(sound);
            self.sound_events.emit(SimSoundEvent::EntityDeployed {
                deploy_sound_id,
                world: location.into(),
            });
        }

        true
    }

    /// [`undeploy_building`] as its world caller makes it, with the sale it
    /// left applied right after.
    #[cfg(test)]
    pub(crate) fn undeploy_building(
        &mut self,
        stable_id: u64,
        delegated: bool,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let undeployed = undeploy_building(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &self.houses,
            stable_id,
            delegated,
            rules,
            registry.is_some(),
        );
        self.apply_call_follow_ups(rules, frame_effects);
        undeployed
    }

    /// `BuildingClass::Mission_Selling`'s UndeploysInto conversion (`0x00449CEA`), on
    /// the Selling mission's completing visit
    /// (`production::production_sell::sell_complete`). The unit is
    /// constructed at the building's undeploy cell with its
    /// managers' children, the building's live attackers are listed
    /// (`0x00449F23..0x00449FDC`, Techno array order) and the building leaves
    /// the map (vt+0xD4, whose Detach_All clears their targets) for the
    /// unit's Unlimbo (`0x0044A002`), which faces the building type's
    /// DeployFacing (`0x00449FED..0x00449FFA`). After its health
    /// (`0x0044A010..0x0044A039`) a building's slave manager moves to it
    /// (SetOwner `0x006AF580` at `0x0044A047`, which frees the unit's own
    /// fresh slaves), the unit takes the building's veterancy
    /// (`0x0044A058..0x0044A05E`), a building with an ArchiveTarget
    /// (`+0x218`, read at `0x00449E84`) sends the unit there through its
    /// class setter `vt+0x480(archive, 1)` and `Queue_Mission(Move, 0)`
    /// (`0x0044A091..0x0044A0AE`), and the listed attackers target the unit
    /// (`0x0044A146..0x0044A167`). The building's UnInit comes last. Not
    /// carried over: its AttachedTag (`+0x34`, `0x0044A0B4`) and looping sound
    /// handles (`+0x4DC..+0x4F4`). A refused Unit Unlimbo refunds the cached
    /// building value to its current owner and retains the limbo constructor
    /// (`0x0044A16B..0x0044A176`).
    pub(crate) fn finish_undeploy(
        &mut self,
        sid: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some((unit_type, owner_id, rx, ry, z, was_selected, unlimbo_facing)) =
            self.substrate.entities.get(sid).and_then(|entity| {
                let type_str = self.interner.resolve(entity.type_ref());
                let unit_type = production::undeploy_target(rules, type_str)?;
                let building_type = rules.object(type_str)?;
                let (rx, ry) = undeploy_unit_cell(
                    entity.position.rx(),
                    entity.position.ry(),
                    &building_type.foundation,
                );
                Some((
                    unit_type,
                    entity.owner(),
                    rx,
                    ry,
                    entity.position.z(),
                    entity.seldom.selection.is_selected(),
                    // Selling449FED..44A002: the unit's Unlimbo direction is
                    // the building type's DeployFacing (+0xEDC, 0x00465D70).
                    building_type.deploy_facing,
                ))
            })
        else {
            return;
        };
        let unit_type_id = self.interner.intern(unit_type);
        // Building449E66/70 captures current health/type ratio at actual
        // conversion, not when the reverse animation was requested. A missing
        // live type cannot supply a conversion ratio.
        let Some((converted_health, archive, veterancy, source_group)) =
            self.substrate.entities.get(sid).and_then(|building| {
                let health = crate::sim::conversion_health::ConversionHealth::capture(
                    building,
                    self.object_type(building.type_ref(), rules)?,
                    self.interner.object_type(unit_type_id, rules)?,
                    crate::sim::conversion_health::ConversionKind::Building,
                );
                Some((
                    health,
                    building.archive_target(),
                    building.veterancy.clone(),
                    building.object_group_copy(),
                ))
            })
        else {
            return;
        };
        let Some(unit) = construct_runtime_techno(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            self.object_placement_scope.depth(),
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &self.houses,
            unit_type_id,
            owner_id,
            rx,
            ry,
            unlimbo_facing,
            z,
            rules,
            TechnoConstructorInit::FreshScenario,
        )
        .expect("fresh Techno constructor initialization cannot fail") else {
            self.uninit_with_context(
                sid,
                super::UninitContext::new(rules).with_effects(frame_effects),
            );
            return;
        };
        #[cfg(feature = "phobos")]
        let unit = {
            let mut unit = unit;
            unit.invulnerability = curtain_to_carry(
                &self.substrate.entities,
                &self.interner,
                self.session.binary_frame(),
                sid,
                rules,
            );
            unit
        };
        let mut unit = unit;
        if let Some(building) = self.substrate.entities.get(sid) {
            crate::sim::limpet::carry(building, &mut unit);
        }
        let (new_sid, position) = store_with_constructor_managers(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.houses,
            &mut self.planning,
            unit,
            rules,
            frame_effects,
        );
        // Selling449E74/449E80 caches the building's refund before its Limbo
        // and the new Unit's Unlimbo. Those callbacks may change the owner.
        let failed_unlimbo_refund = production::techno_refund(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            rules,
            sid,
        );
        // Selling449F12..449F1E turns the light off before the attacker list.
        self.lighting_sources.set_building_light_active(sid, false);
        let targeters: Vec<u64> = self
            .substrate
            .entities
            .iter_sorted()
            .filter(|(id, entity)| {
                *id != sid
                    && *id != new_sid
                    && entity.lifecycle.object_alive()
                    && entity
                        .attack_target
                        .target()
                        .is_some_and(|target| target == TargetKind::Entity(sid))
            })
            .map(|(id, _)| id)
            .collect();
        // Phobos `ShieldClass::SyncShieldToAnother` moves the yard's shield
        // onto the unit before the building is limbod.
        self.sync_shield_to_another(self.session.binary_frame() as i32, sid, new_sid, rules);
        let _ = self.techno_limbo_with_context(
            sid,
            super::UninitContext::new(rules).with_effects(frame_effects),
        );
        // Ares 3.0 BuildingClass_Mi_Selling_PutMcv (1005C5D0, hook 0x449FF8)
        // puts the unit with A8E7AC raised, so no Can_Enter_Cell refuses it.
        let (new_sid, outcome) = self.unlimbo_constructed_parent(
            new_sid,
            position,
            rules,
            overlay_registry,
            rules.ares(),
            frame_effects,
        );
        if !matches!(
            outcome,
            RevealOutcome::Revealed { .. } | RevealOutcome::Consumed
        ) {
            //44A16B..44A176 pays the cached signed amount to the live owner.
            //The following tail never deletes the new Unit: its existing
            //limbo identity/Tracking remain, including ShortGame's BaseUnit count.
            // 1005C5D0 ignores the result: no refund, and the building goes
            // with the unit left in limbo. RESIDUAL: Ares runs the rest of
            // the conversion (health, veterancy, archive, attackers) on that
            // limbo unit; VERA stops here. Trigger: a forced Put that still
            // fails (no cell under the yard). Effect: none visible.
            if !rules.ares()
                && let Some(refund) = failed_unlimbo_refund
                && let Some(owner) = self
                    .substrate
                    .entities
                    .get(sid)
                    .map(|entity| entity.owner())
            {
                crate::sim::credit_income::add_credits(&mut self.houses, owner, refund);
            }
            self.uninit_with_context(
                sid,
                super::UninitContext::new(rules).with_effects(frame_effects),
            );
            // NPatch (NPExt bug-fix changelog item 6, issue #2965): the refused
            // conversion's limbo Unit is unreachable — no later code ever
            // retries its placement — yet its retained Add_Tracking count
            // (`0x004FF700`) feeds ShortGame's BaseUnit sum, so the defeat
            // gate (`HouseClass::Update` `0x004F8E92..0x004F8F77`) keeps the
            // empty house alive forever. Delete the phantom with the
            // building. Native retains the limbo identity.
            if rules.npatch_fixes() {
                self.uninit_with_context(
                    new_sid,
                    super::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            return;
        }
        Self::initialize_cloak_after_unlimbo(
            &self.interner,
            &self.session,
            &mut self.substrate,
            new_sid,
            rules,
        );
        converted_health.apply_in_store(&mut self.substrate.entities, new_sid);
        if let Some(unit) = self.substrate.entities.get_mut(new_sid) {
            // RESIDUAL: native Selects the new unit (vt+0x14C, `0x0044A137`)
            // with the voice latch cleared (`0x0044A123`); this raw flag
            // skips its discovery/IsHumanPlayer gate, ObjectClass::Select and
            // tag event 0x21.
            if was_selected {
                unit.seldom.selection.select();
            }
            // gamemd.exe BuildingClass::Mission_Selling copies +214 at44A052.
            unit.assign_object_group_copy(source_group);
            // The VeterancyClass (`+0x150`); the rank cache (`+0x13C`) stays
            // the unit's own.
            unit.veterancy.inherit(&veterancy);
        }
        // Ares BuildingClass_Mi_Selling_Transfer (10048E90 -> 10045A80).
        if rules.ares() {
            transfer_ivan_bomb(
                &mut self.substrate.entities,
                &mut self.sound_events,
                &mut self.bombs,
                sid,
                new_sid,
            );
            transfer_factory_country(&mut self.substrate.entities, sid, new_sid);
        }
        self.transfer_slave_manager(sid, new_sid, false, rules, overlay_registry, frame_effects);
        // Ares hook 0x44A04C (10053D60), right after that handover: the unit
        // takes the building's EMP counter and sparkle.
        if rules.ares() {
            copy_ares_emp_to_undeployed(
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
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                sid,
                new_sid,
                rules,
            );
        }
        // BuildingClass::Mission_Selling 0x0044A0D4..0x0044A115: the unit
        // takes the building's voice handle and latch.
        move_unit_voice(
            &mut self.unit_voice_visit_interest,
            &mut self.sound_events,
            sid,
            new_sid,
        );
        // Cell clicks, object clicks (event 0x1E) and the SlaveManager
        // relocation share ArchiveTarget; conversion sends the new Unit to
        // that existing goal, a Cell or an object: vt+0x480
        // Assign_Destination(archive, 1), then vt+0x1E8 Move
        // (`0x0044A091..0x0044A0AE`).
        if let Some(archive) = archive {
            if !self.set_unit_destination(new_sid, archive.into(), rules, true, frame_effects) {
                log::debug!("undeployed unit {new_sid} refused its archive {archive:?}");
            }
            if let Some(unit) = self.substrate.entities.get_mut(new_sid) {
                crate::sim::mission::authority::queue_entity_mission_deferred(
                    unit,
                    crate::sim::mission::MissionId::from_known(
                        crate::sim::mission::MissionType::Move,
                    ),
                );
            }
        }
        let target = Some(TargetKind::Entity(new_sid));
        for targeter in targeters {
            let _ = self.assign_target_represented(targeter, target, rules, frame_effects);
        }
        // Wasm module `Deployed` (value 0) on the building and `Birth` for
        // the undeployed unit, the building as `other`, while the building
        // is still there to read.
        let deployed = ModuleEvent::deployed(sid, Some(new_sid), false);
        self.raise_module_event(rules, frame_effects, deployed);
        let birth = ModuleEvent::birth(new_sid, Some(sid));
        self.raise_module_event(rules, frame_effects, birth);
        self.uninit_with_context(
            sid,
            super::UninitContext::new(rules).with_effects(frame_effects),
        );
    }
}

/// The player's undeploy order (VERA's stand-in for the retail undeploy
/// click, `BuildingClass::Active_Click_With 0x004436F0`, whose SELL event
/// follows the event that sets the building's ArchiveTarget): a building
/// that can undeploy takes `Sell_Back(-1)`, which this answers and leaves for
/// the world caller ([`crate::sim::production::leave_sell_back`]); its
/// Selling mission packs it up and converts it into its `UndeploysInto=`
/// unit ([`Simulation::finish_undeploy`]). `registry`: whether the caller
/// read the overlay types.
#[allow(clippy::too_many_arguments)]
pub(crate) fn undeploy_building(
    entities: &EntityStore,
    call_follow_ups: &mut super::CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
    delegated: bool,
    rules: &RuleSet,
    registry: bool,
) -> bool {
    let order = if delegated {
        production::SellOrder::DelegatedRedeploy { explicit: true }
    } else {
        production::SellOrder::Undeploy
    };
    can_undeploy_building_runtime(
        entities, interner, session, houses, stable_id, delegated, rules,
    ) && production::leave_sell_back(
        entities,
        call_follow_ups,
        interner,
        rules,
        stable_id,
        order,
        registry,
        false,
    )
    .unwrap_or(false)
}

pub(crate) fn can_undeploy_building_runtime(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
    delegated: bool,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(stable_id) else {
        return false;
    };
    if entity.category() != EntityCategory::Structure
        || entity.building_up()
        || entity.building_down()
    {
        return false;
    }
    let type_str = interner.resolve(entity.type_ref());
    let Some(obj) = rules.object(type_str) else {
        return false;
    };
    let Some(target) = obj.undeploys_into.as_deref() else {
        return false;
    };
    if rules.object(target).is_none() {
        return false;
    }
    if !obj.construction_yard {
        return true;
    }
    (!delegated || session.rule_policy().allows_construction_yard_redeploy())
        && construction_yard_redeploy_core_gate(
            session,
            entity,
            delegated
                || houses
                    .get(&entity.owner())
                    .is_some_and(|house| house.is_human()),
        )
}

pub(crate) fn construction_yard_redeploy_core_gate(
    session: &ScenarioSession,
    entity: &GameEntity,
    authorized: bool,
) -> bool {
    // Building44374F..443778 /44F5F3..44F61C admit existing radio
    // contacts. Selling44AB68/44A2EE notifies and breaks them later.
    if !session.game_options().mcv_redeploy {
        return false;
    }
    // `BuildingClass::CanUndeployMCV @ 0x00449C15` and
    // `ShouldShowDeployButton @ 0x0044F614`: a mind-controlled yard (+0x2C0)
    // cannot repack.
    if entity.seldom.mind_control.controller().is_some() {
        return false;
    }
    authorized
}

impl crate::sim::world::ObjectSubstrate {
    /// The explicit finished-object adapter (diagnostic spawn) bypasses
    /// buildup and requests a ready building. This is
    /// its retained adapter contract, not a native Unlimbo or map-reader
    /// write. Authored campaign structures never enter this adapter.
    fn ready_finished_spawn_adapter(&mut self, stable_id: u64) {
        if let Some(entity) = self
            .entities
            .get_mut(stable_id)
            .filter(|entity| entity.category() == EntityCategory::Structure)
        {
            entity.mission_leaf.set_building_ready_latch(1);
        }
    }
}

/// Where a deploying unit's building lands, given the cell the unit is standing on.
///
/// gamemd takes a single step north-west, gated on the foundation being larger
/// than 2 in either axis — the dimensions are read separately but only feed one
/// OR, so a 3x3, a 4x4 and a 6x4 all get the same one-cell step and nothing is
/// ever halved. The unit's cell is therefore NOT the footprint's centre for an
/// even-sized building: a 4x4 Construction Yard puts it at local index (1,1),
/// the north-west one of the four middle cells, leaving one cell of yard to the
/// north-west and two to the south-east. That lopsidedness is authentic — it is
/// what a 4x4 with a one-cell step has to look like.
///
/// Verified against gamemd 2026-08-05. See [`undeploy_unit_cell`] for the
/// mirror; the two must stay inverses. Deploy adds the `(-1, -1)` step in
/// wrapping 16-bit words (`0x00739460..0x007394BA`), so a unit on row or
/// column 0 tests an origin off the map.
pub(super) fn deploy_origin_from_unit_cell(
    unit_rx: u16,
    unit_ry: u16,
    foundation: &crate::rules::foundation::Foundation,
) -> (i16, i16) {
    let (width, height) = foundation.dimensions();
    let (x, y) = (unit_rx as i16, unit_ry as i16);
    if width > 2 || height > 2 {
        (x.wrapping_sub(1), y.wrapping_sub(1))
    } else {
        (x, y)
    }
}

/// Where the unit reappears when a building undeploys, given the building's
/// north-west footprint cell.
///
/// The exact mirror of [`deploy_origin_from_unit_cell`]: gamemd steps one cell
/// south-east behind the same `> 2` foundation gate, so deploy-then-undeploy
/// returns the vehicle to the cell it started on, for every foundation size.
///
/// This used to add `width / 2`, which is `+2` on the 4x4 Construction Yard
/// against gamemd's `+1`. The two halves were not inverses, so every
/// deploy/undeploy cycle walked the MCV one cell east and one cell south, and
/// the error compounded across cycles until a redeploy could fail on terrain
/// gamemd would never have put the vehicle on. The old name asserted the
/// footprint had a centre cell; a 4x4 does not, and believing it did is what
/// produced the wrong inverse.
///
/// Verified against gamemd 2026-08-05.
fn undeploy_unit_cell(
    origin_rx: u16,
    origin_ry: u16,
    foundation: &crate::rules::foundation::Foundation,
) -> (u16, u16) {
    let (width, height) = foundation.dimensions();
    if width > 2 || height > 2 {
        (origin_rx.saturating_add(1), origin_ry.saturating_add(1))
    } else {
        (origin_rx, origin_ry)
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "world_spawn/tests.rs"]
mod techno_constructor_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "failed_yard_repack_tests.rs"]
mod failed_yard_repack_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "failed_undeploy_defeat_tests.rs"]
mod failed_undeploy_defeat_tests;
