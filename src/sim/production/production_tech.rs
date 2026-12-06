//! The player's build options and production checks, asked of the one
//! CanBuild owner ([`super::can_build`]), and factory matching.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{BuildCategory, FactoryType, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

use super::can_build::{
    CanBuild, FactoryRoster, can_build, check_build_limit, find_factory, find_factory_among,
};
use super::production_types::*;
use crate::sim::ext_modules::ExtModules;
use crate::sim::houses::Houses;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cost_of;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;

#[cfg(all(test, tests_sim_production))]
#[path = "construction_options_tests.rs"]
mod construction_options_tests;

/// House4F9280..4F92D2's local membership pass, in House+6C order.
/// AddCameo attempts precede Strip Recalculate; retention is a separate query.
/// Original controls: tools/can_build_construction_options.json.
pub fn construction_options_for_owner(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
) -> Vec<InternedId> {
    let mut additions = Vec::new();
    let Some(house) = sim.houses.get(&owner) else {
        return additions;
    };
    let selling =
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Selling);
    for &id in house.base_projection().buildings() {
        let Some(building) = sim.entities().get(id) else {
            continue;
        };
        if building.is_object_alive()
            && building.health.current() > 0
            && building.mission.effective() != selling
            && building.mission.queued() != selling
            && building.owner() == owner
        {
            append_construction_options(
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
                id,
                &mut additions,
            );
        }
    }
    additions
}

/// Scenario684C40..684C58 visits the global Building array after map setup.
/// Unlike the House caller, this route supplies no health/Selling filter.
/// Stable IDs retain constructor order; each Building port filters locality.
pub fn initial_construction_options(sim: &Simulation, rules: &RuleSet) -> Vec<InternedId> {
    let mut additions = Vec::new();
    for (id, building) in sim.entities().iter_sorted() {
        if building.category() == EntityCategory::Structure {
            append_construction_options(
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
                id,
                &mut additions,
            );
        }
    }
    additions
}

/// BuildingClass::UpdateConstructionOptions4456D0..44583F. This is the
/// single port of the adding-factory decision for both native callers.
/// It does NOT ask FindFactory/Owner/Naval/readiness: every nonzero result of
/// CanBuild(false,true), including AtLimit, attempts AddCameo in type order.
/// The retained strip subsequently decides duplicates, capacity and removal.
fn append_construction_options(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    building_id: u64,
    additions: &mut Vec<InternedId>,
) {
    let Some(building) = entities.get(building_id) else {
        return;
    };
    // Ares 3.0 BuildingClass_UpdateConstructionOptions_ExcludeDisabled
    // (10053D80, hook 0x4456E5) adds IsUnderEMP (vt+0x37C, Building's is
    // Techno 0x0070EFD0: +0x504 > 0) to the limbo test.
    let disabled = rules.ares_form() && building.emp_remaining() > 0;
    if session.current_house() != Some(building.owner())
        || building.lifecycle.in_limbo()
        || disabled
        || !building.seldom.discovery.discovered_by_current_house()
        || !building.building_online()
    {
        return;
    }
    let Some(factory) = entity_object_type(interner, building, rules) else {
        return;
    };
    let ids = match factory.factory_type() {
        Some(FactoryType::BuildingType) => &rules.building_ids,
        Some(FactoryType::InfantryType) => &rules.infantry_ids,
        Some(FactoryType::UnitType) => &rules.vehicle_ids,
        Some(FactoryType::AircraftType) => &rules.aircraft_ids,
        None => return,
    };
    for id in ids {
        if let Some(object) = rules.object(id)
            && can_build(
                entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                houses,
                triggers,
                ext_modules,
                rules,
                building.owner(),
                object,
                false,
                true,
            ) != CanBuild::No
            && let Some(id) = interner.get(id)
        {
            additions.push(id);
        }
    }
}

/// What the player's sidebar shows for `type_id`, from [`sidebar_state`].
/// No money check: a build starts without the funds and stalls its steps
/// instead (`SelectClass::Action @ 0x006AAD00` and `HouseClass::Begin_Production
/// @ 0x004FA350` test none).
/// `owner` is the house's interned name; `None` for a name nothing interned.
/// `factories` is that house's roster ([`FactoryRoster::of`]).
fn build_option_among(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: Option<InternedId>,
    factories: Option<&FactoryRoster<'_>>,
    type_id: &str,
) -> Option<BuildOption> {
    let obj = rules.object(type_id)?;
    let reason = match owner {
        Some(owner_id) => sidebar_state(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner_id,
            factories,
            obj,
        ),
        None => Some(BuildDisabledReason::NoFactory),
    };
    let type_interned = interner.get(type_id).unwrap_or_default();
    let cost = match owner {
        Some(owner_id) => cost_of(interner, houses, owner_id, obj, rules),
        None => rules.cost_of(obj, None),
    };
    Some(BuildOption {
        type_id: type_interned,
        cost,
        object_category: obj.category,
        queue_category: production_category_for_object(obj),
        enabled: reason.is_none(),
        at_build_limit: owner.is_some_and(|owner| {
            check_build_limit(
                entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                houses,
                triggers,
                ext_modules,
                rules,
                owner,
                obj,
            )
        }),
        reason,
    })
}

/// [`build_option_among`] for one type alone.
#[cfg(test)]
pub(super) fn build_option_for_owner(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: Option<InternedId>,
    type_id: &str,
) -> Option<BuildOption> {
    let factories =
        owner.and_then(|owner| FactoryRoster::of(entities, interner, houses, rules, owner));
    build_option_among(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        factories.as_ref(),
        type_id,
    )
}

impl Simulation {
    pub(super) fn strip_keeps(&self, rules: &RuleSet, owner: InternedId, obj: &ObjectType) -> bool {
        strip_keeps(
            &self.substrate.entities,
            &self.interner,
            &self.type_tech_levels,
            &self.production,
            &self.session,
            &self.debug_tools,
            &self.houses,
            &self.trigger_runtime,
            &self.ext_modules,
            rules,
            owner,
            obj,
        )
    }
}

/// Whether the player's strip keeps a cameo of `obj` (`StripClass::Recalculate
/// @ 0x006AA600`, `0x006AA74D..0x006AA78C`): a building of the house could
/// build it (`FindFactory(1, 0, 0)`) and that building's house may
/// (`HouseClass::CanBuild(type, 0, 1)` is not 0). `BuildingClass::
/// UpdateConstructionOptions @ 0x004456D0` adds the cameos with the same
/// CanBuild call.
fn strip_keeps(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> bool {
    strip_refusal(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        obj,
    )
    .is_none()
}

/// Which of [`strip_keeps`]'s two tests drops `obj` from the strip.
fn strip_refusal(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> Option<BuildDisabledReason> {
    let factories = FactoryRoster::of(entities, interner, houses, rules, owner);
    strip_refusal_among(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        factories.as_ref(),
        obj,
    )
}

/// [`strip_refusal`] with `owner`'s roster in hand; a house-less owner has
/// none, and so no factory.
fn strip_refusal_among(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    factories: Option<&FactoryRoster<'_>>,
    obj: &ObjectType,
) -> Option<BuildDisabledReason> {
    let could_build = factories.is_some_and(|factories| {
        find_factory_among(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            factories,
            obj,
            true,
            false,
            false,
        )
        .is_some()
    });
    if !could_build {
        Some(BuildDisabledReason::NoFactory)
    } else if can_build(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        obj,
        false,
        true,
    ) == CanBuild::No
    {
        Some(BuildDisabledReason::CannotBuild)
    } else {
        None
    }
}

/// Whether the sidebar lists `obj` for `owner` ([`strip_keeps`]), and, if it
/// does, the unlinked cameo's unavailable drawing input at the moment of the
/// query: `StripClass::Draw @ 0x006A9540` (`0x006A97A8..0x006A97F9`) darkens
/// it while no online factory may build it (`FindFactory(1, 1, 1)`), or while
/// it is at its limit ([`draw_at_build_limit`]). A retained Factory link
/// clears that overlay at `0x006A98D3`; the sidebar owner applies it.
///
/// This query supplies retention and a full projection refresh, never
/// new-entry admission. [`construction_options_for_owner`] supplies the House
/// pass's ordered AddCameo attempts through the existing lifecycle handoff.
/// Drawing itself asks [`cameo_draw_state`], which leaves the retention test
/// to `Recalculate`.
fn sidebar_state(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    factories: Option<&FactoryRoster<'_>>,
    obj: &ObjectType,
) -> Option<BuildDisabledReason> {
    if let Some(refusal) = strip_refusal_among(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        factories,
        obj,
    ) {
        return Some(refusal);
    }
    let ready = factories.is_some_and(|factories| {
        find_factory_among(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            factories,
            obj,
            true,
            true,
            true,
        )
        .is_some()
    });
    if !ready {
        return Some(BuildDisabledReason::NoReadyFactory);
    }
    if draw_at_build_limit(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        obj,
    ) {
        return Some(BuildDisabledReason::AtBuildLimit);
    }
    None
}

/// What `StripClass::Draw` reads for one retained cameo: the unavailable
/// overlay and the build-limit gate a press reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameoDrawState {
    /// The unlinked cameo keeps its normal brightness.
    pub enabled: bool,
    /// `check_build_limit`, the independent gate `Select6AB656` reads.
    pub at_build_limit: bool,
}

/// `StripClass::Draw`'s per-entry unavailability (`0x006A97A8..0x006A97F9`)
/// for one retained cameo of `owner`: the unlinked entry is drawn dark while
/// no online factory may build it (`FindFactory(1, 1, 1)`), or while it is at
/// its limit.
///
/// Draw asks only these two queries. `strip_refusal` belongs to
/// `StripClass::Recalculate @ 0x006AA600`, which drops the entry instead, so a
/// cameo whose `CanBuild(type, 0, 1)` just turned zero keeps its brightness
/// until that membership pass removes it. Both answers are live queries inside
/// the original's drawing body, so a drawing owner re-asks them for each drawn
/// frame instead of caching `sidebar_state`.
pub fn cameo_draw_state(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> CameoDrawState {
    CameoDrawState {
        enabled: find_factory(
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
            owner,
            obj,
            true,
            true,
            true,
        )
        .is_some()
            && !draw_at_build_limit(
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
                owner,
                obj,
            ),
        at_build_limit: check_build_limit(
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
            owner,
            obj,
        ),
    }
}

/// Draw's at-limit arm inside `0x006A97A8..0x006A97F9`: `CanBuild(type, 0, 0)`
/// answers -1, or [`check_build_limit`].
fn draw_at_build_limit(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> bool {
    can_build(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        obj,
        false,
        false,
    ) == CanBuild::AtLimit
        || check_build_limit(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            obj,
        )
}

/// Every rules type's build option for `owner`, by category, including rejected
/// options. Retained sidebar insertions need current comparison keys before
/// Recalculate removes an entry; admission-only consumers filter the same query.
pub fn all_build_options_for_owner(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
) -> Vec<BuildOption> {
    let owner = sim.interner.get(owner);
    // Every type asks FindFactory of the same house: list its factories once
    // instead of walking all its buildings for each type.
    let factories = owner.and_then(|owner| {
        FactoryRoster::of(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            rules,
            owner,
        )
    });
    let mut out: Vec<BuildOption> = [
        &rules.building_ids,
        &rules.infantry_ids,
        &rules.vehicle_ids,
        &rules.aircraft_ids,
    ]
    .into_iter()
    .flatten()
    .filter_map(|id| {
        build_option_among(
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
            owner,
            factories.as_ref(),
            id,
        )
    })
    .collect();
    out.sort_by_key(|opt| opt.queue_category);
    out
}

/// [`all_build_options_for_owner`] for `types` alone, by category: what the
/// player's sidebar asks, as `StripClass::Recalculate @ 0x006AA600` and
/// `StripClass::Draw @ 0x006A9540` ask only the strip's entries and AddCameo
/// only its candidate. A type no rules list builds has none.
pub fn build_options_for_types(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
    types: impl IntoIterator<Item = InternedId>,
) -> Vec<BuildOption> {
    let owner = sim.interner.get(owner);
    let factories = owner.and_then(|owner| {
        FactoryRoster::of(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            rules,
            owner,
        )
    });
    let mut out: Vec<BuildOption> = types
        .into_iter()
        .filter_map(|id| {
            let name = sim.interner.try_resolve(id)?;
            build_option_among(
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
                owner,
                factories.as_ref(),
                name,
            )
        })
        .collect();
    out.sort_by_key(|opt| opt.queue_category);
    out
}

pub(super) fn production_category_for_object(
    obj: &crate::rules::object_type::ObjectType,
) -> ProductionCategory {
    match obj.category {
        ObjectCategory::Infantry => ProductionCategory::Infantry,
        ObjectCategory::Vehicle if obj.naval => ProductionCategory::Ship,
        ObjectCategory::Vehicle => ProductionCategory::Vehicle,
        ObjectCategory::Aircraft => ProductionCategory::Aircraft,
        ObjectCategory::Building => match obj.build_cat {
            Some(BuildCategory::Combat) => ProductionCategory::Defense,
            _ => ProductionCategory::Building,
        },
    }
}

/// House GetPrimaryFactory500510 category projection for a building's
/// Factory RTTI/Naval and the lifecycle callbacks' literal BuildCat=0.
/// Defense is a separate House slot selected only by an explicit Combat
/// category; a yard's ordinary state callback therefore selects Building.
pub(crate) fn factory_category_for_building(object: &ObjectType) -> Option<ProductionCategory> {
    Some(match object.factory_type()? {
        FactoryType::BuildingType => ProductionCategory::Building,
        FactoryType::InfantryType => ProductionCategory::Infantry,
        FactoryType::UnitType if object.naval => ProductionCategory::Ship,
        FactoryType::UnitType => ProductionCategory::Vehicle,
        FactoryType::AircraftType => ProductionCategory::Aircraft,
    })
}

/// Check if a structure is a production factory for the given category.
///
/// Uses the BuildingType's `Factory=` (`ObjectType::factory_type`).
/// A building with `Factory=InfantryType` produces infantry, `Factory=UnitType`
/// produces vehicles, etc. Buildings without Factory= are never factories.
pub(super) fn is_production_factory(
    rules: &RuleSet,
    structure_id: &str,
    category: ProductionCategory,
) -> bool {
    let Some(factory_category) = rules
        .object(structure_id)
        .and_then(factory_category_for_building)
    else {
        return false;
    };
    factory_category == category
        || (category == ProductionCategory::Defense
            && factory_category == ProductionCategory::Building)
}

/// VERA-only: the producer-focus list (`CycleProducerFocus`): the owner's
/// structures that build `category`, less dying, limboed and constructing ones, from the store.
pub fn producer_candidates_for_owner_category(
    entities: &EntityStore,
    rules: &RuleSet,
    owner: &str,
    category: ProductionCategory,
    require_matching_factory: bool,
    interner: &crate::sim::intern::StringInterner,
) -> Vec<(u64, u16, u16, String)> {
    let mut preferred_factories: Vec<(u64, u16, u16, String)> = Vec::new();
    for e in entities.values() {
        // A Dying factory corpse must not be selected as a unit's producer/exit.
        if e.death.is_dying() {
            continue;
        }
        if e.lifecycle.in_limbo() {
            continue;
        }
        if !interner.resolve(e.owner()).eq_ignore_ascii_case(owner) {
            continue;
        }
        if e.category() != EntityCategory::Structure {
            continue;
        }
        if e.building_up() {
            continue;
        }
        let type_ref_str = interner.resolve(e.type_ref());
        let is_match = is_production_factory(rules, type_ref_str, category);
        if require_matching_factory && !is_match {
            continue;
        }
        if !require_matching_factory || is_match {
            preferred_factories.push((
                e.stable_id(),
                e.position.rx(),
                e.position.ry(),
                type_ref_str.to_string(),
            ));
        }
    }
    preferred_factories.sort_by_key(|a| a.0);
    preferred_factories
}

/// Returns the base foundation cells for normal building occupancy.
///
/// gamemd keeps these cells separate from `AddOccupy`/`RemoveOccupy`, which only
/// adjust hidden occupancy counters behind `CanHideThings`.
pub fn building_base_foundation_cells(
    origin_rx: u16,
    origin_ry: u16,
    foundation: &crate::rules::foundation::Foundation,
) -> Vec<(u16, u16)> {
    use std::collections::BTreeSet;
    let mut cells: BTreeSet<(u16, u16)> = BTreeSet::new();
    for (dx, dy) in foundation.cell_offsets() {
        let rx = origin_rx as i32 + i32::from(dx);
        let ry = origin_ry as i32 + i32::from(dy);
        if rx >= 0 && rx <= u16::MAX as i32 && ry >= 0 && ry <= u16::MAX as i32 {
            cells.insert((rx as u16, ry as u16));
        }
    }

    cells.into_iter().collect()
}

/// Cells that block static grid movement for a building at `origin` with
/// `foundation`, and whether the building has a bib (`Bib=yes` in rules.ini),
/// in the foundation's cell-offset order.
///
/// For non-bib buildings, this is just the base foundation. For `Bib=yes`
/// buildings, the east-edge column of the foundation is excluded: those cells
/// are unit-passable in the original engine via the per-occupant-chain bib
/// relaxation in `Can_Enter_Cell` (probes the east neighbor; if it isn't part
/// of the same building, the building stops blocking the cell).
///
/// "East edge" = any base foundation cell whose east neighbor `(x+1, y)` is
/// outside the base foundation (or past the last cell column).
///
/// `NumberImpassableRows` is deliberately not applied here. That field is a
/// live `UnitClass::Can_Enter_Cell` object-list skip (`0x0073F57C..5A2` radio
/// contact, `0x0073F74B..774` UnitRepair/Bunker through `0x00458A00`), which
/// the Unit Find_Path search reaches through `Simulation::foot_can_enter`; it
/// is not static terrain data.
pub fn building_movement_blocking_cells(
    origin: (u16, u16),
    foundation: &crate::rules::foundation::Foundation,
    has_bib: bool,
) -> impl Iterator<Item = (u16, u16)> + '_ {
    let (origin_rx, origin_ry) = origin;
    crate::sim::crew_survival::foundation_cells(origin_rx, origin_ry, foundation).filter(
        move |&(x, y)| {
            !has_bib
                || x.checked_add(1).is_some_and(|east| {
                    let dx = i32::from(east) - i32::from(origin_rx);
                    let dy = i32::from(y) - i32::from(origin_ry);
                    i16::try_from(dx)
                        .ok()
                        .zip(i16::try_from(dy).ok())
                        .is_some_and(|offset| foundation.contains_cell_offset(offset))
                })
        },
    )
}

#[cfg(all(test, tests_sim_production))]
mod footprint_tests {
    use super::*;

    #[test]
    fn movement_blocking_with_bib_drops_east_edge_rectangle() {
        // Plain 4x3 with bib → east column (x = 13) drops.
        let blocking: Vec<_> =
            building_movement_blocking_cells((10, 20), &"4x3".into(), true).collect();
        // 12 base cells - 3 east-edge column (13, 20), (13, 21), (13, 22) = 9.
        assert_eq!(blocking.len(), 9);
        assert!(!blocking.contains(&(13, 20)));
        assert!(!blocking.contains(&(13, 21)));
        assert!(!blocking.contains(&(13, 22)));
        assert!(blocking.contains(&(12, 20)));
        assert!(blocking.contains(&(10, 22)));
    }

    #[test]
    fn static_movement_blocking_keeps_number_rows_out_of_the_grid() {
        let blocking: Vec<_> =
            building_movement_blocking_cells((10, 20), &"4x3".into(), false).collect();
        assert_eq!(blocking.len(), 12);
        assert!(blocking.contains(&(12, 21)));
        assert!(blocking.contains(&(13, 21)));
    }

    /// Every retail building's blocking cells, read through the production
    /// reader, are the cells of the set-based rule the walk replaced: the
    /// in-range foundation cells, less with a bib those whose east neighbour
    /// is not one of them. Also at the last cell column and row.
    #[test]
    fn retail_blocking_cells_match_the_set_rule() {
        use std::collections::BTreeSet;
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let mut bibs = 0;
        for id in &rules.building_ids {
            let object = rules.object(id).expect("listed building");
            bibs += usize::from(object.bib);
            for origin in [(10, 20), (u16::MAX - 1, u16::MAX - 1)] {
                let base: BTreeSet<(u16, u16)> = object
                    .foundation
                    .cell_offsets()
                    .filter_map(|(dx, dy)| {
                        let x = u16::try_from(i32::from(origin.0) + i32::from(dx)).ok()?;
                        let y = u16::try_from(i32::from(origin.1) + i32::from(dy)).ok()?;
                        Some((x, y))
                    })
                    .collect();
                let expected: Vec<_> = base
                    .iter()
                    .copied()
                    .filter(|&(x, y)| {
                        !object.bib || x.checked_add(1).is_some_and(|nx| base.contains(&(nx, y)))
                    })
                    .collect();
                let mut walked: Vec<_> =
                    building_movement_blocking_cells(origin, &object.foundation, object.bib)
                        .collect();
                walked.sort_unstable();
                assert_eq!(walked, expected, "{id} at {origin:?}");
            }
        }
        assert!(bibs > 0, "retail rules list bib buildings");
    }
}
